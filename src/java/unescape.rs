//! Port of `Strings.unescapeXml`.

use std::sync::OnceLock;

use fancy_regex::{Captures, Regex};

/// `isInvalidXMLCharacter`
fn is_invalid(code: u32) -> bool {
    code < 0x20 && !matches!(code, 0x9 | 0xA | 0xD) || code == 0xFFFE
}

/// Comes on top of what the XML parser has done already.
pub fn unescape_xml(text: &str) -> String {
    if !text.contains("\\u") {
        return unescape_entities(text);
    }
    static ESCAPE: OnceLock<Regex> = OnceLock::new();
    let escape = ESCAPE
        .get_or_init(|| Regex::new(r"(\\*)\\u([0-9a-fA-F]{4})").expect("the pattern is valid"));
    let text = escape.replace_all(text, |found: &Captures| {
        let slashes = &found[1];
        let code = u32::from_str_radix(&found[2], 16).unwrap_or_default();
        match char::from_u32(code) {
            Some(c) if slashes.len() % 2 == 0 && is_invalid(code) => format!("{slashes}{c}"),
            _ => found[0].to_owned(),
        }
    });
    unescape_entities(&text)
}

/// `StringEscapeUtils.unescapeXml`
fn unescape_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let (c, length) = entity(rest).or_else(|| numeric(rest)).unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out + rest
}

fn entity(text: &str) -> Option<(char, usize)> {
    const ENTITIES: [(&str, char); 5] =
        [("&quot;", '"'), ("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&apos;", '\'')];
    let found = ENTITIES.iter().find(|(name, _)| text.starts_with(name));
    found.map(|(name, c)| (*c, name.len()))
}

fn numeric(text: &str) -> Option<(char, usize)> {
    let digits = text.strip_prefix("&#")?;
    let (digits, radix) = match digits.strip_prefix(['x', 'X']) {
        Some(digits) => (digits, 16),
        None => (digits, 10),
    };
    let end = digits.find(|c: char| !c.is_ascii_hexdigit())?;
    if !digits[end..].starts_with(';') {
        return None;
    }
    let c = char::from_u32(u32::from_str_radix(&digits[..end], radix).ok()?)?;
    Some((c, text.len() - digits.len() + end + 1))
}

#[cfg(test)]
mod tests {
    use super::unescape_xml;

    #[test]
    fn unescapes_entities_numbers_and_control_characters() {
        assert_eq!(unescape_xml("a&lt;&#65;&#x42;&#67 &x;&"), "a<AB&#67 &x;&");
        assert_eq!(unescape_xml(r"\u0001"), "\u{1}");
        assert_eq!(unescape_xml(r"\\\u0001"), "\\\\\u{1}");
        assert_eq!(unescape_xml(r"\\u0001 \u0041"), r"\\u0001 \u0041");
    }
}
