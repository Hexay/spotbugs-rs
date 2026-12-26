//! Strings and boxes, which both sides know.

use std::rc::Rc;

use super::classes::STRING;
use super::stop::{Run, Stop};
use super::value::{Object, Value};
use super::Machine;
use crate::classfile::MemberRef;

const LATIN1: i32 = 0;
const UTF16: i32 = 1;

/// The class of the boxes of a primitive type.
pub(super) fn box_class(descriptor: &str) -> Option<&'static str> {
    Some(match descriptor {
        "Z" => "java/lang/Boolean",
        "B" => "java/lang/Byte",
        "C" => "java/lang/Character",
        "S" => "java/lang/Short",
        "I" => "java/lang/Integer",
        "J" => "java/lang/Long",
        "F" => "java/lang/Float",
        "D" => "java/lang/Double",
        _ => return None,
    })
}

/// The UTF-16 units of a `String`.
pub(super) fn units(object: &Object) -> Run<Vec<u16>> {
    let bytes = object.field(STRING, "value")?;
    let bytes = bytes.object()?.elements()?.borrow();
    let bytes = bytes.iter().map(|byte| Ok(byte.int()? as u8)).collect::<Run<Vec<u8>>>()?;
    if object.field(STRING, "coder")?.int()? == LATIN1 {
        return Ok(bytes.into_iter().map(u16::from).collect());
    }
    Ok(bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect())
}

/// Lone surrogates become question marks.
pub(super) fn string(object: &Object) -> Run<String> {
    let units = units(object)?;
    let chars = char::decode_utf16(units).map(|ch| ch.unwrap_or('?'));
    Ok(chars.collect())
}

impl Machine<'_, '_> {
    pub(super) fn new_string(&mut self, units: &[u16]) -> Run<Rc<Object>> {
        let is_latin1 = units.iter().all(|unit| *unit <= 0xff);
        let byte = |byte: u8| Value::Int((byte as i8).into());
        let bytes = match is_latin1 {
            true => units.iter().map(|unit| byte(*unit as u8)).collect(),
            false => units.iter().flat_map(|unit| unit.to_le_bytes()).map(byte).collect(),
        };
        let class = self.load(STRING)?;
        self.initialize(&class)?;
        let string = self.allocate(&class)?;
        let bytes = self.new_array("[B", bytes)?;
        string.set_field(STRING, "value", bytes)?;
        string.set_field(STRING, "coder", Value::Int(if is_latin1 { LATIN1 } else { UTF16 }))?;
        Ok(string)
    }

    pub(super) fn new_text(&mut self, text: &str) -> Run<Rc<Object>> {
        self.new_string(&text.encode_utf16().collect::<Vec<_>>())
    }

    /// The one `String` with this text that `intern` returns.
    pub(super) fn literal(&mut self, text: &str) -> Run<Value> {
        self.interned(text.encode_utf16().collect())
    }

    pub(super) fn interned(&mut self, units: Vec<u16>) -> Run<Value> {
        if let Some(known) = self.state.literals.get(&units) {
            return Ok(Value::Ref(known.clone()));
        }
        let string = self.new_string(&units)?;
        self.state.literals.insert(units, string.clone());
        Ok(Value::Ref(string))
    }

    /// What `toString` returns.
    pub(super) fn text_of(&mut self, object: &Rc<Object>) -> Run<Option<Vec<u16>>> {
        if object.class.name == STRING {
            return units(object).map(Some);
        }
        let descriptor = "()Ljava/lang/String;";
        let class = super::classes::OBJECT;
        let args = vec![Value::Ref(object.clone())];
        let text = self.call_method(class, "toString", descriptor, args)?;
        text.reference()?.map(|text| units(text)).transpose()
    }

    /// Calls `valueOf` of the box for a primitive value. Others stay as they are.
    pub(super) fn boxed(&mut self, descriptor: &str, value: Value) -> Run<Value> {
        let Some(class) = box_class(descriptor) else { return Ok(value) };
        let descriptor = format!("({descriptor})L{class};");
        let member = MemberRef { class, name: "valueOf", descriptor: &descriptor };
        let boxed = self.call_static(member, vec![value])?;
        boxed.ok_or_else(|| Stop::unsupported("no box"))
    }
}
