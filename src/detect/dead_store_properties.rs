//! Port of `DeadLocalStoreProperty`, with those properties that come from nearby instructions.

use super::context::is_main_method;
use super::dead_store_uses::Uses;
use super::method_context::MethodContext;
use crate::bugs::{warning_properties, WarningProperties};
use crate::cfg::{Cfg, Handle, Location};
use crate::classfile::instructions::op;

// The names of `NOT_JAVA` and `DEAD_INCREMENT_IN_MAIN` are mistakes of the original.
warning_properties! {
    "edu.umd.cs.findbugs.detect.DeadLocalStoreProperty";
    IN_JSP_PAGE "IN_JSP_PAGE" FalsePositive
    NOT_JAVA "IN_JSP_PAGE" AtMostLow
    CLONED_STORE "CLONED_STORE" FalsePositive
    KILLED_BY_SUBSEQUENT_STORE "KILLED_BY_SUBSEQUENT_STORE" Lower
    STORE_OF_DATABASE_VALUE "STORE_OF_DATABASE_VALUE" RaiseToAtLeastNormal
    DEFENSIVE_CONSTANT_OPCODE "DEFENSIVE_CONSTANT_OPCODE" LittleLower
    EXCEPTION_HANDLER "EXCEPTION_HANDLER" FalsePositive
    DEAD_INCREMENT "DEAD_INCREMENT" Lower
    DEAD_INCREMENT_IN_RETURN "DEAD_INCREMENT_IN_RETURN" None
    DEAD_INCREMENT_IN_MAIN "DEAD_INCREMENT" AtMostLow
    METHOD_RESULT "METHOD_RESULT" LittleHigher
    SINGLE_DEAD_INCREMENT "SINGLE_DEAD_INCREMENT" Raise
    DEAD_OBJECT_STORE "DEAD_OBJECT_STORE" Raise
    TWO_STORES_MULTIPLE_LOADS "TWO_STORES_MULTIPLE_LOADS" None
    SINGLE_STORE "SINGLE_STORE" FalsePositive
    DUP_THEN_STORE "DUP_THEN_STORE" FalsePositive
    NO_LOADS "NO_LOADS" LittleLower
    SHADOWS_FIELD "SHADOWS_FIELD" Raise
    SYNTHETIC_NAME "SYNTHETIC_NAME" AtMostLow
    PARAM_DEAD_ON_ENTRY "PARAM_DEAD_ON_ENTRY" RaiseToHigh
    LOCAL_NAME "LOCAL_NAME" None
    CACHING_VALUE "CACHING_VALUE" Lower
    COPY_VALUE "COPY_VALUE" LittleLower
    BASE_VALUE "BASE_VALUE" LittleLower
    MANY_STORES "MANY_STORES" Lower
    STORE_OF_NULL "STORE_OF_NULL" AtMostLow
    STORE_OF_CONSTANT "STORE_OF_CONSTANT" Lower
    IS_PARAMETER "IS_PARAMETER" Raise
}

pub fn describe_neighbors(
    properties: &mut WarningProperties,
    method: &MethodContext,
    cfg: &Cfg,
    store: Location,
    uses: &Uses,
) {
    let code = &cfg.code;
    let opcode_of = |handle: Handle| code.instruction(handle).opcode;
    let is_first = cfg.block(store.block).first() == Some(store.handle);
    let previous = code.previous(store.handle).filter(|_| !is_first);
    if let Some(previous) = previous {
        let instruction = code.instruction(previous);
        if is_defensive_constant(instruction.opcode) {
            properties.add(DEFENSIVE_CONSTANT_OPCODE);
        }
        if instruction.opcode == op::GETFIELD {
            let object = code.previous(previous).map(opcode_of);
            if matches!(object, Some(op::ALOAD | op::ALOAD_0..=op::ALOAD_3)) {
                properties.add(CACHING_VALUE);
            }
        }
        if instruction.is_load() {
            properties.add(COPY_VALUE);
        }
        if instruction.is_call() {
            properties.add(METHOD_RESULT);
        }
    }

    match (opcode_of(store.handle), previous) {
        (op::IINC, _) => {
            if is_main_method(method.method) {
                properties.add(DEAD_INCREMENT_IN_MAIN);
            }
            let is_returned = code.next(store.handle).map(opcode_of) == Some(op::IRETURN);
            properties.add(if is_returned { DEAD_INCREMENT_IN_RETURN } else { DEAD_INCREMENT });
            if uses.increments == 1 {
                properties.add(SINGLE_DEAD_INCREMENT);
            } else {
                properties.remove(IS_PARAMETER);
            }
        }
        (op::ASTORE | op::ASTORE_0..=op::ASTORE_3, Some(previous)) => match opcode_of(previous) {
            op::INVOKESPECIAL
                if code.instruction(previous).reference().is_some_and(|m| m.name == "<init>") =>
            {
                properties.add(DEAD_OBJECT_STORE);
            }
            op::ANEWARRAY | op::NEWARRAY | op::MULTIANEWARRAY => properties.add(DEAD_OBJECT_STORE),
            op::DUP => properties.add(DUP_THEN_STORE),
            _ => {}
        },
        _ => {}
    }
}

/// The original leaves out `fconst_2`, `bipush` and `sipush`.
fn is_defensive_constant(opcode: u8) -> bool {
    matches!(
        opcode,
        op::ACONST_NULL..=op::FCONST_1
            | op::DCONST_0
            | op::DCONST_1
            | op::LDC
            | op::LDC_W
            | op::LDC2_W
    )
}
