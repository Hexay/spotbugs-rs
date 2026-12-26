//! Port of `FindInstanceLockOnSharedStaticData`: static fields guarded by the lock of an instance.

use super::context::{ClassContext, ACC_FINAL, ACC_STATIC, ACC_SYNCHRONIZED};
use crate::analysis::MemberId;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::Item;

/// The original only forgets this at classes with a static field that is not final.
#[derive(Default)]
pub struct Lock {
    is_held: bool,
    field: Option<MemberId>,
    is_class: bool,
}

impl Lock {
    fn enter(&mut self, class: &ClassContext, object: &Item) {
        self.is_held = true;
        self.field = object.field().cloned();
        if self.field.is_some() {
            return;
        }
        let name = object.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        // A missing class leaves the previous answer in place.
        if name.map_or(true, |name| class.shared.classes.get(name).is_ok()) {
            self.is_class = name == Some("java/lang/Class");
        }
    }

    fn protects_static_data(&self) -> bool {
        self.field.as_ref().is_some_and(|field| field.is_static) || self.is_class
    }
}

pub fn visit(lock: &mut Lock, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.fields.iter().any(|f| f.access & (ACC_STATIC | ACC_FINAL) == ACC_STATIC) {
        *lock = Lock::default();
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let locks_instance =
            method.method.access & (ACC_SYNCHRONIZED | ACC_STATIC) == ACC_SYNCHRONIZED;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            match at.opcode() {
                op::MONITORENTER => lock.enter(class, &scan.stack.item(0).borrow()),
                op::MONITOREXIT => {
                    lock.is_held = false;
                    lock.field = None;
                }
                op::PUTSTATIC => {
                    let Ok(Some(field)) = at.found_field() else { continue };
                    let is_protected = lock.protects_static_data();
                    let guard = if locks_instance && !(lock.is_held && is_protected) {
                        "synchronized method"
                    } else if lock.is_held && !is_protected {
                        "synchronization lock"
                    } else {
                        continue;
                    };
                    let kind = "SSD_DO_NOT_USE_INSTANCE_LOCK_ON_SHARED_STATIC_DATA";
                    let mut bug = method.bug(kind, NORMAL_PRIORITY);
                    bug.annotations.extend([&*field.id.name, guard].map(BugAnnotation::string));
                    found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
                }
                _ => {}
            }
        }
    }
    found.report(bugs);
    Ok(())
}
