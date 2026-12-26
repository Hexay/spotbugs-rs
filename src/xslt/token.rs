//! Splits XPath expressions into tokens.

use super::xpath::Result;

const SYMBOLS: [&str; 21] = [
    "::", "//", "..", "!=", "<=", ">=", "/", ".", "(", ")", "[", "]", ",", "@", "$", "=", "<", ">",
    "*", "+", "-",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Symbol(&'static str),
    Name(String),
    Text(String),
    Number(String),
}

pub fn tokenize(text: &str) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut rest = text.trim_start();
    while let Some(first) = rest.chars().next() {
        let length;
        if first == '"' || first == '\'' {
            let end = rest[1..].find(first).ok_or_else(|| format!("open string in {text}"))?;
            tokens.push(Token::Text(rest[1..=end].to_owned()));
            length = end + 2;
        } else if first.is_ascii_digit() {
            length = end_of(rest, |c| c.is_ascii_digit() || c == '.');
            tokens.push(Token::Number(rest[..length].to_owned()));
        } else if first.is_alphabetic() || first == '_' {
            length = end_of(rest, |c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
            tokens.push(Token::Name(rest[..length].to_owned()));
        } else {
            let symbol = SYMBOLS.into_iter().find(|symbol| rest.starts_with(symbol));
            let symbol = symbol.ok_or_else(|| format!("unexpected {first} in {text}"))?;
            length = symbol.len();
            tokens.push(Token::Symbol(symbol));
        }
        rest = rest[length..].trim_start();
    }
    Ok(tokens)
}

fn end_of(text: &str, belongs: impl Fn(char) -> bool) -> usize {
    text.find(|c| !belongs(c)).unwrap_or(text.len())
}
