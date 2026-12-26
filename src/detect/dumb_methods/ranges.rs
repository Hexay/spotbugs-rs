//! `RangeCheckSubDetector`: constant indexes and lengths that are out of range.

use super::comparisons::int_value;
use super::{Found, Spot};
use crate::bugs::{BugAnnotation, IntAnnotation, NORMAL_PRIORITY};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::Constant;

const ARRAY_INDEX: &str = "RANGE_ARRAY_INDEX";
const ARRAY_OFFSET: &str = "RANGE_ARRAY_OFFSET";
const ARRAY_LENGTH: &str = "RANGE_ARRAY_LENGTH";
const STRING_INDEX: &str = "RANGE_STRING_INDEX";

pub fn visit(spot: &Spot, found: &mut Found) -> Result<()> {
    match spot.at.opcode() {
        op::IALOAD..=op::SALOAD => check(spot, 0, (0, last_index(spot, 1)), ARRAY_INDEX, found),
        op::IASTORE..=op::SASTORE => check(spot, 1, (0, last_index(spot, 2)), ARRAY_INDEX, found),
        op::INVOKESTATIC if spot.calls(op::INVOKESTATIC, "java/lang/System", "arraycopy") => {
            check_array_copy(spot, found)
        }
        op::INVOKEVIRTUAL | op::INVOKESPECIAL => {
            let Some(called) = spot.called else { return Ok(()) };
            if called.class == "java/lang/String" {
                check_string_index(spot, called, found)?;
            }
            if takes_array_range(called) {
                check_array_range(spot, found)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// `checkRange`; the limits are inclusive.
fn check(
    spot: &Spot,
    offset: usize,
    (min, max): (i32, i32),
    kind: &str,
    found: &mut Found,
) -> Result<()> {
    let value = spot.constant(offset).and_then(|constant| constant.number_as_int());
    let Some(value) = value.filter(|value| *value < min || *value > max) else { return Ok(()) };
    let mut bug = spot.bug(kind, NORMAL_PRIORITY);
    bug.annotations.extend([spot.line(), int_value(value)]);
    if min <= max {
        let (limit, role) = if value < min {
            (min, IntAnnotation::MIN_VALUE_ROLE)
        } else {
            (max, IntAnnotation::MAX_VALUE_ROLE)
        };
        bug.annotations.push(BugAnnotation::int_with_role(limit, role));
    }
    if spot.called.is_some() {
        bug.annotations.push(spot.called_method()?);
    }
    found.accumulate(spot, bug);
    Ok(())
}

/// The constant value of an array stands for its length.
fn last_index(spot: &Spot, array: usize) -> i32 {
    let is_array = spot.stack.item(array).borrow().signature.starts_with('[');
    int(spot, array).filter(|_| is_array).map_or(i32::MAX, |length| length.wrapping_sub(1))
}

fn int(spot: &Spot, offset: usize) -> Option<i32> {
    match spot.constant(offset) {
        Some(Constant::Int(value)) => Some(value),
        _ => None,
    }
}

fn check_array_copy(spot: &Spot, found: &mut Found) -> Result<()> {
    let [destination_start, destination, source_start, source] = [1, 2, 3, 4];
    check(spot, source_start, (0, last_index(spot, source)), ARRAY_OFFSET, found)?;
    check(spot, destination_start, (0, last_index(spot, destination)), ARRAY_OFFSET, found)?;
    let room = |array, start| {
        int(spot, array).unwrap_or(i32::MAX).wrapping_sub(int(spot, start).unwrap_or(0))
    };
    let max = room(source, source_start).min(room(destination, destination_start));
    check(spot, 0, (0, max), ARRAY_LENGTH, found)
}

fn check_string_index(spot: &Spot, called: MemberRef, found: &mut Found) -> Result<()> {
    let length = |offset| match spot.constant(offset) {
        Some(Constant::String(text)) => Some(text.encode_utf16().count() as i32),
        _ => None,
    };
    match called.name {
        "charAt" | "codePointAt" if called.descriptor.starts_with("(I)") => {
            let max = length(1).map_or(i32::MAX, |length| length - 1);
            check(spot, 0, (0, max), STRING_INDEX, found)
        }
        "substring" | "subSequence" => {
            let count = argument_count(called.descriptor);
            let max = length(count).unwrap_or(i32::MAX);
            check(spot, count - 1, (0, max), STRING_INDEX, found)?;
            if count != 2 {
                return Ok(());
            }
            let start = spot.constant(1);
            let min = start.map_or(0, |start| start.number_as_int().unwrap_or(i32::MIN));
            check(spot, 0, (min, max), STRING_INDEX, found)
        }
        _ => Ok(()),
    }
}

fn takes_array_range(called: MemberRef) -> bool {
    ["([BII)", "([CII)", "([III)"].iter().any(|start| called.descriptor.starts_with(start))
        && match called.name {
            "write" | "read" => called.class.starts_with("java/io/"),
            "<init>" => called.class == "java/lang/String",
            _ => false,
        }
}

fn check_array_range(spot: &Spot, found: &mut Found) -> Result<()> {
    let mut length = int(spot, 2).unwrap_or(i32::MAX);
    if let Some(offset) = int(spot, 1) {
        check(spot, 1, (0, length), ARRAY_OFFSET, found)?;
        length = length.wrapping_sub(offset);
    }
    check(spot, 0, (0, length), ARRAY_LENGTH, found)
}
