//! What calls return, as far as generic types tell: `visitInvokeInstructionCommon`.

use super::generic_maps::has_parameters_of_map;
use super::model::{consume, push, Checks};
use super::{TypeFrame, TypeFrames, Typed};
use crate::analysis::{bridged_method, Accessed, FoundMethod, MemberId};
use crate::cfg::{Instruction, Location};
use crate::classfile::descriptor::return_type;
use crate::classfile::MemberRef;
use crate::dataflow::{merge_types, Result};
use crate::java;
use crate::types::{Generic, Type};

const COLLECTION: &str = "java.util.Collection";

impl TypeFrames<'_> {
    pub(super) fn run_call(
        &self,
        at: Location,
        call: &Instruction,
        frame: &mut TypeFrame,
        checks: &mut Checks,
    ) -> Result<()> {
        let Some(called) = call.reference() else { return consume(frame, call) };
        let MemberRef { class, name, descriptor } = called;
        let returned = Type::from_descriptor(return_type(descriptor));
        if let ("java/util/Arrays", "asList", "([Ljava/lang/Object;)Ljava/util/List;") =
            (class, name, descriptor)
        {
            consume(frame, call)?;
            push(frame, Type::of_class("java.util.Arrays$ArrayList"));
            return Ok(());
        }
        if matches!(returned, Type::Void) {
            return consume(frame, call);
        }
        if (class, name) == ("java/lang/Class", "isInstance") {
            self.check_class_object(at, checks);
        }
        if !returned.is_reference() {
            consume(frame, call)?;
            push(frame, returned);
            return Ok(());
        }
        if self.run_known_call(call, called, frame)? {
            return Ok(());
        }
        let mut known = None;
        if let Err(e) = java::catch(|| self.merge_targets(call, frame, &mut known)) {
            let class = class.replace('/', ".");
            let message = format!("Problem analyzing call to {class}.{name}{descriptor}");
            self.knowledge.classes.problems.log_exception(message, e);
        }
        consume(frame, call)?;
        push(frame, known.unwrap_or(returned));
        Ok(())
    }

    fn check_class_object(&self, at: Location, checks: &mut Checks) {
        let Some(name) = self.class_of_object(at, 1) else { return };
        let kind = if name.starts_with('[') || name.ends_with(';') {
            Type::from_descriptor(&name)
        } else {
            Type::of_class(&name)
        };
        self.check(at, 0, kind, checks);
    }

    /// Methods that return something better than what they declare.
    fn run_known_call(
        &self,
        call: &Instruction,
        called: MemberRef,
        frame: &mut TypeFrame,
    ) -> Result<bool> {
        let MemberRef { class, name, descriptor } = called;
        let is_map = class.ends_with("Map");
        let is_in_util = class.starts_with("java/util");
        if (class, name) == ("java/lang/Class", "cast") {
            let value = frame.pop()?;
            frame.pop()?;
            push(frame, value.kind);
            return Ok(true);
        }
        if name == "get" && descriptor == "(Ljava/lang/Object;)Ljava/lang/Object;" && is_map {
            if let Some(value) = self.map_value(class, frame) {
                consume(frame, call)?;
                push(frame, value);
                return Ok(true);
            }
        }
        if class == "java/util/Map$Entry"
            && (name == "getKey" && self.replace_by_parameter(frame, 0, 2)?
                || name == "getValue" && self.replace_by_parameter(frame, 1, 2)?)
        {
            return Ok(true);
        }
        if name == "entrySet" && descriptor == "()Ljava/util/Set;" && is_in_util && is_map {
            let map = frame.pop()?.kind;
            let entry = match map.parameters() {
                Some(parameters) if parameters.len() == 2 => {
                    Type::parameterized("java.util.Map$Entry", parameters.to_vec())
                }
                _ => Type::of_class("java.util.Map$Entry"),
            };
            push(frame, Type::parameterized("java.util.Set", vec![entry]));
            return Ok(true);
        }
        let view = match (name, descriptor) {
            ("keySet", "()Ljava/util/Set;") if is_map => Some(("java.util.Set", 0, 2)),
            ("values", "()Ljava/util/Collection;") if is_map => Some((COLLECTION, 1, 2)),
            ("iterator", "()Ljava/util/Iterator;") => Some(("java.util.Iterator", 0, 1)),
            _ => None,
        };
        if let Some((view, index, count)) = view.filter(|_| is_in_util) {
            if self.replace_by_view(frame, view, index, count)? {
                return Ok(true);
            }
        }
        if (class, name, descriptor) == ("java/util/Iterator", "next", "()Ljava/lang/Object;")
            && self.replace_by_parameter(frame, 0, 1)?
        {
            return Ok(true);
        }
        if (name, descriptor) == ("initCause", "(Ljava/lang/Throwable;)Ljava/lang/Throwable;")
            && (class.ends_with("Exception") || class.ends_with("Error"))
        {
            frame.pop()?;
            return Ok(true);
        }
        self.run_to_array(call, called, frame)
    }

    fn map_value(&self, class: &str, frame: &TypeFrame) -> Option<Type> {
        let classes = self.knowledge.classes;
        if !classes.is_subtype(class, "java/util/Map") {
            return None;
        }
        let Type::Generic(map) = &frame.stack_value(1).ok()?.kind else { return None };
        let [_, value] = map.parameters()? else { return None };
        let name = map.class_name.replace('.', "/");
        let is_map = classes.is_subtype(&name, "java/util/Map");
        (is_map && has_parameters_of_map(&name, classes)).then(|| value.clone())
    }

    /// `getResultTypeFromGenericType`
    fn replace_by_parameter(&self, frame: &mut TypeFrame, index: usize, count: usize) -> Result<bool> {
        let Some(parameter) = parameter_of_top(frame, index, count) else { return Ok(false) };
        let result = match &parameter {
            Type::Generic(generic) => Generic::produce(generic),
            _ => parameter,
        };
        self.remember_generic(&result);
        frame.pop()?;
        frame.push(Typed { kind: result, is_exact: false });
        Ok(true)
    }

    /// `handleGetMapView`
    fn replace_by_view(
        &self,
        frame: &mut TypeFrame,
        view: &str,
        index: usize,
        count: usize,
    ) -> Result<bool> {
        let Some(parameter) = parameter_of_top(frame, index, count) else { return Ok(false) };
        frame.pop()?;
        self.remember_generic(&parameter);
        let view = Type::parameterized(view, vec![parameter]);
        self.remember_generic(&view);
        push(frame, view);
        Ok(true)
    }

    fn run_to_array(
        &self,
        call: &Instruction,
        called: MemberRef,
        frame: &mut TypeFrame,
    ) -> Result<bool> {
        if called.name != "toArray" || frame.stack_depth() == 0 {
            return Ok(false);
        }
        let is_collection = || {
            let class = Type::of_constant(called.class);
            let classes = self.knowledge.classes;
            classes.is_subtype_of(&class, &Type::of_class(COLLECTION)) == Ok(true)
        };
        match called.descriptor {
            "([Ljava/lang/Object;)[Ljava/lang/Object;" if is_collection() => {
                let array = frame.pop()?;
                frame.pop()?;
                frame.push(array);
                Ok(true)
            }
            "()[Ljava/lang/Object;" if is_collection() => {
                if frame.peek()?.kind.descriptor() == "Ljava/util/Arrays$ArrayList;" {
                    return Ok(false);
                }
                consume(frame, call)?;
                frame.push(Typed { kind: Type::array_of(Type::object(), 1), is_exact: true });
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Merges what all methods return that might be called, unless one of them tells nothing.
    // TODO: log malformed signatures, which end the search with what is known.
    fn merge_targets(&self, call: &Instruction, frame: &TypeFrame, result: &mut Option<Type>) {
        let classes = self.knowledge.classes;
        let add = |known: Option<Type>, new: Type| {
            Some(match known {
                None => new,
                Some(known) if known.java_equals(&new) => known,
                Some(known) => merge_types(&known, &new, classes, &self.exceptions),
            })
        };
        for target in self.call_targets(call, frame) {
            let Some(target) = self.behind_access_method(target) else {
                *result = None;
                return;
            };
            let method = target.member();
            let bridged = bridged_method(&target.class, method);
            let descriptor = &bridged.unwrap_or(method).descriptor;
            let mut is_known = false;
            if let Some(signature) = method.source_signature().filter(|s| s != descriptor) {
                let returned = without_exceptions(return_type(signature));
                if !returned.starts_with('T') {
                    match Type::from_generic(returned) {
                        Ok(Some(kind)) => {
                            *result = add(result.take(), kind);
                            is_known = true;
                        }
                        Ok(None) => {}
                        Err(_) => return,
                    }
                }
            }
            if bridged.is_some() {
                *result = add(result.take(), Type::from_descriptor(return_type(descriptor)));
                is_known = true;
            }
            if !is_known {
                *result = None;
                return;
            }
        }
    }

    fn behind_access_method(&self, method: FoundMethod) -> Option<FoundMethod> {
        let (classes, members) = (self.knowledge.classes, self.knowledge.members);
        match members.accessed(classes, &method.id) {
            Some(Accessed::Method(target)) => {
                let target = members.method(classes, target.as_ref(), target.is_static);
                classes.find_declared_method(MemberId::as_ref(&target), target.is_static)
            }
            _ => Some(method),
        }
    }
}

fn parameter_of_top(frame: &TypeFrame, index: usize, count: usize) -> Option<Type> {
    let parameters = frame.stack_value(0).ok()?.kind.parameters()?;
    (parameters.len() == count).then(|| parameters[index].clone())
}

fn without_exceptions(returned: &str) -> &str {
    returned.split_once('^').map_or(returned, |(returned, _)| returned)
}
