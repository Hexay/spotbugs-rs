//! Port of the parts of BCEL's `Utility` that write names and signatures.

use super::LocalVariable;
use crate::classfile::reader::{ParseError, Result};
use crate::java::JavaException;

const ACCESS_NAMES: [&str; 16] = [
    "public", "private", "protected", "static", "final", "synchronized", "volatile", "transient",
    "native", "interface", "abstract", "strictfp", "synthetic", "annotation", "enum", "module",
];

const SUPER: usize = 5;
const INTERFACE: usize = 9;

pub fn access(flags: u16, of_class: bool) -> String {
    let set = (0..ACCESS_NAMES.len()).filter(|&bit| {
        flags & 1 << bit != 0 && !(of_class && matches!(bit, SUPER | INTERFACE))
    });
    set.map(|bit| ACCESS_NAMES[bit]).collect::<Vec<_>>().join(" ")
}

/// With a space at the end, unless it is empty.
pub fn access_prefix(flags: u16, of_class: bool) -> String {
    let access = access(flags, of_class);
    if access.is_empty() { access } else { access + " " }
}

/// `compactClassName`
pub fn compact(name: &str, is_short: bool) -> String {
    let name = name.replace('/', ".");
    match name.strip_prefix("java.lang.") {
        Some(simple) if is_short && !simple.contains('.') => simple.to_owned(),
        _ => name,
    }
}

fn invalid(signature: &str) -> ParseError {
    let class = "org.apache.bcel.classfile.ClassFormatException";
    JavaException::new(class, &format!("Invalid signature: {signature}"), &[]).into()
}

/// `signatureToString`, for the type of a field or variable.
pub fn type_name(signature: &str, is_short: bool) -> Result<String> {
    match type_at_start(signature, is_short) {
        Some((name, length)) if length == signature.len() => Ok(name),
        _ => Err(invalid(signature)),
    }
}

/// `typeSignatureToString`: the text, and how many characters belong to the type.
fn type_at_start(signature: &str, is_short: bool) -> Option<(String, usize)> {
    let name = match signature.as_bytes().first()? {
        b'B' => "byte",
        b'C' => "char",
        b'D' => "double",
        b'F' => "float",
        b'I' => "int",
        b'J' => "long",
        b'S' => "short",
        b'V' => "void",
        b'Z' => "boolean",
        b'T' => {
            let end = signature.find(';')?;
            return Some((compact(&signature[1..end], is_short), end + 1));
        }
        b'L' => return class_at_start(signature, is_short),
        b'[' => {
            let element = signature.trim_start_matches('[');
            let dimensions = signature.len() - element.len();
            let (name, length) = type_at_start(element, is_short)?;
            return Some((name + &"[]".repeat(dimensions), dimensions + length));
        }
        _ => return None,
    };
    Some((name.to_owned(), 1))
}

fn class_at_start(signature: &str, is_short: bool) -> Option<(String, usize)> {
    let end = signature.find(';')?;
    let Some(bracket) = signature.find('<').filter(|&bracket| bracket < end) else {
        return Some((compact(&signature[1..end], is_short), end + 1));
    };
    let mut text = compact(&signature[1..bracket], is_short) + "<";
    let mut position = bracket + 1;
    while !signature[position..].starts_with('>') {
        if position > bracket + 1 {
            text += ", ";
        }
        for (sign, bound) in [('+', "? extends "), ('-', "? super ")] {
            if signature[position..].starts_with(sign) {
                text += bound;
                position += 1;
                break;
            }
        }
        if signature[position..].starts_with('*') {
            text += "?";
            position += 1;
        } else {
            let (argument, length) = type_at_start(&signature[position..], is_short)?;
            text += &argument;
            position += length;
        }
    }
    text += ">";
    position += 1;
    match signature.as_bytes().get(position)? {
        b';' => Some((text, position + 1)),
        b'.' => {
            let inner = format!("L{}", &signature[position + 1..]);
            let (inner, length) = type_at_start(&inner, is_short)?;
            Some((format!("{text}.{inner}"), position + length))
        }
        _ => None,
    }
}

/// `methodSignatureToString`
pub fn method(
    signature: &str,
    name: &str,
    access: &str,
    variables: Option<&[LocalVariable]>,
) -> Result<String> {
    let mut register = u16::from(!access.contains("static"));
    let mut rest = signature.split_once('(').ok_or_else(|| invalid(signature))?.1;
    let mut parameters = Vec::new();
    while !rest.starts_with(')') {
        let (mut parameter, length) =
            type_at_start(rest, true).ok_or_else(|| invalid(signature))?;
        rest = &rest[length..];
        let size = if matches!(&*parameter, "double" | "long") { 2 } else { 1 };
        match variables {
            None => parameter += &format!(" arg{register}"),
            Some(variables) => {
                let mut live = variables.iter().filter(|v| v.start == 0 && v.length > 0);
                if let Some(variable) = live.find(|variable| variable.index == register) {
                    parameter += &format!(" {}", variable.name);
                }
            }
        }
        register += size;
        parameters.push(parameter);
    }
    let (result, _) = type_at_start(&rest[1..], true).ok_or_else(|| invalid(signature))?;
    let space = if access.is_empty() { "" } else { " " };
    Ok(format!("{access}{space}{result} {name}({})", parameters.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_generic_types() {
        let name = |signature| type_name(signature, false).unwrap();
        assert_eq!(name("Ljava/util/Map<-TK;+[I>;"), "java.util.Map<? super K, ? extends int[]>");
        assert_eq!(name("La/B<*>.C<TT;>;"), "a.B<?>.C<T>");
        assert!(type_name("II", false).is_err());
    }

    #[test]
    fn writes_methods() {
        let text = method("(J[Ljava/lang/String;)V", "m", "public", None);
        assert_eq!(text.unwrap(), "public void m(long arg1, String[] arg3)");
    }
}
