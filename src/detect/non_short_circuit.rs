//! Port of `FindNonShortCircuit`: `&` or `|` between booleans where `&&` or `||` was probably meant.

use super::context::ClassContext;
use crate::bugs::{
    BugAccumulator, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::OpcodeStack;

/// Longer ago than any boolean value that matters.
const LONG_AGO: u32 = 1_000_000;

/// What the instructions that compute a boolean value do.
#[derive(Clone, Copy, Default)]
struct Effects {
    is_dangerous: bool,
    accesses_array: bool,
    calls_method: bool,
}

#[derive(Default)]
struct Search {
    /// How much of `iconst_1; goto; iconst_0` was seen.
    literal_stage: u8,
    /// The operator, right after it.
    operator: Option<u8>,
    distance: u32,
    current: Effects,
    previous: Effects,
    /// For the current boolean value, the last one and the one before.
    null_tests: [bool; 3],
    numeric_tests: [bool; 3],
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut search = Search::cleared();
        let mut last_opcode = 0;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let opcode = at.opcode();
            let called = match opcode {
                op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                    Some(class.class.constants.member(at.instruction.index())?)
                }
                _ => None,
            };
            search.distance += 1;
            search.see_boolean_value(opcode, last_opcode, called);
            search.current.note(opcode, called);
            if search.is_operator_used(opcode, &scan.stack) {
                let (kind, priority) = search.pattern();
                let line = method.accumulated_line_at(at.instruction.pc);
                found.add(method.bug(kind, priority), line, bugs);
            }
            last_opcode = opcode;
        }
        found.report(bugs);
    }
    Ok(())
}

impl Effects {
    fn note(&mut self, opcode: u8, called: Option<MemberRef>) {
        let is_length = opcode == op::INVOKEVIRTUAL
            && called.is_some_and(|m| m.class == "java/lang/String" && m.name == "length");
        let calls_method = called.is_some() && !is_length;
        let accesses_array = matches!(opcode, op::IALOAD..=op::SALOAD);
        let divides = matches!(opcode, op::IDIV | op::IREM | op::LDIV | op::LREM);
        self.calls_method |= calls_method;
        self.accesses_array |= accesses_array;
        self.is_dangerous |= calls_method || accesses_array || divides;
    }
}

impl Search {
    fn cleared() -> Self {
        Self { distance: LONG_AGO, ..Self::default() }
    }

    fn clear(&mut self) {
        *self = Self::cleared();
    }

    fn see_boolean_value(&mut self, opcode: u8, last_opcode: u8, called: Option<MemberRef>) {
        match opcode {
            op::IAND | op::IOR => {
                // iload
                if matches!(last_opcode, 0x15 | 0x1A..=0x1D) {
                    self.clear();
                }
            }
            op::ICONST_1 => {
                self.literal_stage = 1;
                self.null_tests[0] |= matches!(last_opcode, op::IFNULL | op::IFNONNULL);
                self.numeric_tests[0] |= matches!(last_opcode, op::IF_ICMPLT..=op::IF_ICMPLE);
            }
            op::GOTO if self.literal_stage == 1 => self.literal_stage = 2,
            op::GOTO => self.clear(),
            _ => {
                let is_literal = opcode == op::ICONST_0 && self.literal_stage == 2;
                if is_literal || called.is_some_and(|m| m.descriptor.ends_with(")Z")) {
                    self.finish_boolean_value();
                }
                self.literal_stage = 0;
            }
        }
    }

    fn finish_boolean_value(&mut self) {
        self.previous = std::mem::take(&mut self.current);
        // The original does not forget a null test.
        self.null_tests = [self.null_tests[0], self.null_tests[0], self.null_tests[1]];
        self.numeric_tests = [false, self.numeric_tests[0], self.numeric_tests[1]];
        self.distance = 0;
    }

    fn is_operator_used(&mut self, opcode: u8, stack: &OpcodeStack) -> bool {
        let operator = self.operator.take();
        match opcode {
            op::IAND | op::IOR => {
                let is_unknown = |offset| stack.item(offset).borrow().constant.is_none();
                let is_found = is_unknown(0) && is_unknown(1) && self.distance < 4;
                self.operator = is_found.then_some(opcode);
                false
            }
            op::IFEQ | op::IFNE => operator.is_some(),
            op::PUTFIELD | op::PUTSTATIC | op::IRETURN => operator == Some(op::IAND),
            _ => false,
        }
    }

    fn pattern(&self) -> (&'static str, i32) {
        const HARMLESS: &str = "NS_NON_SHORT_CIRCUIT";
        let Effects { is_dangerous, accesses_array, calls_method } = self.previous;
        if !is_dangerous {
            (HARMLESS, LOW_PRIORITY)
        } else if self.null_tests[2] {
            (HARMLESS, HIGH_PRIORITY)
        } else if calls_method || self.numeric_tests[2] && accesses_array {
            ("NS_DANGEROUS_NON_SHORT_CIRCUIT", HIGH_PRIORITY)
        } else {
            (HARMLESS, NORMAL_PRIORITY)
        }
    }
}
