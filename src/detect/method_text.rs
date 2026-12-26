//! `Method.toString` of BCEL.

use super::context::ACC_STATIC;
use crate::bugs::{parameter_types, return_type, shorten};
use crate::classfile::annotations::{read_annotations, Annotation, ElementValue};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::{Attribute, ClassFile, Constant, Member};
use crate::java::{double_to_string, float_to_string};

const MAX_SHOWN_BYTES: usize = 10;

/// By bit. Some of them mean something else for a method.
const MODIFIERS: [&str; 16] = [
    "public", "private", "protected", "static", "final", "synchronized", "volatile", "transient",
    "native", "interface", "abstract", "strictfp", "synthetic", "annotation", "enum", "module",
];

pub fn describe_method(class: &ClassFile, method: &Member) -> String {
    let modifiers = (0..).zip(MODIFIERS).filter(|(bit, _)| method.access & (1 << bit) != 0);
    let mut text: String = modifiers.map(|(_, name)| format!("{name} ")).collect();
    text += shorten("", &return_type(&method.descriptor));
    text += &format!(" {}({})", method.name, parameters(method));
    for attribute in &method.attributes {
        if !matches!(attribute, Attribute::Code(_) | Attribute::Exceptions(_)) {
            text += &format!(" [{}]", describe_attribute(class, attribute));
        }
    }
    let thrown = method.attributes.iter().find_map(|attribute| match attribute {
        Attribute::Exceptions(classes) => Some(classes),
        _ => None,
    });
    if let Some(thrown) = thrown {
        let names: Vec<String> = thrown.iter().map(|class| class.replace('/', ".")).collect();
        text += &format!("\n\t\tthrows Exceptions: {}", names.join(", "));
    }
    text
}

fn describe_attribute(class: &ClassFile, attribute: &Attribute) -> String {
    match attribute {
        Attribute::Signature(signature) => format!("Signature: {signature}"),
        Attribute::Deprecated => "Deprecated: true".to_owned(),
        Attribute::Synthetic => "Synthetic".to_owned(),
        Attribute::Other { name, data } => {
            let annotations = match name.as_str() {
                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                    read_annotations(data, &class.constants).ok()
                }
                "RuntimeVisibleParameterAnnotations"
                | "RuntimeInvisibleParameterAnnotations"
                | "AnnotationDefault"
                | "MethodParameters" => return name.clone(),
                _ => None,
            };
            let Some(annotations) = annotations else { return describe_unknown(name, data) };
            let lines: Vec<String> =
                annotations.iter().map(|a| format!("  {}", describe_annotation(a))).collect();
            format!("{name}:\n{}", lines.join("\n"))
        }
        _ => String::new(),
    }
}

/// `Unknown.toString`
fn describe_unknown(name: &str, data: &[u8]) -> String {
    let shown = data.iter().take(MAX_SHOWN_BYTES);
    let shown = shown.map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ");
    let rest = if data.len() > MAX_SHOWN_BYTES { "... (truncated)" } else { "" };
    format!("(Unknown attribute {name}: {shown}{rest})")
}

/// `AnnotationEntry.toShortString`
fn describe_annotation(annotation: &Annotation) -> String {
    let elements = annotation.elements.iter();
    let elements: Vec<String> =
        elements.map(|(name, value)| format!("{name}={}", describe_value(value))).collect();
    let elements =
        if elements.is_empty() { String::new() } else { format!("({})", elements.join(", ")) };
    format!("@{}{elements}", annotation.descriptor)
}

/// `ElementValue.toShortString`
fn describe_value(value: &ElementValue) -> String {
    match value {
        ElementValue::Constant { tag, value } => match value {
            Constant::Integer(number) if *tag == b'Z' => (*number != 0).to_string(),
            Constant::Integer(number) if *tag == b'C' => {
                char::from_u32(*number as u32).unwrap_or_default().to_string()
            }
            Constant::Integer(number) => number.to_string(),
            Constant::Long(number) => number.to_string(),
            Constant::Float(number) => float_to_string(*number),
            Constant::Double(number) => double_to_string(*number),
            Constant::Utf8(text) => text.clone(),
            _ => String::new(),
        },
        ElementValue::Enum { name, .. } => name.clone(),
        ElementValue::Class(descriptor) => descriptor.clone(),
        ElementValue::Annotation(annotation) => describe_annotation(annotation),
        ElementValue::Array(values) => {
            let values: Vec<String> = values.iter().map(describe_value).collect();
            format!("[{}]", values.join(","))
        }
    }
}

fn parameters(method: &Member) -> String {
    let variables = method.code().and_then(|code| code.local_variables());
    let mut slot = usize::from(method.access & ACC_STATIC == 0);
    let types = parameter_types(&method.descriptor);
    let pairs = types.iter().zip(argument_types(&method.descriptor));
    let parameters = pairs.map(|(name, descriptor)| {
        let variable = variables.map(|variables| {
            variables.iter().find(|variable| {
                usize::from(variable.index) == slot && variable.start_pc == 0 && variable.length > 0
            })
        });
        let variable = match variable {
            Some(Some(variable)) => format!(" {}", variable.name),
            Some(None) => String::new(),
            None => format!(" arg{slot}"),
        };
        slot += size_of(descriptor);
        shorten("", name).to_owned() + &variable
    });
    parameters.collect::<Vec<_>>().join(", ")
}
