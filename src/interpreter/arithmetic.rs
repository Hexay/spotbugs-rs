//! Instructions that only compute something from numbers on the stack.

use std::cmp::Ordering;

use super::stop::{Run, Stop};
use super::value::Value;
use crate::classfile::op::*;

/// Pops two operands and returns the result.
pub fn binary(opcode: u8, stack: &mut Vec<Value>) -> Run<Value> {
    let second = pop(stack)?;
    let first = pop(stack)?;
    Ok(match (first, second) {
        (Value::Int(a), Value::Int(b)) => Value::Int(on_ints(opcode, a, b)?),
        (Value::Long(a), Value::Int(b)) => Value::Long(match opcode {
            LSHL => a.wrapping_shl(b as u32),
            LSHR => a.wrapping_shr(b as u32),
            LUSHR => (a as u64).wrapping_shr(b as u32) as i64,
            _ => return unknown(opcode),
        }),
        (Value::Long(a), Value::Long(b)) => on_longs(opcode, a, b)?,
        (Value::Float(a), Value::Float(b)) => match opcode {
            FADD => Value::Float(a + b),
            FSUB => Value::Float(a - b),
            FMUL => Value::Float(a * b),
            FDIV => Value::Float(a / b),
            FREM => Value::Float(a % b),
            FCMPL | FCMPG => compare(a.partial_cmp(&b), opcode == FCMPG),
            _ => return unknown(opcode),
        },
        (Value::Double(a), Value::Double(b)) => match opcode {
            DADD => Value::Double(a + b),
            DSUB => Value::Double(a - b),
            DMUL => Value::Double(a * b),
            DDIV => Value::Double(a / b),
            DREM => Value::Double(a % b),
            DCMPL | DCMPG => compare(a.partial_cmp(&b), opcode == DCMPG),
            _ => return unknown(opcode),
        },
        _ => return unknown(opcode),
    })
}

/// Pops an operand and returns the result.
pub fn unary(opcode: u8, stack: &mut Vec<Value>) -> Run<Value> {
    Ok(match (opcode, pop(stack)?) {
        (INEG, Value::Int(value)) => Value::Int(value.wrapping_neg()),
        (LNEG, Value::Long(value)) => Value::Long(value.wrapping_neg()),
        (FNEG, Value::Float(value)) => Value::Float(-value),
        (DNEG, Value::Double(value)) => Value::Double(-value),
        (I2L, Value::Int(value)) => Value::Long(value.into()),
        (I2F, Value::Int(value)) => Value::Float(value as f32),
        (I2D, Value::Int(value)) => Value::Double(value.into()),
        (I2B, Value::Int(value)) => Value::Int((value as i8).into()),
        (I2C, Value::Int(value)) => Value::Int((value as u16).into()),
        (I2S, Value::Int(value)) => Value::Int((value as i16).into()),
        (L2I, Value::Long(value)) => Value::Int(value as i32),
        (L2F, Value::Long(value)) => Value::Float(value as f32),
        (L2D, Value::Long(value)) => Value::Double(value as f64),
        // Conversions to integers saturate in both languages.
        (F2I, Value::Float(value)) => Value::Int(value as i32),
        (F2L, Value::Float(value)) => Value::Long(value as i64),
        (F2D, Value::Float(value)) => Value::Double(value.into()),
        (D2I, Value::Double(value)) => Value::Int(value as i32),
        (D2L, Value::Double(value)) => Value::Long(value as i64),
        (D2F, Value::Double(value)) => Value::Float(value as f32),
        _ => return unknown(opcode),
    })
}

/// Whether a jump that compares numbers is taken. Pops its operands.
pub fn is_taken(opcode: u8, stack: &mut Vec<Value>) -> Run<bool> {
    let (first, second, kind) = if opcode >= IF_ICMPEQ {
        let second = pop(stack)?.int()?;
        (pop(stack)?.int()?, second, opcode - IF_ICMPEQ + IFEQ)
    } else {
        (pop(stack)?.int()?, 0, opcode)
    };
    Ok(match kind {
        IFEQ => first == second,
        IFNE => first != second,
        IFLT => first < second,
        IFGE => first >= second,
        IFGT => first > second,
        IFLE => first <= second,
        _ => return unknown(opcode),
    })
}

pub fn pop(stack: &mut Vec<Value>) -> Run<Value> {
    stack.pop().ok_or_else(|| Stop::unsupported("the stack is empty"))
}

fn unknown<T>(opcode: u8) -> Run<T> {
    Err(Stop::unsupported(format!("{} of unexpected operands", name(opcode))))
}

fn on_ints(opcode: u8, a: i32, b: i32) -> Run<i32> {
    Ok(match opcode {
        IADD => a.wrapping_add(b),
        ISUB => a.wrapping_sub(b),
        IMUL => a.wrapping_mul(b),
        IDIV | IREM if b == 0 => return by_zero(),
        IDIV => a.wrapping_div(b),
        IREM => a.wrapping_rem(b),
        ISHL => a.wrapping_shl(b as u32),
        ISHR => a.wrapping_shr(b as u32),
        IUSHR => (a as u32).wrapping_shr(b as u32) as i32,
        IAND => a & b,
        IOR => a | b,
        IXOR => a ^ b,
        _ => return unknown(opcode),
    })
}

fn on_longs(opcode: u8, a: i64, b: i64) -> Run<Value> {
    Ok(Value::Long(match opcode {
        LADD => a.wrapping_add(b),
        LSUB => a.wrapping_sub(b),
        LMUL => a.wrapping_mul(b),
        LDIV | LREM if b == 0 => return by_zero(),
        LDIV => a.wrapping_div(b),
        LREM => a.wrapping_rem(b),
        LAND => a & b,
        LOR => a | b,
        LXOR => a ^ b,
        LCMP => return Ok(compare(Some(a.cmp(&b)), false)),
        _ => return unknown(opcode),
    }))
}

fn by_zero<T>() -> Run<T> {
    Err(Stop::raised("java/lang/ArithmeticException", "/ by zero"))
}

fn compare(order: Option<Ordering>, is_greater_if_unordered: bool) -> Value {
    let unordered = if is_greater_if_unordered { 1 } else { -1 };
    Value::Int(order.map_or(unordered, |order| order as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(result: Run<Value>) -> Option<i32> {
        result.ok()?.int().ok()
    }

    #[test]
    fn computes_like_the_jvm() {
        let ints = |opcode, a, b| int(binary(opcode, &mut vec![Value::Int(a), Value::Int(b)]));
        assert_eq!(ints(IDIV, i32::MIN, -1), Some(i32::MIN));
        assert_eq!(ints(IREM, -7, 3), Some(-1));
        assert_eq!(ints(ISHL, 1, 33), Some(2));
        assert_eq!(ints(IUSHR, -1, 28), Some(15));
        assert_eq!(ints(IDIV, 1, 0), None);
        let compared = |opcode| {
            int(binary(opcode, &mut vec![Value::Double(f64::NAN), Value::Double(0.0)]))
        };
        assert_eq!((compared(DCMPL), compared(DCMPG)), (Some(-1), Some(1)));
        assert_eq!(int(unary(D2I, &mut vec![Value::Double(1e20)])), Some(i32::MAX));
        assert_eq!(int(unary(F2I, &mut vec![Value::Float(f32::NAN)])), Some(0));
        assert_eq!(int(unary(I2C, &mut vec![Value::Int(-1)])), Some(0xffff));
    }
}
