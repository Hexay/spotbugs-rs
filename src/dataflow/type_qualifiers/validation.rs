//! `ForwardTypeQualifierDataflowAnalysis.registerConstantSource`: whether a constant has a type
//! qualifier.

use crate::cfg::Loadable;
use crate::classfile::instructions::op;
use crate::dataflow::Knowledge;
use crate::nullness::{ConstantSource, TypeQualifier, When};

/// Nothing if there is no `TypeQualifierValidator`. `opcode` is what pushes the constant.
pub fn validate(
    knowledge: Knowledge,
    qualifier: &TypeQualifier,
    constant: Option<&Loadable>,
    opcode: u8,
) -> Option<When> {
    let source = match opcode {
        op::ACONST_NULL => ConstantSource::Null,
        op::LDC | op::LDC_W => ConstantSource::Ldc,
        op::LDC2_W => ConstantSource::WideLdc,
        _ => ConstantSource::Push,
    };
    let mut validators = knowledge.nullness.qualifiers.validators.borrow_mut();
    Some(validators.validate(knowledge.classes, qualifier.validator?, constant, source))
}
