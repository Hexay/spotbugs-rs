//! Port of `WarningPropertyUtil`: what `-relaxed` tells about the place of a bug.

use super::method_context::MethodContext;
use crate::bugs::{warning_properties, WarningProperties, WarningProperty};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::dataflow::{MethodAnalyses, Result};

warning_properties! {
    "edu.umd.cs.findbugs.props.GeneralWarningProperty";
    RECEIVER_OBJECT_TYPE "RECEIVER_OBJECT_TYPE" None
    CALLED_METHOD_1 "CALLED_METHOD_1" None
    CALLED_METHOD_2 "CALLED_METHOD_2" None
    CALLED_METHOD_3 "CALLED_METHOD_3" None
    CALLED_METHOD_4 "CALLED_METHOD_4" None
}

const CALLED_METHODS: [WarningProperty; 4] =
    [CALLED_METHOD_1, CALLED_METHOD_2, CALLED_METHOD_3, CALLED_METHOD_4];

/// `addPropertiesForDataMining`, which is only used with `-relaxed`.
pub fn add_place_properties(
    properties: &mut WarningProperties,
    method: &MethodContext,
    analyses: &MethodAnalyses,
    at: Location,
) {
    if !method.class.shared.is_relaxed {
        return;
    }
    if let Ok(Some(kind)) = receiver_type(analyses, at) {
        properties.set(RECEIVER_OBJECT_TYPE, &kind);
    }
    let calls = analyses.call_lists().and_then(|lists| lists.at(at));
    let calls = calls.ok().flatten().unwrap_or_default();
    for (property, call) in CALLED_METHODS.into_iter().zip(calls) {
        properties.set(property, &call.name);
    }
}

fn receiver_type(analyses: &MethodAnalyses, at: Location) -> Result<Option<String>> {
    let instruction = analyses.cfg.code.instruction(at.handle);
    let has_receiver = matches!(
        instruction.opcode,
        op::INVOKEINTERFACE
            | op::INVOKEVIRTUAL
            | op::INVOKESPECIAL
            | op::GETFIELD
            | op::PUTFIELD
            | op::CHECKCAST
            | op::INSTANCEOF
    );
    if !has_receiver {
        return Ok(None);
    }
    let frame = analyses.types()?.at(at)?;
    if !frame.is_valid() {
        return Ok(None);
    }
    let kind = &frame.stack_value(instruction.consumed() - 1)?.kind;
    Ok(kind.is_reference().then(|| kind.to_java_string()))
}
