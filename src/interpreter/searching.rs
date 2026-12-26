//! Connects `java.util.regex` of the JDK with the matcher of `java::regex`. Everything around
//! `Pattern.compile`, `Matcher.match` and `Matcher.search` runs as it is in the JDK.

use std::rc::Rc;

use super::boxes::string;
use super::natives::Native;
use super::stop::{Run, Stop};
use super::value::{Object, Payload, Value};
use super::{Machine, MAX_STEPS};
use crate::classfile::MemberRef;
use crate::java::regex::{CompileError, Pattern, Subject};

const PATTERN: &str = "java/util/regex/Pattern";
const MATCHER: &str = "java/util/regex/Matcher";
const ENDANCHOR: i32 = 1;

pub(super) fn find(method: &str, descriptor: &str) -> Option<Native> {
    let native: Native = match (method, descriptor) {
        ("compile", "()V") => |machine, args| compile(machine, args[0].object()?),
        ("search", "(I)Z") => |machine, args| {
            let to_end = None;
            search(machine, args[0].object()?, args[1].int()?, to_end)
        },
        ("match", "(II)Z") => |machine, args| {
            let to_end = Some(args[2].int()? == ENDANCHOR);
            search(machine, args[0].object()?, args[1].int()?, to_end)
        },
        // TODO: record how far the matcher looked.
        ("hitEnd" | "requireEnd", _) => {
            |_, _| Err(Stop::unsupported("whether a matcher reached the end"))
        }
        _ => return None,
    };
    Some(native)
}

/// The private method of `Pattern`, which is not called for an empty pattern.
fn compile(machine: &mut Machine, object: &Rc<Object>) -> Run<Option<Value>> {
    let flags = object.field(PATTERN, "flags")?.int()?;
    let compiled = match compiled(object) {
        Ok(compiled) => compiled,
        Err(CompileError::Unsupported) => return Err(Stop::unsupported("a regular expression")),
        Err(CompileError::Syntax(_)) => {
            // The code of the JDK throws the exception, with its stack trace.
            let method = object.class.own_method("compile", "()V");
            let method = method.ok_or_else(|| Stop::unsupported("no Pattern.compile"))?;
            machine.interpret(&method, vec![Value::Ref(object.clone())])?;
            return Err(Stop::unsupported("a pattern that only the JDK finds valid"));
        }
    };
    let compiled = compiled.ok_or_else(|| Stop::unsupported("a broken pattern"))?;
    object.set_field(PATTERN, "capturingGroupCount", Value::Int(compiled.group_count as i32))?;
    object.set_field(PATTERN, "flags0", Value::Int(compiled.flags | flags))?;
    object.set_field(PATTERN, "compiled", Value::boolean(true))?;
    if !compiled.group_names.is_empty() {
        let names = Value::Ref(object.clone());
        let names = machine.call_method(PATTERN, "namedGroups", "()Ljava/util/Map;", vec![names])?;
        for (name, group) in &compiled.group_names {
            let name = machine.literal(name)?;
            let group = machine.boxed("I", Value::Int(*group as i32))?;
            let descriptor = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
            let put = MemberRef { class: "java/util/Map", name: "put", descriptor };
            machine.call_virtual(put, vec![names.clone(), name, group])?;
        }
    }
    Ok(None)
}

/// Nothing if the object is broken.
fn compiled(object: &Object) -> Result<Option<Rc<Pattern>>, CompileError> {
    let Payload::Compiled(known) = &object.payload else { return Ok(None) };
    if let Some(known) = &*known.borrow() {
        return Ok(Some(known.clone()));
    }
    let pattern = object.field(PATTERN, "pattern").and_then(|text| string(text.object()?));
    let flags = object.field(PATTERN, "flags").and_then(|flags| flags.int());
    let (Ok(pattern), Ok(flags)) = (pattern, flags) else { return Ok(None) };
    let compiled = Rc::new(Pattern::compile(&pattern, flags)?);
    known.replace(Some(compiled.clone()));
    Ok(Some(compiled))
}

/// `Matcher.search`, or `Matcher.match` if `to_end` is given.
fn search(
    machine: &mut Machine,
    matcher: &Object,
    from: i32,
    to_end: Option<bool>,
) -> Run<Option<Value>> {
    let number = |name: &str| -> Run<i32> { matcher.field(MATCHER, name)?.int() };
    let from = from.max(0);
    let old_last = number("oldLast")?;
    let old_last = if old_last < 0 { from } else { old_last };
    let pattern = matcher.field(MATCHER, "parentPattern")?;
    let pattern = compiled(pattern.object()?).ok().flatten();
    let pattern = pattern.ok_or_else(|| Stop::unsupported("a regular expression"))?;
    let text = matcher.field(MATCHER, "text")?;
    let text = machine.text_of(text.object()?)?.ok_or_else(Stop::null_pointer)?;
    let subject = Subject {
        from: number("from")? as usize,
        to: number("to")? as usize,
        has_anchoring_bounds: number("anchoringBounds")? != 0,
        has_transparent_bounds: number("transparentBounds")? != 0,
        previous_end: old_last as usize,
        text: &text,
    };
    if subject.to > text.len() || subject.from > subject.to {
        return Err(Stop::unsupported("a text that became shorter"));
    }
    let found = match to_end {
        Some(to_end) if from as usize == subject.from => pattern.match_at_start(&subject, to_end),
        Some(_) => return Err(Stop::unsupported("a match from elsewhere")),
        None => pattern.search(&subject, from as usize),
    };
    let found = found.map_err(|_| {
        machine.steps = MAX_STEPS + 1;
        Stop::unsupported("a search that takes too long")
    })?;
    let groups = found.as_ref().map_or_else(Vec::new, |groups| groups.concat());
    let array = matcher.field(MATCHER, "groups")?;
    for (index, group) in array.object()?.elements()?.borrow_mut().iter_mut().enumerate() {
        *group = Value::Int(groups.get(index).copied().unwrap_or(-1));
    }
    let last = match &found {
        Some(groups) => groups[0][1],
        None => number("last")?,
    };
    let first = found.as_ref().map_or(-1, |groups| groups[0][0]);
    let changes = number("modCount")?.wrapping_add(1);
    let fields = [("first", first), ("last", last), ("oldLast", last), ("modCount", changes)];
    for (name, value) in fields {
        matcher.set_field(MATCHER, name, Value::Int(value))?;
    }
    Ok(Some(Value::boolean(found.is_some())))
}
