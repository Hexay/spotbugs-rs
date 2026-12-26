//! The parts of `java.net.URI` that show in reports.

use std::path::Path;

use super::{absolute_path, string_hash};

/// Legal in a path besides letters, digits and what is not ASCII.
const PATH_PUNCTUATION: &str = "-_.!~*'():@&=+$,;/";

/// `new File(path).toURI()`
pub fn file_uri(path: &str) -> String {
    let absolute = absolute_path(path).unwrap_or_else(|_| path.to_owned());
    let mut path = if cfg!(windows) { absolute.replace('\\', "/") } else { absolute.clone() };
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    if Path::new(&absolute).is_dir() && !path.ends_with('/') {
        path.push('/');
    }
    let prefix = if path.starts_with("//") { "file://" } else { "file:" };
    format!("{prefix}{}", quote(&path))
}

/// `URI.quote` for paths.
pub fn quote(path: &str) -> String {
    let mut out = String::new();
    for c in path.chars() {
        let is_legal = match c {
            c if c.is_ascii() => c.is_ascii_alphanumeric() || PATH_PUNCTUATION.contains(c),
            c => !c.is_control() && !c.is_whitespace(),
        };
        if is_legal {
            out.push(c);
        } else {
            let mut buffer = [0; 4];
            let bytes = c.encode_utf8(&mut buffer).bytes();
            out.extend(bytes.map(|byte| format!("%{byte:02X}")));
        }
    }
    out
}

/// Whether `new URI(path)` accepts a relative path.
pub fn is_relative_uri(path: &str) -> bool {
    quote(path) == path && !path.split('/').next().is_some_and(|start| start.contains(':'))
}

/// `URI.hashCode` of a `file:` URI without a host.
pub fn file_uri_hash(uri: &str) -> i32 {
    let path = uri.strip_prefix("file:").unwrap_or(uri);
    string_hash("file").wrapping_mul(127).wrapping_add(string_hash(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_paths() {
        assert_eq!(quote("/C:/a b/100%/ä$1.java"), "/C:/a%20b/100%25/ä$1.java");
        assert!(is_relative_uri("a/B$C.java") && !is_relative_uri("a/<Unknown>"));
    }
}
