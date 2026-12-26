//! What calls tell about null: ports of parts of `UnconditionalValueDerefAnalysis` and
//! `IsNullValueFrameModelingVisitor`.

use std::rc::Rc;

use super::value::NullValue;
use crate::analysis::{Accessed, MemberId, MethodFacts};
use crate::cfg::{Instruction, Location, MethodCode};
use crate::classfile::descriptor::{argument_types, return_type, size_of};
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::{Dataflow, Knowledge, Result, TypeFrames, ValueFrame, ValueNumber};
use crate::java::JavaHashMap;
use crate::nullness::{Element, NullnessAnnotation};

/// A `HashSet` of the original.
pub type ValueSet = JavaHashMap<ValueNumber, ()>;

/// `XFactory.createXMethod` for a call; nothing for other instructions.
pub fn called_method(call: &Instruction, knowledge: Knowledge) -> Option<Rc<MemberId>> {
    let Knowledge { classes, members, .. } = knowledge;
    let called = MemberId::as_ref(call.member().filter(|_| call.is_call())?);
    Some(members.method(classes, called, call.opcode == op::INVOKESTATIC))
}

/// The method that the code belongs to.
pub fn method_of(code: &MethodCode, knowledge: Knowledge) -> Rc<MemberId> {
    let Knowledge { classes, members, .. } = knowledge;
    let method =
        MemberRef { class: &code.class, name: &code.name, descriptor: &code.descriptor };
    members.method(classes, method, code.is_static)
}

/// Descriptor and depth in the stack of each argument of a call.
pub fn arguments(descriptor: &str) -> Vec<(&str, usize)> {
    let mut depth = 0;
    let types: Vec<&str> = argument_types(descriptor).collect();
    let mut all: Vec<_> = types
        .into_iter()
        .rev()
        .map(|kind| {
            let argument = (kind, depth);
            depth += size_of(kind);
            argument
        })
        .collect();
    all.reverse();
    all
}

fn is_reference(descriptor: &str) -> bool {
    descriptor.starts_with(['L', '['])
}

/// `checkAllNonNullParams` without a method and without knowledge about null.
pub fn required_arguments(
    at: Location,
    call: &Instruction,
    numbers: &ValueFrame,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Result<ValueSet> {
    let numbers_at = |depths: Vec<usize>| -> Result<ValueSet> {
        let mut found = ValueSet::new();
        for depth in depths {
            found.insert(*numbers.frame.stack_value(depth)?, ());
        }
        Ok(found)
    };
    let mut required = numbers_at(annotated_arguments(call, knowledge))?;
    let dereferenced = numbers_at(dereferenced_arguments(at, call, types, knowledge)?)?;
    if required.is_empty() {
        return Ok(dereferenced);
    }
    required.extend(dereferenced.keys().map(|number| (*number, ())));
    Ok(required)
}

/// `checkNonNullParams`: depths in the stack.
pub fn annotated_arguments(call: &Instruction, knowledge: Knowledge) -> Vec<usize> {
    let Some(called) = called_method(call, knowledge) else { return Vec::new() };
    let arguments = arguments(&called.descriptor).into_iter().enumerate();
    let required = arguments.filter(|(index, (kind, _))| {
        is_reference(kind) && knowledge.nullness().must_be_nonnull(&called, *index)
    });
    required.map(|(_, (_, depth))| depth).collect()
}

/// `checkUnconditionalDerefDatabase`: depths in the stack.
pub fn dereferenced_arguments(
    at: Location,
    call: &Instruction,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Result<Vec<usize>> {
    let nothing = Ok(Vec::new());
    let Some(MemberRef { descriptor, .. }) = call.reference() else { return nothing };
    if !argument_types(descriptor).any(is_reference) {
        return nothing;
    }
    let frame = types.at(at)?;
    if !frame.is_valid() {
        return nothing;
    }
    let known = knowledge.nullness.dereferenced.borrow();
    let mut common: Option<u32> = None;
    for target in types.analysis.call_targets(call, &frame) {
        if MethodFacts::of(&target.class, target.member()).is_stub {
            continue;
        }
        let Some(parameters) = known.get(&target.id) else { return nothing };
        common = Some(common.map_or(*parameters, |common| common & parameters));
    }
    let common = common.unwrap_or(0);
    let arguments = arguments(descriptor).into_iter().enumerate().take(32);
    let required = arguments.filter(|(index, _)| common & 1 << index != 0);
    Ok(required.map(|(_, (_, depth))| depth).collect())
}

/// What a call returns, merged for all methods that it may run. `None` if that is no object.
pub fn returned(
    at: Location,
    call: &Instruction,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Option<NullValue> {
    let MemberRef { descriptor, .. } = call.reference()?;
    if !is_reference(return_type(descriptor)) {
        return None;
    }
    let Ok(frame) = types.at(at) else { return Some(NullValue::UNKNOWN) };
    let targets = types.analysis.call_targets(call, &frame);
    let values = targets.iter().map(|target| returned_by(&target.id, knowledge));
    values.reduce(NullValue::merge).or_else(|| {
        let called = called_method(call, knowledge)?;
        Some(returned_by(&called, knowledge))
    })
}

/// `getReturnValueNullness`
pub fn returned_by(method: &MemberId, knowledge: Knowledge) -> NullValue {
    let annotation = knowledge.nullness().annotation(&Element::Method(method.clone()));
    let is_non_null = knowledge.nullness.nonnull_returns.borrow().get(method) == Some(&true);
    let value = match annotation {
        Some(NullnessAnnotation::CheckForNull) => NullValue::NULL_ON_SOME_PATH,
        Some(NullnessAnnotation::NonNull) => NullValue::NON_NULL,
        _ if is_non_null => NullValue::NON_NULL,
        _ => return NullValue::UNKNOWN,
    };
    let accessed = knowledge.members.accessed(knowledge.classes, method);
    value.with_flags(if matches!(accessed, Some(Accessed::Field(_))) {
        NullValue::FIELD
    } else if method.name == "readLine" && method.descriptor == "()Ljava/lang/String;" {
        NullValue::READ_LINE
    } else if annotation == Some(NullnessAnnotation::CheckForNull) {
        NullValue::CHECK_FOR_NULL
    } else {
        NullValue::RETURNED
    })
}
