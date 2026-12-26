//! The XPath functions that the stylesheets of SpotBugs call, and their simplest relatives.

use fancy_regex::Regex;

use super::eval::Context;
use super::format_number::format_number;
use super::value::{is_true, single_text, Item, Sequence};
use super::xpath::{Expr, Result};

pub fn call(context: &Context, name: &str, arguments: &[Expr]) -> Result<Sequence> {
    let values = arguments.iter().map(|a| context.eval(a)).collect::<Result<Vec<_>>>()?;
    // An omitted argument is the context item.
    let first = || values.first().cloned().unwrap_or_else(|| vec![context.item.clone()]);
    let text = |index: usize| match values.get(index) {
        Some(value) => single_text(value),
        None => Err(format!("too few arguments for the XPath function {name}")),
    };
    let text_item = |text: &str| Item::Text(text.to_owned());
    let result = match name {
        "position" => Item::Integer(context.position as i64),
        "last" => Item::Integer(context.size as i64),
        "count" => Item::Integer(first().len() as i64),
        "sum" => {
            let numbers = first().iter().map(Item::as_operand).collect::<Result<Vec<_>>>()?;
            if numbers.is_empty() {
                Item::Integer(0)
            } else {
                Item::Double(numbers.iter().sum())
            }
        }
        "not" => Item::Bool(!is_true(&first())?),
        "boolean" => Item::Bool(is_true(&first())?),
        "true" => Item::Bool(true),
        "false" => Item::Bool(false),
        "number" => Item::Double(first().first().map_or(f64::NAN, Item::to_number)),
        "string" => Item::Text(single_text(&first())?),
        "string-length" => Item::Integer(single_text(&first())?.chars().count() as i64),
        "normalize-space" => {
            let text = single_text(&first())?;
            Item::Text(text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
        }
        "concat" => {
            let parts = (0..values.len()).map(text).collect::<Result<Vec<_>>>()?;
            Item::Text(parts.concat())
        }
        "contains" => Item::Bool(text(0)?.contains(&text(1)?)),
        "starts-with" => Item::Bool(text(0)?.starts_with(&text(1)?)),
        "substring-before" => {
            let (text, separator) = (text(0)?, text(1)?);
            text_item(text.split_once(&separator).map_or("", |(before, _)| before))
        }
        "substring-after" => {
            let (text, separator) = (text(0)?, text(1)?);
            text_item(text.split_once(&separator).map_or("", |(_, after)| after))
        }
        "translate" => Item::Text(translate(&text(0)?, &text(1)?, &text(2)?)),
        "replace" => {
            let pattern = Regex::new(&text(1)?).map_err(|e| e.to_string())?;
            // `$10` means the first group and a zero there, and `$1x` the group `1x` here.
            let replacement = braced_groups(&text(2)?);
            Item::Text(pattern.replace_all(&text(0)?, replacement.as_str()).into_owned())
        }
        "format-number" => {
            let value = values.first().and_then(|value| value.first());
            let value = value.map_or(Ok(f64::NAN), Item::as_operand)?;
            Item::Text(format_number(value, &text(1)?)?)
        }
        "generate-id" => match first().first() {
            Some(Item::Node(node)) => Item::Text(node.generated_id()),
            _ => text_item(""),
        },
        "key" => {
            let key = context.globals.keys.get(&text(0)?);
            let key = key.ok_or_else(|| format!("unknown key {:?}", text(0)))?;
            let nodes = key.get(&text(1)?).into_iter().flatten();
            return Ok(nodes.cloned().map(Item::Node).collect());
        }
        _ => return Err(format!("the XPath function {name} is not ported")),
    };
    Ok(vec![result])
}

fn translate(text: &str, from: &str, to: &str) -> String {
    let replaced = text.chars().filter_map(|c| match from.chars().position(|other| other == c) {
        Some(index) => to.chars().nth(index),
        None => Some(c),
    });
    replaced.collect()
}

fn braced_groups(replacement: &str) -> String {
    let mut result = String::new();
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(digit) if c == '$' && digit.is_ascii_digit() => {
                result.push_str(&format!("${{{digit}}}"));
                chars.next();
            }
            _ => result.push(c),
        }
    }
    result
}
