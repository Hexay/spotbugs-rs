//! Port of `FindUnreleasedLock`: a `java.util.concurrent` lock that is not released on every path.

use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::Classes;
use crate::bugs::{
    BugAccumulator, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Cfg, EdgeId, Instruction, Location, EXIT};
use crate::classfile::instructions::op;
use crate::classfile::{reader, Constant};
use crate::dataflow::{
    AnalysisError, Dataflow, MethodAnalyses, NullValues, Resource, ResourceFrame, ResourceStatus,
    ResourceValues, Result, ValueNumber, ValueNumbering,
};

const JAVA_5: u16 = 49;

/// Follows the lock that one call of `lock` acquires.
struct LockTracker<'a> {
    cfg: Rc<Cfg>,
    classes: &'a Classes<'a>,
    numbers: Rc<Dataflow<ValueNumbering<'a>>>,
    null_values: Rc<Dataflow<NullValues<'a>>>,
    creation: Location,
    lock: ValueNumber,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    if class.class.major < JAVA_5 || !calls_locks(class) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let has_call = method.has_opcode(&[op::INVOKEVIRTUAL, op::INVOKEINTERFACE]);
        if has_call && !method.method.name.to_lowercase().contains("lock") {
            let mut found = BugAccumulator::default();
            // TODO: log the errors.
            let _ = analyze(&method, &mut found, bugs);
            found.report(bugs);
        }
    }
    Ok(())
}

/// Calls of the interface `Lock` do not count.
fn calls_locks(class: &ClassContext) -> bool {
    let constants = &class.class.constants;
    constants.iter().any(|constant| match constant {
        Constant::Methodref { class, .. } => constants
            .class_name(*class)
            .is_ok_and(|name| name.starts_with("java/util/concurrent/locks")),
        _ => false,
    })
}

fn analyze(
    method: &MethodContext,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    let numbers = analyses.value_numbers()?;
    let null_values = analyses.null_values()?;
    let classes = analyses.knowledge().classes;
    let cfg = &analyses.cfg;
    let mut acquired = Vec::new();
    for at in cfg.locations() {
        if is_lock_call(cfg.code.instruction(at.handle), "lock", classes) {
            acquired.push((at, *numbers.at(at)?.frame.peek()?));
        }
    }
    for (creation, lock) in acquired {
        let tracker = LockTracker {
            cfg: cfg.clone(),
            classes,
            numbers: numbers.clone(),
            null_values: null_values.clone(),
            creation,
            lock,
        };
        let Some((kind, priority)) = check(&analyses, tracker)? else { continue };
        let bug = method.method_gen_bug(kind, priority, cfg);
        found.add(bug, method.source_line_of(cfg, creation), bugs);
    }
    Ok(())
}

fn check(
    analyses: &MethodAnalyses,
    tracker: LockTracker,
) -> Result<Option<(&'static str, i32)>> {
    // It never ignores implicit exceptions, so their accuracy does not matter.
    let values = ResourceValues::new(analyses.cfg.clone(), tracker, false);
    let states = Dataflow::run(values, analyses.search())?;
    Ok(match states.result(EXIT).status {
        ResourceStatus::Open => Some(("UL_UNRELEASED_LOCK", HIGH_PRIORITY)),
        ResourceStatus::OpenOnException => {
            Some(("UL_UNRELEASED_LOCK_EXCEPTION_PATH", NORMAL_PRIORITY))
        }
        ResourceStatus::ClosedWithoutOpened => Some(("CWO_CLOSED_WITHOUT_OPENED", LOW_PRIORITY)),
        _ => None,
    })
}

fn is_lock_call(instruction: &Instruction, name: &str, classes: &Classes) -> bool {
    let is_virtual = matches!(instruction.opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE);
    instruction.reference().filter(|_| is_virtual).is_some_and(|called| {
        (called.name, called.descriptor) == (name, "()V")
            && classes.is_subtype(called.class, "java/util/concurrent/locks/Lock")
    })
}

impl Resource for LockTracker<'_> {
    fn is_closed_by(&self, instruction: &Instruction, fact: &ResourceFrame) -> Result<bool> {
        Ok(is_lock_call(instruction, "unlock", self.classes) && *fact.slots.peek()?)
    }

    fn ignores_exception(&self, edge: EdgeId) -> bool {
        let Some(at) = self.cfg.thrower_location(edge) else { return false };
        let instruction = self.cfg.code.instruction(at.handle);
        let Some(name) = instruction.reference().map(|member| member.name) else { return false };
        if instruction.opcode == op::GETFIELD {
            let receiver = || self.null_values.at(at)?.frame.peek().copied();
            // TODO: log the error.
            return name == "lock" || receiver().is_ok_and(|receiver| receiver.is_non_null());
        }
        instruction.is_call()
            && (name.starts_with("access$")
                || matches!(name, "readLock" | "writeLock" | "lock" | "unlock"))
    }

    fn transfer(
        &self,
        at: Location,
        instruction: &Instruction,
        fact: &mut ResourceFrame,
    ) -> Result<()> {
        let new_status = if fact.status == ResourceStatus::ClosedWithoutOpened {
            None
        } else if at == self.creation {
            Some(ResourceStatus::Open)
        } else if self.is_closed_by(instruction, fact)? {
            Some(match fact.status {
                ResourceStatus::NotOpenOnException => ResourceStatus::ClosedWithoutOpened,
                _ => ResourceStatus::Closed,
            })
        } else {
            None
        };
        fact.model(instruction, |_| false, false)?;
        let values = self.numbers.after(at)?;
        for (slot, word) in fact.slots.slots_mut().iter_mut().enumerate() {
            let missing = || AnalysisError::Failed(format!("no value number for slot {slot}"));
            let value = values.frame.slots().get(slot).ok_or_else(missing)?;
            *word |= values.may_be_same(self.lock, *value);
        }
        fact.status = new_status.unwrap_or(fact.status);
        Ok(())
    }
}
