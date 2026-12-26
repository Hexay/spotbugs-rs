//! Values of XPath expressions.

use super::tree::NodeRef;
use super::xpath::Result;
use crate::java::compare_strings;

#[derive(Clone)]
pub enum Item {
    Node(NodeRef),
    Text(String),
    Integer(i64),
    /// Also for `xs:decimal`, which only shows in how it is written.
    Double(f64),
    Bool(bool),
}

pub type Sequence = Vec<Item>;

impl Item {
    pub fn to_text(&self) -> String {
        match self {
            Self::Node(node) => node.string_value(),
            Self::Text(text) => text.clone(),
            Self::Integer(value) => value.to_string(),
            Self::Double(value) => number_text(*value),
            Self::Bool(value) => value.to_string(),
        }
    }

    /// `Err.depict`, for attributes.
    pub fn depict(&self) -> String {
        let name = match self {
            Self::Node(node) => node.attribute_name(),
            _ => None,
        };
        name.map_or_else(|| self.to_text(), |name| format!("@{name}=\"{}\"", self.to_text()))
    }

    /// `number()`
    pub fn to_number(&self) -> f64 {
        match self {
            Self::Integer(value) => *value as f64,
            Self::Double(value) => *value,
            Self::Bool(value) => f64::from(u8::from(*value)),
            _ => parse_number(&self.to_text()).unwrap_or(f64::NAN),
        }
    }

    /// For operators: the content of nodes is untyped and becomes a number.
    pub fn as_operand(&self) -> Result<f64> {
        match self {
            Self::Integer(_) | Self::Double(_) => Ok(self.to_number()),
            Self::Node(node) => {
                let text = node.string_value();
                parse_number(&text).ok_or_else(|| {
                    format!("Cannot convert string to double: \"{text}\"")
                })
            }
            _ => Err("Arithmetic operator is not defined for these arguments".to_owned()),
        }
    }

    fn is_number(&self) -> bool {
        matches!(self, Self::Integer(_) | Self::Double(_))
    }
}

/// The effective boolean value.
pub fn is_true(sequence: &[Item]) -> Result<bool> {
    Ok(match sequence {
        [] => false,
        [Item::Node(_), ..] => true,
        [Item::Bool(value)] => *value,
        [Item::Text(text)] => !text.is_empty(),
        [number @ (Item::Integer(_) | Item::Double(_))] => {
            let value = number.to_number();
            value != 0.0 && !value.is_nan()
        }
        _ => return Err("Effective boolean value is not defined for a sequence".to_owned()),
    })
}

/// The text of a sequence of at most one item.
pub fn single_text(sequence: &[Item]) -> Result<String> {
    match sequence {
        [] => Ok(String::new()),
        [item] => Ok(item.to_text()),
        _ => Err("A sequence of more than one item is not allowed".to_owned()),
    }
}

/// As `xsl:value-of` shows a sequence.
pub fn joined_text(sequence: &[Item]) -> String {
    sequence.iter().map(Item::to_text).collect::<Vec<_>>().join(" ")
}

/// A general comparison: whether it holds for any pair of items.
pub fn compare(operator: &str, left: &[Item], right: &[Item]) -> Result<bool> {
    for a in left {
        for b in right {
            let order = if a.is_number() || b.is_number() {
                a.as_operand()?.partial_cmp(&b.as_operand()?)
            } else {
                Some(compare_strings(&a.to_text(), &b.to_text()))
            };
            let holds = match operator {
                "=" => order.is_some_and(|o| o.is_eq()),
                "!=" => !order.is_some_and(|o| o.is_eq()),
                "<" => order.is_some_and(|o| o.is_lt()),
                "<=" => order.is_some_and(|o| o.is_le()),
                ">" => order.is_some_and(|o| o.is_gt()),
                _ => order.is_some_and(|o| o.is_ge()),
            };
            if holds {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn parse_number(text: &str) -> Option<f64> {
    match text.trim_matches([' ', '\t', '\n', '\r']) {
        "INF" => Some(f64::INFINITY),
        "-INF" => Some(f64::NEG_INFINITY),
        "NaN" => Some(f64::NAN),
        // Rust also reads words such as "infinity".
        digits if digits.contains(|c: char| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) => {
            None
        }
        digits => digits.parse().ok(),
    }
}

/// `xs:double` as a string.
fn number_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "INF" } else { "-INF" }.to_owned()
    } else if value == 0.0 || (1e-6..1e6).contains(&value.abs()) {
        value.to_string()
    } else {
        let text = format!("{value:E}");
        if text.contains('.') { text } else { text.replace('E', ".0E") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_as_the_types_demand() {
        let text = |text: &str| vec![Item::Text(text.to_owned())];
        assert!(compare("=", &text("10"), &text("10")).unwrap());
        assert!(compare("<", &text("10"), &text("9")).unwrap());
        assert!(compare(">", &[Item::Integer(10)], &[Item::Double(9.5)]).unwrap());
        assert!(!compare("!=", &[], &text("")).unwrap());
    }

    #[test]
    fn writes_numbers() {
        assert_eq!(number_text(12.0), "12");
        assert_eq!(number_text(0.25), "0.25");
        assert_eq!(number_text(2_000_000.0), "2.0E6");
    }
}
