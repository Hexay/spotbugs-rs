//! Port of `SynchronizingOnContentsOfFieldToProtectField`.

use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::At;

type Field = Option<Rc<MemberId>>;

/// Progress through `synchronized (this.field)`.
enum Stage {
    Start,
    ThisLoaded,
    FieldLoaded(Field),
    Duplicated(Field),
    Stored(Field),
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut stage = Stage::Start;
        let mut locked: Field = None;
        // A bug and how many more instructions to look at before reporting it.
        let mut pending: Option<(BugInstance, u8)> = None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let opcode = at.opcode();
            if let Some((mut bug, countdown)) = pending.take() {
                if countdown == 2 && opcode == op::GOTO && ends_try_block(&method, at.instruction.pc)
                {
                    bug.priority += 1;
                }
                if countdown == 2 {
                    pending = Some((bug, 1));
                } else {
                    bug.priority += i32::from(opcode == op::MONITOREXIT);
                    bugs.report(bug);
                }
            }
            match opcode {
                op::PUTFIELD if at.previous[0] != op::ALOAD_0 => {
                    let stored = field_operand(&at);
                    if let Some(field) = stored.filter(|field| locked.as_ref() == Some(field)) {
                        let is_null = scan.stack.item(0).borrow().is_null;
                        let priority = if is_null { NORMAL_PRIORITY } else { HIGH_PRIORITY };
                        pending = Some((describe(&method, &field, priority, at.instruction.pc), 2));
                    }
                }
                op::MONITOREXIT => pending = None,
                op::MONITORENTER => locked = None,
                _ => {}
            }
            stage = match stage {
                Stage::Start if opcode == op::ALOAD_0 => Stage::ThisLoaded,
                Stage::ThisLoaded if opcode == op::GETFIELD => {
                    Stage::FieldLoaded(field_operand(&at))
                }
                Stage::FieldLoaded(field) if opcode == op::DUP => Stage::Duplicated(field),
                Stage::Duplicated(field) if at.instruction.is_store() => Stage::Stored(field),
                Stage::Stored(field) if opcode == op::MONITORENTER => {
                    locked = field;
                    Stage::Start
                }
                _ => Stage::Start,
            };
        }
    }
    Ok(())
}

fn field_operand(at: &At) -> Field {
    at.found_field().ok().flatten().map(|field| field.id)
}

fn describe(method: &MethodContext, field: &MemberId, priority: i32, pc: usize) -> BugInstance {
    let mut bug = method.bug("ML_SYNC_ON_FIELD_TO_GUARD_CHANGING_THAT_FIELD", priority);
    bug.annotations.push(method.class.known_field(field));
    bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(pc)));
    bug
}

/// Whether the smallest `try` block around an instruction ends there.
fn ends_try_block(method: &MethodContext, pc: usize) -> bool {
    let around = method.code.handlers.iter().map(|h| (usize::from(h.start_pc), usize::from(h.end_pc)));
    let around = around.filter(|(start, end)| (*start..=*end).contains(&pc));
    around.min_by_key(|(start, end)| end - start).is_some_and(|(_, end)| end == pc)
}
