//! Parsing generic signatures the way `GenericUtilities` and `GenericSignatureParser` do.

use super::generics::{GenericKind, Wildcard};
use super::Type;

/// The original throws a `RuntimeException` here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureError;

/// The parameter types of a method signature, or the types in a list of type arguments.
pub fn generic_parameters(signature: &str) -> Result<Vec<&str>, SignatureError> {
    let mut rest = signature.split_once('(').map_or(signature, |(_, parameters)| parameters);
    let mut all = Vec::new();
    while !(rest.is_empty() || rest.starts_with([')', '^'])) {
        let (first, tail) = rest.split_at(first_type_length(rest)?);
        all.push(first);
        rest = tail;
    }
    Ok(all)
}

fn first_type_length(signature: &str) -> Result<usize, SignatureError> {
    let bytes = signature.as_bytes();
    let mut at = 0;
    loop {
        match bytes.get(at).ok_or(SignatureError)? {
            b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b'*' => return Ok(at + 1),
            b'[' | b'+' | b'-' => at += 1,
            b'L' | b'T' => break,
            _ => return Err(SignatureError),
        }
    }
    let mut depth = 0;
    for (i, byte) in bytes.iter().enumerate().skip(at + 1) {
        match byte {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b';' if depth == 0 => return Ok(i + 1),
            _ => {}
        }
    }
    Err(SignatureError)
}

impl Type {
    /// `GenericUtilities.getType`, which gives nothing for some malformed signatures.
    pub fn from_generic(signature: &str) -> Result<Option<Self>, SignatureError> {
        let types = generic_parameters(signature)?;
        let [signature] = types[..] else { return Err(SignatureError) };
        match signature.as_bytes()[0] {
            b'L' => parse_class(signature),
            b'T' => {
                let name = &signature[1..signature.len() - 1];
                let variable = || Self::generic(super::OBJECT, GenericKind::Variable(name.into()));
                Ok((!name.contains('<')).then(variable))
            }
            b'[' => {
                let element = signature.trim_start_matches('[');
                let dimensions = signature.len() - element.len();
                Ok(Self::from_generic(element)?.map(|element| Self::array_of(element, dimensions)))
            }
            b'*' => Ok(Some(Self::generic(super::OBJECT, GenericKind::Variable("*".into())))),
            sign @ (b'+' | b'-') => {
                let wildcard = if sign == b'+' { Wildcard::Extends } else { Wildcard::Super };
                let bound = Self::from_generic(&signature[1..])?;
                Ok(bound.map(|bound| {
                    Self::generic(super::OBJECT, GenericKind::Bounded(wildcard, bound))
                }))
            }
            _ => Ok(Some(Self::from_descriptor(signature))),
        }
    }
}

fn parse_class(signature: &str) -> Result<Option<Type>, SignatureError> {
    let Some(open) = last_matched_left_bracket(signature) else {
        return Ok(Some(Type::from_descriptor(&strip_brackets(signature))));
    };
    let close = signature.len() - 2;
    let mut parameters = Vec::new();
    for parameter in generic_parameters(&signature[open + 1..close])? {
        match Type::from_generic(parameter)? {
            Some(parameter) => parameters.push(parameter),
            None => return Ok(None),
        }
    }
    if parameters.is_empty() {
        return Ok(None);
    }
    let base = remove_brackets(&signature[1..open]).replace('.', "$");
    Ok(Some(Type::parameterized(&base, parameters)))
}

/// Where the type arguments start that end the signature, if there are any.
fn last_matched_left_bracket(signature: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, byte) in signature.bytes().enumerate().take(signature.len() - 1).collect::<Vec<_>>().iter().rev() {
        match byte {
            b'<' => {
                depth -= 1;
                if depth == 0 {
                    return Some(*i);
                }
            }
            b'>' => depth += 1,
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn remove_brackets(text: &str) -> String {
    let mut depth = 0;
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ if depth == 0 => result.push(c),
            _ => {}
        }
    }
    result
}

/// Like `remove_brackets`, but names what follows the first bracket as nested classes.
fn strip_brackets(text: &str) -> String {
    match text.find('<') {
        Some(first) => {
            let (head, tail) = text.split_at(first);
            head.to_owned() + &remove_brackets(tail).replace('.', "$")
        }
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(signature: &str) -> String {
        Type::from_generic(signature).unwrap().unwrap().to_string()
    }

    #[test]
    fn parses_generic_types() {
        assert_eq!(show("Ljava/util/Map<TK;+Ljava/lang/Number;>;"), "java.util.Map<K,? extends java.lang.Number>");
        assert_eq!(show("[Ljava/util/List<*>;"), "java.util.List<?>[]");
        assert_eq!(show("La/Outer<TT;>.Inner;"), "a.Outer$Inner");
        assert_eq!(show("La/Outer<TT;>.Inner<[I>;"), "a.Outer$Inner<int[]>");
        assert_eq!(show("I"), "int");
    }

    #[test]
    fn splits_parameters() {
        let signature = "<T:Ljava/lang/Object;>(TT;[JLa/B<La/C;>;)V";
        assert_eq!(generic_parameters(signature).unwrap(), ["TT;", "[J", "La/B<La/C;>;"]);
        assert!(generic_parameters("(Q)V").is_err());
    }
}
