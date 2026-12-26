//! Port of `StandardTypeMerger`.

use std::rc::Rc;

use crate::analysis::{Classes, MissingClass};
use crate::types::{ExceptionSet, ExceptionTypes, Primitive, Type, THROWABLE};

/// `exceptions` belongs to the method that is analyzed.
pub fn merge_types(
    a: &Type,
    b: &Type,
    classes: &Classes,
    exceptions: &Rc<ExceptionTypes>,
) -> Type {
    match (a, b) {
        (Type::Top, other) | (other, Type::Top) => other.clone(),
        (Type::Bottom, _) | (_, Type::Bottom) => Type::Bottom,
        // The original forgets to treat these strings as objects.
        _ if a.is_parameter_string() || b.is_parameter_string() => {
            if a.is_parameter_string() && b.is_parameter_string() { a.clone() } else { Type::Bottom }
        }
        _ if a.is_reference() && b.is_reference() => merge_references(a, b, classes, exceptions),
        (Type::Primitive(x), Type::Primitive(y)) if x == y => a.clone(),
        (Type::Primitive(x), Type::Primitive(y)) if x.is_integer() && y.is_integer() => {
            Type::Primitive(Primitive::Int)
        }
        _ if a.java_equals(b) => a.clone(),
        _ => Type::Bottom,
    }
}

fn merge_references(
    a: &Type,
    b: &Type,
    classes: &Classes,
    exceptions: &Rc<ExceptionTypes>,
) -> Type {
    if matches!(a, Type::Null) || a.java_equals(b) && !matches!(b, Type::Null) {
        return if matches!(a, Type::Null) { b.clone() } else { a.clone() };
    }
    if matches!(b, Type::Null) {
        return a.clone();
    }
    if a.is_static_string() && b.is_static_string() {
        return a.clone();
    }
    let (a, b) = (a.without_string_origin(), b.without_string_origin());
    merge_or_object(&a, &b, classes, exceptions)
}

fn merge_or_object(
    a: &Type,
    b: &Type,
    classes: &Classes,
    exceptions: &Rc<ExceptionTypes>,
) -> Type {
    let merged = try_merge(a, b, classes, exceptions);
    classes.problems.check_anywhere(merged).unwrap_or_else(Type::object)
}

fn try_merge(
    a: &Type,
    b: &Type,
    classes: &Classes,
    exceptions: &Rc<ExceptionTypes>,
) -> Result<Type, MissingClass> {
    let is_exception = |t: &Type| {
        let throwable = Type::throwable();
        t.is_object()
            && (matches!(t, Type::Exception(_)) || classes.is_subtype_of(t, &throwable) == Ok(true))
    };
    if is_exception(a) && is_exception(b) {
        let names_throwable =
            |t: &Type| !matches!(t, Type::Exception(_)) && t.class_name().is_some_and(|n| &**n == THROWABLE);
        if let Some(throwable) = [a, b].into_iter().find(|t| names_throwable(t)) {
            return Ok(throwable.clone());
        }
        let mut union = ExceptionSet::new(exceptions);
        for t in [a, b] {
            match t {
                Type::Exception(exception) => union.add_all(&exception.set),
                _ => union.add(t, true),
            }
        }
        let merged = union.into_type(|a, b| classes.first_common_superclass(a, b).map(Some))?;
        if merged.is_reference() {
            return Ok(merged);
        }
    }
    if let (Type::Generic(x), Type::Generic(y)) = (a, b) {
        if let (true, Some(p), Some(q)) =
            (x.class_name == y.class_name, x.parameters(), y.parameters())
        {
            if p.len() == q.len() {
                let merge = |(p, q)| merge_parameters(p, q, classes, exceptions);
                let parameters = p.iter().zip(q).map(merge).collect();
                return Ok(Type::parameterized(&x.class_name, parameters));
            }
        }
    }
    let plain = |t: &Type| match t {
        Type::Generic(generic) => Type::Object(generic.class_name.clone()),
        _ => t.clone(),
    };
    classes.first_common_superclass(&plain(a), &plain(b))
}

fn merge_parameters(
    a: &Type,
    b: &Type,
    classes: &Classes,
    exceptions: &Rc<ExceptionTypes>,
) -> Type {
    if a.java_equals(b) {
        return a.clone();
    }
    merge_or_object(a, b, classes, exceptions)
}
