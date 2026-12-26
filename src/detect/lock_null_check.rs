//! Port of `SynchronizeAndNullCheckField`: checking a lock for null after locking it.

use super::context::ClassContext;
use super::null_comparison::normalized_null_test;
use crate::bugs::{BugAnnotation, BugReporter, FieldAnnotation, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

/// Progress through `synchronized (field) { if (field == null)`.
enum Stage {
    Start,
    FieldLoaded(FieldAnnotation),
    Duplicated(FieldAnnotation),
    Stored(FieldAnnotation),
    Locked(FieldAnnotation),
    LoadedAgain(FieldAnnotation, FieldAnnotation),
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut stage = Stage::Start;
        let mut previous = [op::NOP; 4];
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let opcode = instruction.opcode;
            let is_awaited = matches!(stage, Stage::Start | Stage::Locked(_));
            let field = if is_awaited && matches!(opcode, op::GETSTATIC | op::GETFIELD) {
                let field = class.class.constants.member(instruction.index())?;
                Some(class.referenced_field(field, opcode == op::GETSTATIC))
            } else {
                None
            };
            stage = match (stage, field) {
                (Stage::Start, Some(field)) => Stage::FieldLoaded(field),
                (Stage::FieldLoaded(lock), _) if opcode == op::DUP => Stage::Duplicated(lock),
                (Stage::Duplicated(lock), _)
                    if matches!(opcode, op::ASTORE | op::ASTORE_0..=op::ASTORE_3) =>
                {
                    Stage::Stored(lock)
                }
                (Stage::Stored(lock), _) if opcode == op::MONITORENTER => Stage::Locked(lock),
                (Stage::Locked(lock), Some(field)) => Stage::LoadedAgain(lock, field),
                (Stage::Locked(lock), _) if opcode == op::ACONST_NULL => Stage::Locked(lock),
                // The original stays here after a report.
                (Stage::LoadedAgain(lock, field), _)
                    if is_null_check(opcode, previous) && lock.is_same_field(&field) =>
                {
                    let mut bug = class.bug("NP_SYNC_AND_NULL_CHECK_FIELD", NORMAL_PRIORITY);
                    bug.annotations.extend([
                        BugAnnotation::Method(class.method_annotation(method.method)),
                        BugAnnotation::Field(lock.clone()),
                        BugAnnotation::SourceLine(method.source_line_at(instruction.pc)),
                    ]);
                    bugs.report(bug);
                    Stage::LoadedAgain(lock, field)
                }
                _ => Stage::Start,
            };
            let seen = if instruction.is_wide { op::WIDE } else { opcode };
            previous = [seen, previous[0], previous[1], previous[2]];
        }
    }
    Ok(())
}

fn is_null_check(opcode: u8, previous: [u8; 4]) -> bool {
    matches!(normalized_null_test(opcode, &previous), op::IFNULL | op::IFNONNULL)
}
