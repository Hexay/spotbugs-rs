//! The types of the values that are stored in fields.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::analysis::MemberId;
use crate::cfg::{Cfg, Handle, Operand};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::detect::context::ClassContext;
use crate::detect::method_context::MethodContext;

/// From the classes visited so far, as in the original.
#[derive(Default)]
pub struct StoredValues(HashMap<Rc<MemberId>, HashSet<Rc<str>>>);

/// The stack before an instruction.
struct Seen {
    is_known: bool,
    is_jump_target: bool,
    depth: usize,
    top: Rc<str>,
}

impl StoredValues {
    /// Whether nothing mutable is ever stored, as far as it is known. False without any store.
    pub fn are_immutable(&self, field: &MemberId, class: &ClassContext) -> bool {
        let stored = self.0.get(field);
        stored.is_some_and(|types| !types.iter().any(|kind| class.is_mutable_type(kind)))
    }

    /// `collectData`
    pub fn collect(&mut self, method: &MethodContext) -> Result<()> {
        if !may_store(method)? {
            method.check_cfg();
            return Ok(());
        }
        // TODO: log errors other than skipped methods.
        let Ok(analyses) = method.analyses() else { return Ok(()) };
        let (cfg, code) = (&analyses.cfg, &analyses.cfg.code);
        let stacks = stacks(method)?;
        let shared = method.class.shared;
        for at in cfg.locations() {
            let instruction = code.instruction(at.handle);
            let is_static = instruction.opcode == op::PUTSTATIC;
            let Some(field) = instruction.member() else { continue };
            if !is_static && instruction.opcode != op::PUTFIELD {
                continue;
            }
            let field = MemberId::as_ref(field);
            let field = shared.stack.members.field(&shared.classes, field, is_static);
            let stored = self.0.entry(field).or_default();
            let Some(seen) = stacks.get(&code.position(at.handle)) else { continue };
            if seen.is_known {
                stored.insert(seen.top.clone());
            }
            if !seen.is_jump_target || !is_referred_to(method, cfg, at.handle) {
                continue;
            }
            for edge in cfg.incoming(at.block) {
                let last = cfg.block(cfg.edge(*edge).source).last();
                let before = last.and_then(|last| stacks.get(&code.position(last)));
                if let Some(before) = before.filter(|before| before.depth > 1) {
                    stored.insert(before.top.clone());
                }
            }
        }
        Ok(())
    }
}

/// Also through the compiler's access methods, whose calls are replaced in the control flow graph.
fn may_store(method: &MethodContext) -> Result<bool> {
    for instruction in method.instructions() {
        let instruction = instruction?;
        let stores = match instruction.opcode {
            op::PUTFIELD | op::PUTSTATIC => true,
            op::INVOKESTATIC => method.member(&instruction)?.name.starts_with("access$"),
            _ => false,
        };
        if stores {
            return Ok(true);
        }
    }
    Ok(false)
}

fn stacks(method: &MethodContext) -> Result<HashMap<i32, Seen>> {
    let mut stacks = HashMap::new();
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next_instruction()? {
        let stack = &scan.stack;
        stacks.insert(at.pc(), Seen {
            is_known: !stack.is_top(),
            is_jump_target: stack.is_jump_target(at.pc()),
            depth: stack.depth(),
            top: stack.item(0).borrow().signature.clone(),
        });
    }
    Ok(stacks)
}

/// `InstructionHandle.hasTargeters`: jumps can disappear when the graph is built.
fn is_referred_to(method: &MethodContext, cfg: &Cfg, handle: Handle) -> bool {
    let code = &cfg.code;
    let is_jump_target = || {
        code.handles().any(|from| match &code.instruction(from).operand {
            Operand::Jump(target) => *target == handle,
            Operand::Switch { default, cases } => {
                *default == handle || cases.iter().any(|case| case.target == handle)
            }
            _ => false,
        })
    };
    let pc = code.position(handle);
    let is_line = || {
        let lines = method.line_numbers().unwrap_or_default();
        lines.iter().any(|(start, _)| i32::from(*start) == pc)
    };
    let end = code.next(handle).map(|next| code.position(next));
    let is_edge = |start: u16, stop: i32| i32::from(start) == pc || Some(stop) == end;
    let mut variables = method.code.local_variables().unwrap_or_default().iter();
    let mut handlers = method.code.handlers.iter();
    is_jump_target()
        || is_line()
        || variables.any(|v| is_edge(v.start_pc, i32::from(v.start_pc) + i32::from(v.length)))
        || handlers.any(|h| i32::from(h.handler_pc) == pc || is_edge(h.start_pc, h.end_pc.into()))
}
