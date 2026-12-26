//! `java.util.Properties.load`

use std::collections::HashMap;

/// Reads ISO 8859-1 text. A backslash escapes a character or continues the line. The error is the
/// message of the `IllegalArgumentException`.
pub fn read_properties(data: &[u8]) -> Result<HashMap<String, String>, String> {
    let text: String = data.iter().map(|&byte| byte as char).collect();
    let text = text.replace("\r\n", "\n");
    let mut properties = HashMap::new();
    let mut lines = text.split(['\n', '\r']);
    while let Some(line) = lines.next() {
        let mut line = line.trim_start_matches(is_blank).to_owned();
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        while ends_with_escape(&line) {
            line.pop();
            line.push_str(lines.next().unwrap_or_default().trim_start_matches(is_blank));
        }
        let (key, value) = split_entry(&line);
        properties.insert(unescape(key)?, unescape(value)?);
    }
    Ok(properties)
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\x0C')
}

fn ends_with_escape(line: &str) -> bool {
    line.bytes().rev().take_while(|&byte| byte == b'\\').count() % 2 == 1
}

/// The key ends at the first `=`, `:` or blank that is not escaped.
fn split_entry(line: &str) -> (&str, &str) {
    let mut is_escaped = false;
    let end = line.find(|c: char| {
        let is_end = !is_escaped && (is_blank(c) || c == '=' || c == ':');
        is_escaped = c == '\\' && !is_escaped;
        is_end
    });
    let (key, rest) = line.split_at(end.unwrap_or(line.len()));
    let rest = rest.trim_start_matches(is_blank);
    let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
    (key, rest.trim_start_matches(is_blank))
}

fn unescape(text: &str) -> Result<String, String> {
    let mut units: Vec<u16> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c != '\\' {
            units.push(c as u16);
            continue;
        }
        let Some(escaped) = rest.chars().next() else { break };
        rest = &rest[escaped.len_utf8()..];
        units.push(match escaped {
            'u' => {
                let digits = rest.get(..4).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
                let digits = digits.ok_or("Malformed \\uxxxx encoding.")?;
                rest = &rest[4..];
                u16::from_str_radix(digits, 16).map_err(|e| e.to_string())?
            }
            't' => '\t' as u16,
            'r' => '\r' as u16,
            'n' => '\n' as u16,
            'f' => 0x0C,
            other => other as u16,
        });
    }
    Ok(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::read_properties;

    #[test]
    fn reads_like_java() {
        let text = b"# comment\r\n a : b=c\r\nlong=1,\\\r\n   2\\\\\r\n\\ k\\u0041 v\r\nempty";
        let read = read_properties(text).unwrap();
        assert_eq!(read["a"], "b=c");
        assert_eq!(read["long"], "1,2\\");
        assert_eq!(read[" kA"], "v");
        assert_eq!(read["empty"], "");
        assert!(read_properties(b"a=\\u12").is_err());
    }
}
