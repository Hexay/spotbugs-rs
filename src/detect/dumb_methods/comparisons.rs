use super::{Found, Spot};
use crate::bugs::{
    short_integer, BugAnnotation, IntAnnotation, StringAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::stack::{Constant, SpecialKind};

const WITH_SIGNED_BYTE: &str = "INT_BAD_COMPARISON_WITH_SIGNED_BYTE";
const WITH_NON_NEGATIVE: &str = "INT_BAD_COMPARISON_WITH_NONNEGATIVE_VALUE";

/// Looks for comparisons whose result is always the same.
#[derive(Default)]
pub struct Comparisons {
    /// Where a signed byte was last compared with 0.
    checked_byte_at: Option<usize>,
}

impl Comparisons {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        match opcode {
            op::LCMP => {
                find_int_out_of_range(spot, [1, 0], found);
                find_int_out_of_range(spot, [0, 1], found);
            }
            op::IF_ICMPEQ..=op::IF_ICMPLE => {
                find_vacuous(spot, found);
                if spot.stack.depth() >= 2 {
                    self.compare(spot, found);
                }
            }
            op::LOOKUPSWITCH | op::TABLESWITCH => switch_on_byte(spot, found),
            op::IFGE | op::IFLT if spot.stack.depth() > 0 => {
                let kind = spot.stack.item(0).borrow().special_kind;
                if opcode == op::IFLT && kind == SpecialKind::SignedByte {
                    self.checked_byte_at = Some(spot.pc());
                }
                if kind == SpecialKind::NonNegative && !starts_range_check(spot) {
                    let mut bug = spot.bug(WITH_NON_NEGATIVE, NORMAL_PRIORITY);
                    bug.annotations.push(int_value(0));
                    bug.annotations.extend(spot.source_of(0));
                    found.accumulate(spot, bug);
                }
            }
            _ => {}
        }
    }

    fn compare(&self, spot: &Spot, found: &mut Found) {
        let is_swapped = spot.constant(0).is_some();
        let (value, constant) = if is_swapped { (1, 0) } else { (0, 1) };
        let opcode = match spot.at.opcode() {
            opcode if !is_swapped => opcode,
            op::IF_ICMPLT => op::IF_ICMPGT,
            op::IF_ICMPGE => op::IF_ICMPLE,
            op::IF_ICMPGT => op::IF_ICMPLT,
            op::IF_ICMPLE => op::IF_ICMPGE,
            opcode => opcode,
        };
        let constant = spot.constant(constant).and_then(|constant| constant.number_as_int());
        let Some(constant) = constant else { return };
        let kind = spot.stack.item(value).borrow().special_kind;
        let (pattern, priority) = match kind {
            SpecialKind::SignedByte => {
                let Some(priority) = priority_for_byte(constant, opcode) else { return };
                let is_checked = self.checked_byte_at.is_some_and(|pc| spot.pc() - pc < 10);
                (WITH_SIGNED_BYTE, priority + i32::from(is_checked))
            }
            SpecialKind::NonNegative if constant < 0 => (WITH_NON_NEGATIVE, HIGH_PRIORITY),
            _ => return,
        };
        let mut bug = spot.bug(pattern, priority);
        bug.annotations.push(int_value(constant));
        bug.annotations.extend(spot.source_of(value));
        found.accumulate(spot, bug);
    }
}

/// For the comparison `constant <opcode> byte`; `None` if it makes sense.
fn priority_for_byte(constant: i32, opcode: u8) -> Option<i32> {
    match constant {
        ..=-129 => Some(NORMAL_PRIORITY),
        127 => matches!(opcode, op::IF_ICMPGE | op::IF_ICMPLT).then_some(NORMAL_PRIORITY),
        128 if matches!(opcode, op::IF_ICMPGT | op::IF_ICMPLE) => Some(NORMAL_PRIORITY),
        128.. => Some(HIGH_PRIORITY),
        _ => None,
    }
}

/// `VacuousComparisonSubDetector`
fn find_vacuous(spot: &Spot, found: &mut Found) {
    let (right, left) = match spot.at.opcode() {
        op::IF_ICMPGT | op::IF_ICMPLE => (i32::MAX, i32::MIN),
        op::IF_ICMPLT | op::IF_ICMPGE => (i32::MIN, i32::MAX),
        _ => return,
    };
    let is_int = |offset, value| spot.constant(offset) == Some(Constant::Int(value));
    if is_int(0, right) || is_int(1, left) {
        let target = spot.at.instruction.branch_target();
        let jumps_back = target.is_some_and(|target| target < spot.pc() as i64);
        let priority = if jumps_back { HIGH_PRIORITY } else { NORMAL_PRIORITY };
        found.accumulate(spot, spot.bug("INT_VACUOUS_COMPARISON", priority));
    }
}

/// `checkForCompatibleLongComparison`
fn find_int_out_of_range(spot: &Spot, [value, constant]: [usize; 2], found: &mut Found) {
    if spot.stack.item(value).borrow().special_kind != SpecialKind::ResultOfI2L {
        return;
    }
    let constant = spot.constant(constant).and_then(|constant| constant.number_as_long());
    let Some(constant) = constant.filter(|constant| i32::try_from(*constant).is_err()) else {
        return;
    };
    let is_off_by_one = constant == (1 << 31) || constant == -(1 << 31) - 1;
    let priority = if is_off_by_one { NORMAL_PRIORITY } else { HIGH_PRIORITY };
    let text = match constant {
        0xffff_ffff => "0xffffffffL".to_owned(),
        0x8000_0000 => "0x80000000L".to_owned(),
        _ => short_integer(constant) + "L",
    };
    let mut bug = spot.bug("INT_BAD_COMPARISON_WITH_INT_VALUE", priority);
    let role = StringAnnotation::NONSTRING_CONSTANT_ROLE;
    bug.annotations.push(BugAnnotation::string_with_role(&text, role));
    bug.annotations.extend(spot.source_of(value));
    found.accumulate(spot, bug);
}

fn switch_on_byte(spot: &Spot, found: &mut Found) {
    if spot.stack.depth() == 0
        || spot.stack.item(0).borrow().special_kind != SpecialKind::SignedByte
    {
        return;
    }
    let Some((_, cases)) = spot.at.instruction.switch_table() else { return };
    for (key, offset) in cases.into_iter().filter(|(key, _)| i8::try_from(*key).is_err()) {
        let mut bug = spot.bug(WITH_SIGNED_BYTE, HIGH_PRIORITY);
        bug.annotations.push(int_value(key));
        let line = spot.method.source_line_at((spot.at.pc() + offset) as usize);
        found.accumulated.add(bug, line, found.bugs);
    }
}

/// Whether a comparison of the same variable with a larger constant follows, as in `0 <= x && x < 9`.
fn starts_range_check(spot: &Spot) -> bool {
    let code = &spot.method.code.bytecode;
    let next = spot.at.instruction.next_pc();
    if spot.stack.item(0).borrow().register == -1 || code.len() <= next + 7 {
        return false;
    }
    let load_length = if code[next] == op::ILOAD { 2 } else { 1 };
    let push = code[next + load_length];
    let jump = next + load_length + if push == op::SIPUSH { 3 } else { 2 };
    code[next] == spot.at.previous[0]
        && matches!(push, op::BIPUSH | op::SIPUSH)
        && matches!(code[jump], op::IF_ICMPLT..=op::IF_ICMPLE)
}

pub fn int_value(value: i32) -> BugAnnotation {
    BugAnnotation::int_with_role(value, IntAnnotation::VALUE_ROLE)
}
