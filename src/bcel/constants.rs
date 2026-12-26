//! `ConstantPool` and the subclasses of `Constant`.

use std::borrow::Cow;

use super::failure::{class_format, At, Read};
use super::input::{text, Input};
use crate::java::{double_to_string, float_to_string};

const UTF8: u8 = 1;
const LONG: u8 = 5;
const DOUBLE: u8 = 6;
const CLASS: u8 = 7;

/// Its class, the line of its constructor and the line of `readConstant` that calls that.
type Kind = (&'static str, u32, u32);

fn kind(tag: u8) -> Option<Kind> {
    Some(match tag {
        UTF8 => ("ConstantUtf8", 167, 92),
        3 => ("ConstantInteger", 52, 82),
        4 => ("ConstantFloat", 53, 84),
        LONG => ("ConstantLong", 52, 86),
        DOUBLE => ("ConstantDouble", 52, 88),
        CLASS => ("ConstantClass", 52, 72),
        8 => ("ConstantString", 52, 80),
        9 => ("ConstantFieldref", 47, 74),
        10 => ("ConstantMethodref", 47, 76),
        11 => ("ConstantInterfaceMethodref", 47, 78),
        12 => ("ConstantNameAndType", 54, 90),
        15 => ("ConstantMethodHandle", 54, 94),
        16 => ("ConstantMethodType", 53, 96),
        17 => ("ConstantDynamic", 53, 98),
        18 => ("ConstantInvokeDynamic", 52, 100),
        19 => ("ConstantModule", 57, 102),
        20 => ("ConstantPackage", 57, 104),
        _ => return None,
    })
}

struct Constant<'a> {
    tag: u8,
    class: &'static str,
    /// Behind the tag.
    content: &'a [u8],
}

pub struct Constants<'a> {
    /// The first is missing and so are those behind a long or a double.
    items: Vec<Option<Constant<'a>>>,
}

impl<'a> Constants<'a> {
    pub fn read(input: &mut Input<'a>) -> Read<Self> {
        let count = usize::from(input.u16().init("ConstantPool", &[86])?);
        let mut items = Vec::with_capacity(count + 1);
        items.push(None);
        while items.len() < count {
            let constant = Constant::read(input).init("ConstantPool", &[93])?;
            let is_wide = constant.is_wide();
            items.push(Some(constant));
            if is_wide {
                items.push(None);
            }
        }
        items.truncate(count);
        Ok(Self { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `getConstantUtf8(index).getBytes()`
    pub fn utf8(&self, index: u16) -> Read<Cow<'a, str>> {
        let found = self.get(index, None);
        let found = found.at("ConstantPool", "getConstant", 274).at("ConstantPool", "getConstant", 305);
        let constant = found.at("ConstantPool", "getConstantUtf8", 417)?;
        if constant.tag == UTF8 {
            return text(&constant.content[2..]);
        }
        let got = constant.describe();
        class_format(&format!("Expected class 'CONSTANT_Utf8' at index {index} and got {got}"))
            .at("ConstantPool", "getConstant", 307)
            .at("ConstantPool", "getConstantUtf8", 417)
    }

    /// Checks `getConstantString(index, CONSTANT_Class)`.
    pub fn class_name(&self, index: u16) -> Read<()> {
        let class = self.get(index, Some(CLASS)).at("ConstantPool", "getConstantString", 388)?;
        self.utf8(class.u16_at(0)).at("ConstantPool", "getConstantString", 405).map(drop)
    }

    /// `getConstant(int, Class)`
    fn get(&self, index: u16, expected: Option<u8>) -> Read<&Constant<'a>> {
        let (message, line) = match self.look_up(index, expected) {
            Ok(constant) => return Ok(constant),
            Err(found) => found,
        };
        class_format(&message).at("ConstantPool", "getConstant", line)
    }

    fn look_up(&self, index: u16, expected: Option<u8>) -> Result<&Constant<'a>, (String, u32)> {
        let position = usize::from(index);
        let size = self.items.len();
        if position >= size || position < 1 {
            let message = format!(
                "Invalid constant pool reference using index: {index}. Constant pool size is: {size}"
            );
            return Err((message, 325));
        }
        if let Some(constant) = &self.items[position] {
            return match expected.filter(|&tag| tag != constant.tag).and_then(kind) {
                None => Ok(constant),
                Some((expected, ..)) => Err((wrong_class(index, expected, constant.class), 329)),
            };
        }
        let previous = self.items[position - 1].as_ref().map_or("", Constant::name);
        let message = format!(
            "Constant pool at index {index} is invalid. \
             The index is unused due to the preceeding CONSTANT_{previous}."
        );
        Err((message, 335))
    }
}

fn wrong_class(index: u16, expected: &str, found: &str) -> String {
    const PACKAGE: &str = "org.apache.bcel.classfile";
    format!(
        "Invalid constant pool reference at index: {index}. \
         Expected class {PACKAGE}.{expected} but was class {PACKAGE}.{found}"
    )
}

impl<'a> Constant<'a> {
    fn read(input: &mut Input<'a>) -> Read<Self> {
        const READ: (&str, &str) = ("Constant", "readConstant");
        let tag = input.i8().at(READ.0, READ.1, 69)?;
        let Some((class, line, caller_line)) = kind(tag as u8) else {
            let message = format!("Invalid byte tag in constant pool: {tag}");
            return class_format(&message).at(READ.0, READ.1, 106);
        };
        let tag = tag as u8;
        let start = input.rest();
        let content = match tag {
            UTF8 => input.utf().at(class, "getInstance", line),
            _ => read_content(tag, input).init(class, &[line]),
        };
        content.at(READ.0, READ.1, caller_line)?;
        let content = &start[..start.len() - input.rest().len()];
        Ok(Self { tag, class, content })
    }

    fn is_wide(&self) -> bool {
        matches!(self.tag, LONG | DOUBLE)
    }

    fn name(&self) -> &'static str {
        self.class.trim_start_matches("Constant")
    }

    fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut bytes = [0; N];
        bytes.copy_from_slice(&self.content[..N]);
        bytes
    }

    fn u16_at(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.content[at], self.content[at + 1]])
    }

    /// `toString`, for all but texts.
    fn describe(&self) -> String {
        let pair = |first, second| {
            format!("{first} = {}, {second} = {}", self.u16_at(0), self.u16_at(2))
        };
        let details = match self.tag {
            3 => format!("bytes = {}", i32::from_be_bytes(self.bytes())),
            4 => format!("bytes = {}", float_to_string(f32::from_be_bytes(self.bytes()))),
            LONG => format!("bytes = {}", i64::from_be_bytes(self.bytes())),
            DOUBLE => format!("bytes = {}", double_to_string(f64::from_be_bytes(self.bytes()))),
            8 => format!("stringIndex = {}", self.u16_at(0)),
            9..=11 => pair("class_index", "name_and_type_index"),
            12 => pair("nameIndex", "signatureIndex"),
            15 => format!("referenceKind = {}, referenceIndex = {}", self.content[0], self.u16_at(1)),
            16 => format!("descriptorIndex = {}", self.u16_at(0)),
            17 | 18 => pair("bootstrap_method_attr_index", "name_and_type_index"),
            _ => format!("nameIndex = {}", self.u16_at(0)),
        };
        format!("CONSTANT_{}[{}]({details})", self.name(), self.tag)
    }
}

fn read_content(tag: u8, input: &mut Input) -> Read<()> {
    match tag {
        3 => input.i32().map(drop),
        4 => input.f32(),
        LONG => input.i64(),
        DOUBLE => input.f64(),
        9..=11 => input.u16s(2).init("ConstantCP", &[64]),
        12 | 17 | 18 => input.u16s(2),
        15 => input.u8().and_then(|_| input.u16s(1)),
        _ => input.u16s(1),
    }
}
