//! Port of `InfiniteLoop`: loops whose condition never changes.

use super::branch_reach::{BackwardsBranch, BackwardsReach, Jump};
use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, SourceLine, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;
use crate::stack::{At, Constant, ItemRef, OpcodeStack};

const KIND: &str = "IL_INFINITE_LOOP";

struct ForwardBranch {
    jump: Jump,
    compared: [ItemRef; 2],
}

struct Loops<'a> {
    method: &'a MethodContext<'a>,
    /// Register and program counter of each write.
    writes: Vec<(i32, i32)>,
    reach: BackwardsReach,
    backward: JavaHashMap<BackwardsBranch, ()>,
    conditional: Vec<ForwardBranch>,
    forward: Vec<Jump>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut loops = Loops {
            method: &method,
            writes: Vec::new(),
            reach: BackwardsReach::default(),
            backward: JavaHashMap::new(),
            conditional: Vec::new(),
            forward: Vec::new(),
        };
        let mut comparison = None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            if !scan.stack.is_top() {
                if at.instruction.is_store() {
                    let register = at.instruction.register().map(i32::from);
                    loops.writes.extend(register.map(|register| (register, at.pc())));
                }
                let compared = comparison.take();
                if matches!(at.opcode(), op::FCMPL..=op::DCMPG) {
                    comparison = Some([scan.stack.item(0), scan.stack.item(1)]);
                } else {
                    loops.see(&at, &scan.stack, compared, bugs);
                }
            }
            for target in at.instruction.targets() {
                loops.add_forward(at.pc(), target as i32);
            }
        }
        loops.check_backward_branches(&scan.stack, bugs);
    }
    Ok(())
}

impl Loops<'_> {
    fn add_forward(&mut self, from: i32, to: i32) {
        if from < to {
            self.forward.push(Jump { from, to });
        }
    }

    fn see(
        &mut self,
        at: &At,
        stack: &OpcodeStack,
        comparison: Option<[ItemRef; 2]>,
        bugs: &mut BugReporter,
    ) {
        let from = at.pc();
        let mut targets = at.instruction.targets();
        match at.opcode() {
            op::IRETURN..=op::RETURN | op::ATHROW => self.add_forward(from, i32::MAX),
            op::GOTO => self.see_goto(Jump { from, to: targets[0] as i32 }, stack),
            op::TABLESWITCH | op::LOOKUPSWITCH => {
                targets.sort_unstable();
                targets.dedup();
                for to in targets.into_iter().map(|to| to as i32).filter(|to| *to > from) {
                    let compared = [stack.item(0), stack.item(0)];
                    self.conditional.push(ForwardBranch { jump: Jump { from, to }, compared });
                }
            }
            _ if at.instruction.is_if() => {
                let jump = Jump { from, to: targets[0] as i32 };
                self.reach.add(jump);
                let is_binary = matches!(at.opcode(), op::IF_ICMPEQ..=op::IF_ACMPNE);
                let compared = match comparison {
                    _ if is_binary => [stack.item(0), stack.item(1)],
                    Some(compared) => compared,
                    None => [stack.item(0), stack.item(0)],
                };
                if jump.to > from {
                    self.conditional.push(ForwardBranch { jump, compared });
                } else if self.furthest_jump(jump.to) <= from {
                    self.check_condition(at, jump, is_binary, compared, stack, bugs);
                }
            }
            _ => {}
        }
    }

    fn see_goto(&mut self, jump: Jump, stack: &OpcodeStack) {
        if jump.to >= jump.from {
            return;
        }
        let last_update_count = stack.last_update_count();
        let is_invariant = |register: &i32| stack.last_update(*register) < jump.to;
        let invariant_registers: Vec<i32> = (0..last_update_count).filter(is_invariant).collect();
        if !invariant_registers.is_empty() {
            let branch = BackwardsBranch { jump, invariant_registers, last_update_count };
            self.backward.insert(branch, ());
        }
        self.reach.add(jump);
    }

    fn furthest_jump(&self, from: i32) -> i32 {
        let from = self.reach.start_of(from);
        let jumps = self.forward.iter().filter(|jump| jump.from >= from);
        jumps.map(|jump| jump.to).max().unwrap_or(i32::MIN)
    }

    /// A conditional jump back to the start of the loop.
    fn check_condition(
        &self,
        at: &At,
        jump: Jump,
        is_binary: bool,
        compared: [ItemRef; 2],
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) {
        let start = self.reach.start_of(jump.to);
        let is_constant = |item: &ItemRef| {
            let item = item.borrow();
            match item.register {
                0.. => stack.last_update(item.register) < start,
                _ => item.constant.is_some(),
            }
        };
        let registers = [0, 1].map(|index| compared[index].borrow().register);
        let mut bug = self.method.bug_at(KIND, HIGH_PRIORITY, at.instruction.pc);
        if is_binary {
            if !compared.iter().all(is_constant) || !is_taken(at.opcode(), &compared) {
                return;
            }
            for register in registers.into_iter().filter(|register| *register >= 0) {
                self.add_variable(&mut bug, register, jump);
            }
        } else {
            let register = registers[0];
            if !is_constant(&compared[0]) || self.is_written(register, jump.to, jump.from) {
                return;
            }
            if register >= 0 {
                self.add_variable(&mut bug, register, jump);
                let line = self.line_at(stack.last_update(register));
                bug.annotations.push(BugAnnotation::SourceLine(line));
            }
        }
        let has_variable =
            bug.annotations.iter().any(|a| matches!(a, BugAnnotation::LocalVariable(_)));
        bug.priority = if self.expects_end(jump.from) {
            LOW_PRIORITY
        } else if !has_variable && self.method.method.name == "run" {
            NORMAL_PRIORITY
        } else {
            HIGH_PRIORITY
        };
        bugs.report(bug);
    }

    /// Whether an exception that means the end of some input is caught.
    fn expects_end(&self, pc: i32) -> bool {
        let constants = &self.method.class.class.constants;
        self.method.code.handlers.iter().any(|handler| {
            (i32::from(handler.start_pc)..=i32::from(handler.end_pc)).contains(&pc)
                && matches!(
                    constants.class_name(handler.catch_type),
                    Ok("java/io/EOFException" | "java/lang/NoSuchElementException")
                )
        })
    }

    /// Loops that jump back unconditionally and have a single way out.
    fn check_backward_branches(&self, stack: &OpcodeStack, bugs: &mut BugReporter) {
        for branch in self.backward.keys() {
            let start = self.reach.start_of(branch.jump.to);
            let end = branch.jump.from;
            let leaves =
                |jump: &Jump| start < jump.from && jump.from < end && end < jump.to;
            let mut exits = self.conditional.iter().filter(|exit| leaves(&exit.jump));
            let (Some(exit), None) = (exits.next(), exits.next()) else { continue };
            let has_other_exit =
                self.forward.iter().any(|jump| jump.from != exit.jump.from && leaves(jump));
            if has_other_exit || !exit.compared.iter().all(|item| branch.keeps(item)) {
                continue;
            }
            if let Some(bug) = self.describe(branch, exit, start, stack) {
                bugs.report(bug);
            }
        }
    }

    fn describe(
        &self,
        branch: &BackwardsBranch,
        exit: &ForwardBranch,
        start: i32,
        stack: &OpcodeStack,
    ) -> Option<BugInstance> {
        let end = branch.jump.from;
        let top = self.line_at(branch.jump.to).lines.0;
        let loop_bottom = SourceLine { role: SourceLine::LOOP_BOTTOM_ROLE, ..self.line_at(end) };
        let bottom = loop_bottom.lines.0;
        let mut bug = self.method.bug_at(KIND, HIGH_PRIORITY, exit.jump.from as usize);
        bug.annotations.push(BugAnnotation::SourceLine(loop_bottom));
        let first_register = exit.compared[0].borrow().register;
        for (index, item) in exit.compared.iter().enumerate() {
            let item = item.borrow();
            let register = item.register;
            let is_first = index == 0;
            // The original does not look for writes if the first value is a constant.
            if (!is_first || item.constant.is_none()) && self.is_written(register, start, end) {
                return None;
            }
            let is_new = register >= 0 && (is_first || register != first_register);
            if !is_new || item.constant.is_some() {
                continue;
            }
            let line = self.line_at(stack.last_update(register));
            let changed = line.lines.1;
            if top != -1 && changed != -1 && (top..bottom).contains(&changed) {
                return None;
            }
            self.add_variable(&mut bug, register, Jump { from: exit.jump.from, to: end });
            let line = SourceLine { role: SourceLine::LAST_CHANGE_ROLE, ..line };
            bug.annotations.push(BugAnnotation::SourceLine(line));
        }
        Some(bug)
    }

    fn add_variable(&self, bug: &mut BugInstance, register: i32, jump: Jump) {
        let variable = self.method.local_variable(register, jump.from, jump.to);
        bug.annotations.push(BugAnnotation::LocalVariable(variable));
    }

    fn is_written(&self, register: i32, first: i32, last: i32) -> bool {
        self.writes.iter().any(|(r, pc)| *r == register && (first..=last).contains(pc))
    }

    fn line_at(&self, pc: i32) -> SourceLine {
        self.method.source_line_at(pc as usize)
    }
}

/// Whether two constants lead to the jump; true if they are unknown.
fn is_taken(opcode: u8, compared: &[ItemRef; 2]) -> bool {
    let constant = |index: usize| match compared[index].borrow().constant {
        Some(Constant::Int(value)) => Some(value),
        _ => None,
    };
    let (Some(second), Some(first)) = (constant(0), constant(1)) else { return true };
    match opcode {
        op::IF_ICMPLT => first < second,
        op::IF_ICMPLE => first <= second,
        op::IF_ICMPGT => first > second,
        op::IF_ICMPGE => first >= second,
        op::IF_ICMPEQ => first == second,
        op::IF_ICMPNE => first != second,
        _ => true,
    }
}
