//! JSON as `new Gson()` writes it: without spaces, and safe to embed in HTML.

use std::fmt::Write;

pub enum Json {
    Text(String),
    Number(i64),
    Bool(bool),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn object<const N: usize>(members: [(&str, Json); N]) -> Self {
        Self::Object(members.into_iter().map(|(name, value)| (name.to_owned(), value)).collect())
    }

    /// The member of an object, unless there is no value.
    pub fn with(mut self, name: &str, value: Option<Json>) -> Self {
        if let (Self::Object(members), Some(value)) = (&mut self, value) {
            members.push((name.to_owned(), value));
        }
        self
    }

    /// As `with`, for arrays that are left out when they are empty.
    pub fn with_items(self, name: &str, items: Vec<Json>) -> Self {
        let items = (!items.is_empty()).then_some(Self::Array(items));
        self.with(name, items)
    }

    /// `{"text": …}`
    pub fn message(text: &str) -> Self {
        Self::object([("text", text.into())])
    }

    pub fn write(&self, out: &mut String) {
        match self {
            Self::Text(text) => write_string(text, out),
            Self::Number(value) => out.push_str(&value.to_string()),
            Self::Bool(value) => out.push_str(&value.to_string()),
            Self::Array(items) => {
                write_list(('[', ']'), items, out, |item, out| item.write(out));
            }
            Self::Object(members) => {
                write_list(('{', '}'), members, out, |(name, value), out| {
                    write_string(name, out);
                    out.push(':');
                    value.write(out);
                });
            }
        }
    }
}

impl From<&str> for Json {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Json {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

fn write_list<T>(
    (open, close): (char, char),
    items: &[T],
    out: &mut String,
    write_item: impl Fn(&T, &mut String),
) {
    out.push(open);
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_item(item, out);
    }
    out.push(close);
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{C}' => out.push_str("\\f"),
            '\0'..='\x1F' | '<' | '>' | '&' | '=' | '\'' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::Json;

    #[test]
    fn writes_like_gson() {
        let value = Json::object([("a", "<'\"\n".into()), ("b", Json::Array(vec![]))])
            .with("c", None)
            .with_items("d", vec![Json::Number(-1), Json::Bool(true)]);
        let mut out = String::new();
        value.write(&mut out);
        assert_eq!(out, r#"{"a":"\u003c\u0027\"\n","b":[],"d":[-1,true]}"#);
    }
}
