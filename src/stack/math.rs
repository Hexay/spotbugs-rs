//! Arithmetic of `OpcodeStack`. `lhs` and `rhs` are in source order.

use super::constant::{Constant, WrongConstant};
use super::item::Item;
use super::kind::SpecialKind::*;
use crate::classfile::instructions::op;

type Result<T> = std::result::Result<T, WrongConstant>;

/// `pushByIntMath`
pub fn int_math(opcode: u8, lhs: &Item, rhs: &Item, pc: i32) -> Result<Item> {
    let constants = lhs.constant.as_ref().zip(rhs.constant.as_ref());
    if let (Some((_, divisor)), op::IDIV | op::IREM) = (constants, opcode) {
        if divisor.to_int() == Ok(0) {
            return Ok(Item::new("I"));
        }
    }
    // The original logs a wrong constant here and carries on.
    let mut result = int_result(opcode, lhs, rhs).unwrap_or_else(|_| Item::new("I"));
    let divisor = rhs.constant.as_ref();
    if let (IntegerSum, Some(divisor)) = (lhs.special_kind, divisor) {
        if matches!((opcode, divisor.to_int()?), (op::IDIV, 2) | (op::ISHR, 1)) {
            result.special_kind = AverageComputedUsingDivision;
        }
    }
    let is_unknown = lhs.constant.is_none() && rhs.constant.is_none();
    if opcode == op::IADD && result.special_kind == NotSpecial && is_unknown {
        result.special_kind = IntegerSum;
    }
    if opcode == op::IREM {
        if matches!(lhs.special_kind, HashcodeInt | RandomInt) {
            result.special_kind = lhs.special_kind.of_remainder();
        }
        if let (true, Some(divisor)) = (lhs.may_be_min_value(), divisor) {
            divisor.to_int()?;
        }
    }
    Ok(result.at_pc(pc))
}

fn int_result(opcode: u8, lhs: &Item, rhs: &Item) -> Result<Item> {
    let mut result = Item::new("I");
    match (&lhs.constant, &rhs.constant, opcode) {
        (Some(a), Some(b), _) => return constant_int_math(opcode, a.to_int()?, b.to_int()?),
        (_, Some(distance), op::ISHL | op::ISHR | op::IUSHR) => {
            let distance = distance.to_int()? & 0x1f;
            if distance == 0 {
                return Ok(lhs.clone());
            }
            if opcode == op::ISHL && distance >= 8 {
                result.special_kind = Low8BitsClear;
            }
        }
        (Some(shifted), None, op::ISHL | op::ISHR | op::IUSHR) => {
            if shifted.to_int()? == 0 {
                return Ok(Item::int(0));
            }
        }
        (Some(mask), None, op::IAND) | (None, Some(mask), op::IAND) => match mask.to_int()? {
            0 => return Ok(Item::int(0)),
            mask if mask & 0xff == 0 => result.special_kind = Low8BitsClear,
            0.. => result.special_kind = NonNegative,
            _ => {}
        },
        (_, _, op::IAND | op::IOR) => {
            let kind = if opcode == op::IAND { ZeroMeansNull } else { NonzeroMeansNull };
            if let Some(source) = [lhs, rhs].into_iter().find(|item| item.special_kind == kind) {
                return Ok(result.of_kind(kind).at_pc(source.pc));
            }
        }
        _ => {}
    }
    Ok(result)
}

fn constant_int_math(opcode: u8, a: i32, b: i32) -> Result<Item> {
    let value = match opcode {
        op::IADD => a.wrapping_add(b),
        op::ISUB => a.wrapping_sub(b),
        op::IMUL => a.wrapping_mul(b),
        op::IDIV => a.wrapping_div(b),
        op::IREM => a.wrapping_rem(b),
        op::IAND => a & b,
        op::IOR => a | b,
        op::IXOR => a ^ b,
        op::ISHL => a.wrapping_shl(b as u32),
        op::ISHR => a.wrapping_shr(b as u32),
        _ => (a as u32).wrapping_shr(b as u32) as i32,
    };
    let clears_low_bits = match opcode {
        op::IAND => is_low_byte_clear(a.into()) || is_low_byte_clear(b.into()),
        op::ISHL => b >= 8,
        _ => false,
    };
    let result = Item::int(value);
    Ok(if clears_low_bits { result.of_kind(Low8BitsClear) } else { result })
}

/// `pushByLongMath`
pub fn long_math(opcode: u8, lhs: &Item, rhs: &Item) -> Item {
    // The original logs a wrong constant here and carries on.
    long_result(opcode, lhs, rhs).unwrap_or_else(|_| Item::new("J"))
}

fn long_result(opcode: u8, lhs: &Item, rhs: &Item) -> Result<Item> {
    let mut clears_low_bits = false;
    let mut result = Item::new("J");
    match (&lhs.constant, &rhs.constant, opcode) {
        (Some(a), Some(b), op::LSHL | op::LSHR | op::LUSHR) => {
            let (a, distance) = (a.to_long()?, b.to_int()?);
            result = Item::long(match opcode {
                op::LSHL => a.wrapping_shl(distance as u32),
                op::LSHR => a.wrapping_shr(distance as u32),
                _ => (a as u64).wrapping_shr(distance as u32) as i64,
            });
            clears_low_bits = opcode == op::LSHL && distance >= 8;
        }
        (Some(a), Some(b), _) => {
            let (a, b) = (a.to_long()?, b.to_long()?);
            result = match opcode {
                op::LADD => Item::long(a.wrapping_add(b)),
                op::LSUB => Item::long(a.wrapping_sub(b)),
                op::LMUL => Item::long(a.wrapping_mul(b)),
                op::LAND => Item::long(a & b),
                op::LOR => Item::long(a | b),
                op::LXOR => Item::long(a ^ b),
                op::LDIV if b != 0 => Item::long(a.wrapping_div(b)),
                op::LREM if b != 0 => Item::long(a.wrapping_rem(b)),
                _ => result,
            };
            clears_low_bits =
                opcode == op::LAND && (is_low_byte_clear(a) || is_low_byte_clear(b));
        }
        (None, Some(distance), op::LSHL) => clears_low_bits = distance.to_int()? >= 8,
        (Some(mask), None, op::LAND) | (None, Some(mask), op::LAND) => {
            clears_low_bits = mask.to_long()? & 0xff == 0;
        }
        _ => {}
    }
    Ok(if clears_low_bits { result.of_kind(Low8BitsClear) } else { result })
}

/// `pushByFloatMath`
pub fn float_math(opcode: u8, lhs: &Item, rhs: &Item) -> Item {
    // The original tests for `ddiv` here, so an unknown quotient of floats is not "nasty".
    let result = match (&lhs.constant, &rhs.constant) {
        (Some(Constant::Float(a)), Some(Constant::Float(b))) => Item::float(match opcode {
            op::FADD => a + b,
            op::FSUB => a - b,
            op::FMUL => a * b,
            op::FDIV => a / b,
            _ => a % b,
        }),
        _ => Item::new("F"),
    };
    result.of_kind(FloatMath)
}

/// `pushByDoubleMath`
pub fn double_math(opcode: u8, lhs: &Item, rhs: &Item) -> Item {
    match (&lhs.constant, &rhs.constant) {
        (Some(Constant::Double(a)), Some(Constant::Double(b))) => {
            let value = match opcode {
                op::DADD => a + b,
                op::DSUB => a - b,
                op::DMUL => a * b,
                op::DDIV => a / b,
                _ => a % b,
            };
            Item::double(value).of_kind(FloatMath)
        }
        _ => {
            let kind = if opcode == op::DDIV { NastyFloatMath } else { FloatMath };
            Item::new("D").of_kind(kind)
        }
    }
}

/// What `lcmp`, `fcmpl` and the like push. If a value is NaN the original pushes two items.
pub fn compare(opcode: u8, lhs: &Item, rhs: &Item) -> Result<Vec<Item>> {
    let (Some(a), Some(b)) = (&lhs.constant, &rhs.constant) else {
        return Ok(vec![Item::new("I")]);
    };
    let ordering = match opcode {
        op::LCMP => Some(a.to_long()?.cmp(&b.to_long()?)),
        op::FCMPL | op::FCMPG => a.to_float()?.partial_cmp(&b.to_float()?),
        _ => a.to_double()?.partial_cmp(&b.to_double()?),
    };
    Ok(match ordering {
        Some(ordering) => vec![Item::int(ordering as i32)],
        None => {
            let nan = if matches!(opcode, op::FCMPG | op::DCMPG) { 1 } else { -1 };
            vec![Item::int(nan), Item::int(0)]
        }
    })
}

fn is_low_byte_clear(value: i64) -> bool {
    value != 0 && value & 0xff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_constants_with_overflow() {
        let sum = int_math(op::IADD, &Item::int(i32::MAX), &Item::int(1), 7).unwrap();
        assert_eq!((sum.constant, sum.pc), (Some(Constant::Int(i32::MIN)), 7));
        let shifted = long_math(op::LSHL, &Item::long(1), &Item::int(65));
        assert_eq!(shifted.constant, Some(Constant::Long(2)));
    }

    #[test]
    fn recognises_averages() {
        let unknown = Item::new("I");
        let sum = int_math(op::IADD, &unknown, &unknown, 0).unwrap();
        assert_eq!(sum.special_kind, IntegerSum);
        let average = int_math(op::IDIV, &sum, &Item::int(2), 0).unwrap();
        assert_eq!(average.special_kind, AverageComputedUsingDivision);
    }

    #[test]
    fn division_by_zero_is_unknown() {
        let quotient = int_math(op::IDIV, &Item::int(1), &Item::int(0), 3).unwrap();
        assert_eq!((quotient.constant, quotient.pc), (None, -1));
    }
}
