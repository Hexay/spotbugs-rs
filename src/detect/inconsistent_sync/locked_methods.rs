//! Which methods are only called with a lock held, with a port of `SelfCalls`.

use super::{is_like_constructor, Analyzed};
use crate::classfile::instructions::op;
use crate::classfile::{Member, MemberRef};
use crate::dataflow::{LockChecker, MethodAnalyses, Result};
use crate::detect::context::{ClassContext, ACC_PUBLIC, ACC_STATIC, ACC_SYNCHRONIZED};

/// A call of a method that is not public by one of the same class, both by their index.
struct SelfCall {
    caller: usize,
    called: usize,
    /// Whether the caller holds the lock of the receiver.
    is_locked: bool,
}

/// `methods` has an entry for each method of the class.
pub fn find_locked_methods<'a>(
    class: &ClassContext<'a>,
    methods: &[Option<Analyzed<'a>>],
) -> Result<Vec<&'a Member>> {
    let mut calls = Vec::new();
    for (caller, analyzed) in methods.iter().enumerate() {
        if let Some(Analyzed { analyses, .. }) = analyzed {
            find_self_calls(class, caller, analyses, &mut calls)?;
        }
    }
    let all = &class.class.methods;
    let is_public = |m: &Member| m.access & ACC_PUBLIC != 0 && !is_like_constructor(&m.name);
    let is_synchronized = |m: &Member| m.access & ACC_SYNCHRONIZED != 0;
    let mut unlocked: Vec<bool> = all.iter().map(is_public).collect();
    let mut locked: Vec<bool> = all.iter().map(is_synchronized).collect();
    spread(&calls, &mut unlocked, |call, is_caller_unlocked| !call.is_locked && is_caller_unlocked);
    spread(&calls, &mut locked, |call, is_caller_locked| call.is_locked || is_caller_locked);
    let states = unlocked.into_iter().zip(locked);
    let found = all.iter().zip(states).filter(|(_, (unlocked, locked))| *locked && !unlocked);
    Ok(found.map(|(method, _)| method).collect())
}

/// Marks the called methods until nothing changes.
fn spread(calls: &[SelfCall], marks: &mut [bool], is_marked: impl Fn(&SelfCall, bool) -> bool) {
    let mut has_changed = true;
    while has_changed {
        has_changed = false;
        for call in calls {
            if !marks[call.called] && is_marked(call, marks[call.caller]) {
                marks[call.called] = true;
                has_changed = true;
            }
        }
    }
}

fn find_self_calls(
    class: &ClassContext,
    caller: usize,
    analyses: &MethodAnalyses,
    calls: &mut Vec<SelfCall>,
) -> Result<()> {
    let cfg = &analyses.cfg;
    let mut locks = None;
    for at in cfg.locations() {
        let instruction = cfg.code.instruction(at.handle);
        let Some(reference) = instruction.reference().filter(|_| instruction.is_call()) else {
            continue;
        };
        let is_static = instruction.opcode == op::INVOKESTATIC;
        let Some(called) = find_called(class, reference, is_static) else { continue };
        let mut is_locked = false;
        if !is_static {
            if locks.is_none() {
                locks = Some(LockChecker::new(analyses)?);
            }
            let locked = locks.as_ref().map(|locks| locks.at(at)).transpose()?;
            let frame = analyses.value_numbers()?.at(at)?;
            if frame.frame.is_valid() {
                let receiver = *frame.frame.stack_value(instruction.consumed() - 1)?;
                is_locked = locked.is_some_and(|locked| locked.is_locked(receiver));
            }
        }
        calls.push(SelfCall { caller, called, is_locked });
    }
    Ok(())
}

fn find_called(class: &ClassContext, called: MemberRef, is_static: bool) -> Option<usize> {
    if called.class != class.class.name {
        return None;
    }
    let methods = &class.class.methods;
    let index = methods.iter().position(|method| {
        method.name == called.name
            && method.descriptor == called.descriptor
            && (method.access & ACC_STATIC != 0) == is_static
    })?;
    (methods[index].access & ACC_PUBLIC == 0).then_some(index)
}
