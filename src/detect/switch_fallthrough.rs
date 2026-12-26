//! Port of `SwitchFallthrough`: cases that run into the next one, and values that this overwrites.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use super::switch_handler::Switches;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, SourceLine, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::stack::{At, OpcodeStack};

const ACC_ENUM: u16 = 0x4000;
const DEAD_STORE: &str = "SF_DEAD_STORE_DUE_TO_SWITCH_FALLTHROUGH";
const DEAD_STORE_BEFORE_THROW: &str = "SF_DEAD_STORE_DUE_TO_SWITCH_FALLTHROUGH_TO_THROW";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut visitor = MethodVisitor::new(&method, bugs);
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            visitor.visit(&at, &scan.stack)?;
        }
        visitor.report();
    }
    Ok(())
}

/// Variables and fields of `this` that were written, but not read since.
#[derive(Default, Clone)]
struct Stores {
    registers: BTreeSet<u16>,
    fields: HashSet<Rc<MemberId>>,
}

struct MethodVisitor<'a, 'b> {
    method: &'a MethodContext<'a>,
    bugs: &'b mut BugReporter,
    found: BugAccumulator,
    fallthroughs: Vec<SourceLine>,
    priority: i32,
    switches: Switches,
    /// Whether the code before the instruction can run into it.
    is_reachable: bool,
    last_pc: usize,
    furthest_jump: i64,
    stores: Stores,
    stores_before_fallthrough: Stores,
    /// Target and whether it is conditional, by position.
    branches: BTreeMap<i64, (i64, bool)>,
    /// Of the enum whose ordinal is about to be switched on.
    enum_size: Option<usize>,
    has_hash_code: bool,
}

impl<'a, 'b> MethodVisitor<'a, 'b> {
    fn new(method: &'a MethodContext<'a>, bugs: &'b mut BugReporter) -> Self {
        Self {
            method,
            bugs,
            found: BugAccumulator::default(),
            fallthroughs: Vec::new(),
            priority: NORMAL_PRIORITY,
            switches: Switches::default(),
            is_reachable: false,
            last_pc: 0,
            furthest_jump: -1,
            stores: Stores::default(),
            stores_before_fallthrough: Stores::default(),
            branches: BTreeMap::new(),
            enum_size: None,
            has_hash_code: false,
        }
    }

    fn visit(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let instruction = &at.instruction;
        let pc = instruction.pc as i64;
        if let Some(target) = instruction.branch_target() {
            self.branches.insert(pc, (target, instruction.is_if()));
        }
        self.check_fallthrough(instruction.pc);
        let ends_case = match instruction.opcode {
            op::TABLESWITCH | op::LOOKUPSWITCH | op::IRETURN..=op::RETURN => true,
            _ => self.jumps_past_next_case(instruction),
        };
        if ends_case {
            self.clear_stores();
        }
        self.track_fields(instruction, stack)?;
        if instruction.opcode == op::ATHROW {
            self.check_throw(instruction.pc);
        }
        self.track_registers(instruction);
        self.track_enum(instruction)?;
        self.track_control_flow(instruction)?;
        self.has_hash_code = self.is_call_of(instruction, "hashCode")?;
        self.last_pc = instruction.pc;
        Ok(())
    }

    fn check_fallthrough(&mut self, pc: usize) {
        let position = pc as i64;
        let is_default = self.switches.default_case() == Some(position);
        let is_case = self.switches.is_on_case(position);
        if !self.is_reachable || !(is_default || is_case) {
            return;
        }
        self.stores_before_fallthrough = self.stores.clone();
        if !is_default {
            self.fallthroughs.push(self.method.source_lines_between(self.last_pc, pc));
        } else if position >= self.furthest_jump {
            self.check_missing_default();
        }
    }

    /// Only switches that start close to the line before them count.
    fn check_missing_default(&mut self) {
        let Some(switch) = self.switches.innermost() else { return };
        let lines =
            self.method.source_lines_between(switch.pc as usize, switch.last_target as usize - 1);
        let Some(table) = self.method.line_numbers() else { return };
        let earlier = table.iter().filter(|(pc, _)| i64::from(*pc) < switch.pc);
        let start_line = lines.lines.0;
        let earlier = earlier.map(|(_, line)| i32::from(*line)).filter(|line| *line < start_line);
        // Without a line before it, the difference overflows in the original.
        if earlier.max().is_some_and(|line| start_line - line > 5) {
            return;
        }
        let bug = self.method.bug("SF_SWITCH_NO_DEFAULT", NORMAL_PRIORITY);
        self.found.add(bug, lines, self.bugs);
    }

    /// Port of `isBranchTargetOutsideOfNextCase`, false for anything but jumps.
    fn jumps_past_next_case(&mut self, instruction: &Instruction) -> bool {
        let Some(target) = instruction.branch_target() else { return false };
        let bytecode = &self.method.code.bytecode;
        if usize::try_from(target).is_ok_and(|t| bytecode.get(t) == Some(&op::GOTO)) {
            return true;
        }
        let pc = instruction.pc as i64;
        let Some(next_case) = self.switches.next_case(pc) else { return true };
        if target < pc && instruction.next_pc() as i64 == next_case {
            let loop_test = self.branches.range(target + 1..).next();
            if loop_test.is_some_and(|(_, (exit, is_if))| !is_if || *exit > next_case) {
                return true;
            }
        }
        let is_before_switch = self.switches.innermost().is_some_and(|switch| target < switch.pc);
        target > next_case || is_before_switch
    }

    fn track_fields(&mut self, instruction: &Instruction, stack: &OpcodeStack) -> Result<()> {
        let object = match instruction.opcode {
            op::GETFIELD => 0,
            op::PUTFIELD => 1,
            _ => return Ok(()),
        };
        if stack.depth() <= object || stack.item(object).borrow().register != 0 {
            return Ok(());
        }
        let Some(field) = self.method.found_field(instruction)? else { return Ok(()) };
        if instruction.opcode == op::GETFIELD {
            self.stores.fields.remove(&field.id);
            return Ok(());
        }
        if self.stores.fields.contains(&field.id)
            && self.stores_before_fallthrough.fields.contains(&field.id)
        {
            let annotation = self.method.class.known_field(&field.id);
            self.report_dead_store(DEAD_STORE, instruction.pc, annotation);
        }
        self.stores.fields.insert(field.id);
        Ok(())
    }

    fn check_throw(&mut self, pc: usize) {
        let is_covered = self.method.code.handlers.iter().any(|handler| {
            (usize::from(handler.start_pc)..=usize::from(handler.end_pc)).contains(&pc)
        });
        let earlier = &self.stores_before_fallthrough.registers;
        let dead = self.stores.registers.intersection(earlier).next().copied();
        if let Some(register) = dead.filter(|_| !is_covered) {
            self.report_dead_store(DEAD_STORE_BEFORE_THROW, pc, self.variable(register, pc));
        }
        self.clear_stores();
    }

    fn track_registers(&mut self, instruction: &Instruction) {
        let Some(register) = instruction.register() else { return };
        let pc = instruction.pc;
        if instruction.is_load() {
            self.stores.registers.remove(&register);
        } else if instruction.is_store() && !self.is_handler(pc) {
            let is_overwritten = !self.stores.registers.insert(register);
            if is_overwritten && self.stores_before_fallthrough.registers.contains(&register) {
                self.report_dead_store(DEAD_STORE, pc, self.variable(register, pc));
            }
        }
    }

    fn is_handler(&self, pc: usize) -> bool {
        self.method.code.handlers.iter().any(|handler| usize::from(handler.handler_pc) == pc)
    }

    fn track_enum(&mut self, instruction: &Instruction) -> Result<()> {
        if self.is_call_of(instruction, "ordinal")? {
            let name = self.method.member(instruction)?.class;
            let class = self.method.class.shared.classes.get(name).ok();
            let is_enum = |superclass: Option<&str>| superclass == Some("java/lang/Enum");
            if let Some(class) = class.filter(|class| is_enum(class.superclass.as_deref())) {
                let constants = class.fields.iter().filter(|field| field.access & ACC_ENUM != 0);
                self.enum_size = Some(constants.count());
            }
        } else if !matches!(instruction.opcode, op::TABLESWITCH | op::LOOKUPSWITCH | op::IALOAD) {
            self.enum_size = None;
        }
        Ok(())
    }

    fn track_control_flow(&mut self, instruction: &Instruction) -> Result<()> {
        self.is_reachable = match instruction.opcode {
            // The first of the two switches that javac makes of a switch on strings.
            op::TABLESWITCH | op::LOOKUPSWITCH if self.has_hash_code => return Ok(()),
            op::TABLESWITCH | op::LOOKUPSWITCH => {
                self.furthest_jump = -1;
                if let Some((default_case, cases)) = instruction.switch_targets() {
                    let pc = instruction.pc as i64;
                    self.switches.enter(pc, default_case, cases, self.enum_size);
                }
                false
            }
            op::GOTO | op::GOTO_W => {
                let target = instruction.branch_target();
                let leaves_case =
                    self.jumps_past_next_case(instruction) || self.switches.last_case() == target;
                if !leaves_case {
                    return Ok(());
                }
                self.furthest_jump = self.furthest_jump.max(target.unwrap_or(-1));
                false
            }
            op::ATHROW | op::IRETURN..=op::RETURN => false,
            op::INVOKESTATIC => {
                let called = self.method.member(instruction)?;
                (called.class, called.name) != ("java/lang/System", "exit")
            }
            _ => true,
        };
        Ok(())
    }

    /// Whether the instruction calls an instance method `int name()`.
    fn is_call_of(&self, instruction: &Instruction, name: &str) -> Result<bool> {
        if instruction.opcode != op::INVOKEVIRTUAL {
            return Ok(false);
        }
        let called = self.method.member(instruction)?;
        Ok((called.name, called.descriptor) == (name, "()I"))
    }

    fn variable(&self, register: u16, pc: usize) -> BugAnnotation {
        let pc = pc as i32;
        BugAnnotation::LocalVariable(self.method.local_variable(register.into(), pc - 1, pc))
    }

    fn report_dead_store(&mut self, kind: &str, pc: usize, target: BugAnnotation) {
        self.priority = HIGH_PRIORITY;
        let mut bug = self.method.bug(kind, HIGH_PRIORITY);
        bug.annotations.push(target);
        self.found.add(bug, self.method.accumulated_line_at(pc), self.bugs);
    }

    fn clear_stores(&mut self) {
        self.stores = Stores::default();
        self.stores_before_fallthrough = Stores::default();
    }

    fn report(mut self) {
        let is_habit = self.fallthroughs.len() >= 4 && self.priority == NORMAL_PRIORITY;
        let priority = if is_habit { LOW_PRIORITY } else { self.priority };
        for line in self.fallthroughs {
            let bug = self.method.bug("SF_SWITCH_FALLTHROUGH", priority);
            self.found.add(bug, line, self.bugs);
        }
        self.found.report(self.bugs);
    }
}
