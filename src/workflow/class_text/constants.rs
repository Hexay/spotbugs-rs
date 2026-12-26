//! Port of BCEL's `ConstantPool`, as far as it writes constants.

use super::signature::compact;
use crate::classfile::reader::{ParseError, Result};
use crate::classfile::{Constant, ConstantPool};
use crate::java::{double_to_string, float_to_string};

const HANDLE_NAMES: [&str; 10] = [
    "", "getField", "getStatic", "putField", "putStatic", "invokeVirtual", "invokeStatic",
    "invokeSpecial", "newInvokeSpecial", "invokeInterface",
];

/// `constantToString`
pub fn value(pool: &ConstantPool, index: u16) -> Result<String> {
    let member = |class: u16, name_and_type: u16| -> Result<String> {
        Ok(format!("{}.{}", value(pool, class)?, value(pool, name_and_type)?))
    };
    Ok(match pool.get(index)? {
        Constant::Class(name) | Constant::Module(name) | Constant::Package(name) => {
            compact(pool.utf8(*name)?, false)
        }
        Constant::String(text) => format!("\"{}\"", escape(pool.utf8(*text)?)),
        Constant::Utf8(text) => text.clone(),
        Constant::Double(number) => double_to_string(*number),
        Constant::Float(number) => float_to_string(*number),
        Constant::Long(number) => number.to_string(),
        Constant::Integer(number) => number.to_string(),
        Constant::NameAndType { name, descriptor } => {
            format!("{} {}", pool.utf8(*name)?, pool.utf8(*descriptor)?)
        }
        Constant::Fieldref { class, name_and_type }
        | Constant::Methodref { class, name_and_type }
        | Constant::InterfaceMethodref { class, name_and_type } => member(*class, *name_and_type)?,
        Constant::MethodHandle { kind, reference } => {
            pool.member(*reference)?;
            let name = HANDLE_NAMES.get(usize::from(*kind));
            let name = name.ok_or(ParseError::BadConstantIndex(index))?;
            format!("{name} {}", value(pool, *reference)?)
        }
        Constant::MethodType(descriptor) => pool.utf8(*descriptor)?.to_owned(),
        Constant::Dynamic { bootstrap, name_and_type }
        | Constant::InvokeDynamic { bootstrap, name_and_type } => {
            format!("{bootstrap}:{}", value(pool, *name_and_type)?)
        }
        Constant::Unusable => return Err(ParseError::BadConstantIndex(index)),
    })
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// `ConstantPool.toString`
pub fn list(pool: &ConstantPool) -> String {
    let constants = pool.iter().enumerate().skip(1);
    constants.map(|(index, constant)| format!("{index}){}\n", entry(constant))).collect()
}

fn entry(constant: &Constant) -> String {
    let (tag, name, fields) = match constant {
        Constant::Unusable => return "null".to_owned(),
        Constant::Utf8(text) => (1, "Utf8", format!("\"{}\"", text.replace('\n', "\\n"))),
        Constant::Integer(number) => (3, "Integer", format!("bytes = {number}")),
        Constant::Float(number) => (4, "Float", format!("bytes = {}", float_to_string(*number))),
        Constant::Long(number) => (5, "Long", format!("bytes = {number}")),
        Constant::Double(number) => (6, "Double", format!("bytes = {}", double_to_string(*number))),
        Constant::Class(index) => (7, "Class", format!("nameIndex = {index}")),
        Constant::String(index) => (8, "String", format!("stringIndex = {index}")),
        Constant::Fieldref { class, name_and_type } => {
            (9, "Fieldref", reference("class_index", *class, *name_and_type))
        }
        Constant::Methodref { class, name_and_type } => {
            (10, "Methodref", reference("class_index", *class, *name_and_type))
        }
        Constant::InterfaceMethodref { class, name_and_type } => {
            (11, "InterfaceMethodref", reference("class_index", *class, *name_and_type))
        }
        Constant::NameAndType { name, descriptor } => {
            (12, "NameAndType", format!("nameIndex = {name}, signatureIndex = {descriptor}"))
        }
        Constant::MethodHandle { kind, reference } => {
            (15, "MethodHandle", format!("referenceKind = {kind}, referenceIndex = {reference}"))
        }
        Constant::MethodType(index) => (16, "MethodType", format!("descriptorIndex = {index}")),
        Constant::Dynamic { bootstrap, name_and_type } => {
            (17, "Dynamic", reference(BOOTSTRAP, *bootstrap, *name_and_type))
        }
        Constant::InvokeDynamic { bootstrap, name_and_type } => {
            (18, "InvokeDynamic", reference(BOOTSTRAP, *bootstrap, *name_and_type))
        }
        Constant::Module(index) => (19, "Module", format!("nameIndex = {index}")),
        Constant::Package(index) => (20, "Package", format!("nameIndex = {index}")),
    };
    format!("CONSTANT_{name}[{tag}]({fields})")
}

const BOOTSTRAP: &str = "bootstrap_method_attr_index";

fn reference(name: &str, index: u16, name_and_type: u16) -> String {
    format!("{name} = {index}, name_and_type_index = {name_and_type}")
}
