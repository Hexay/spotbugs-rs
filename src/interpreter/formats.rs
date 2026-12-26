//! `String.format`, as far as it needs no locale.

use super::boxes::units;
use super::stop::{Run, Stop};
use super::value::Value;
use super::Machine;
use crate::java::LINE_END;

const INTEGERS: [&str; 4] =
    ["java/lang/Integer", "java/lang/Long", "java/lang/Short", "java/lang/Byte"];

/// `args` are the pattern and the array of arguments.
// TODO: widths, precisions, other conversions, and what `Formatter` throws.
pub(super) fn format(machine: &mut Machine, args: &[Value]) -> Run<Option<Value>> {
    let pattern = units(args[0].object()?)?;
    let values = args[1].object()?.elements()?.borrow().clone();
    let mut values = values.into_iter();
    let mut text = Vec::new();
    let mut rest = pattern.into_iter();
    while let Some(unit) = rest.next() {
        if unit != u16::from(b'%') {
            text.push(unit);
            continue;
        }
        let conversion = rest.next().and_then(|unit| char::from_u32(unit.into()));
        match conversion {
            Some('%') => text.push(unit),
            Some('n') => text.extend(LINE_END.encode_utf16()),
            Some(kind @ ('s' | 'd')) => {
                let value = values.next().ok_or_else(unknown)?;
                let object = value.reference()?;
                let is_integer = object.is_none_or(|o| INTEGERS.contains(&o.class.name.as_str()));
                if kind == 'd' && !is_integer {
                    return Err(unknown());
                }
                let described = object.map(|object| machine.text_of(object)).transpose()?;
                text.extend(described.flatten().unwrap_or_else(|| "null".encode_utf16().collect()));
            }
            _ => return Err(unknown()),
        }
    }
    machine.new_string(&text).map(|text| Some(Value::Ref(text)))
}

fn unknown() -> Stop {
    Stop::unsupported("String.format")
}
