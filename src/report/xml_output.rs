//! Port of `OutputStreamXMLOutput` and `Strings.escapeXml`.

use std::fmt::Write;

use super::RelativeSources;

pub struct XmlOutput<'a> {
    out: String,
    nesting: usize,
    new_line: bool,
    /// Adds `relSourcepath` to source lines.
    pub relative_sources: Option<&'a RelativeSources<'a>>,
    /// Protects white space in attributes from the normalization of XML parsers.
    pub is_parsed_again: bool,
}

impl XmlOutput<'_> {
    pub fn begin_document() -> Self {
        let out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n".to_owned();
        Self { out, nesting: 0, new_line: true, relative_sources: None, is_parsed_again: false }
    }

    pub fn start_tag(&mut self, name: &str) {
        self.indent();
        self.nesting += 1;
        self.out.push('<');
        self.out.push_str(name);
    }

    pub fn attribute(&mut self, name: &str, value: impl ToString) {
        let mut value = escape(&value.to_string());
        if self.is_parsed_again {
            for (c, reference) in [('\t', "&#9;"), ('\n', "&#10;"), ('\r', "&#13;")] {
                value = value.replace(c, reference);
            }
        }
        let _ = write!(self.out, " {name}=\"{value}\"");
    }

    pub fn stop_tag(&mut self) {
        self.out.push('>');
        self.new_line = false;
    }

    pub fn end_line(&mut self) {
        self.out.push('\n');
        self.new_line = true;
    }

    pub fn stop_empty_tag(&mut self) {
        self.out.push_str("/>\n");
        self.nesting -= 1;
        self.new_line = true;
    }

    pub fn open_tag(&mut self, name: &str) {
        self.start_tag(name);
        self.stop_tag();
    }

    pub fn close_tag(&mut self, name: &str) {
        self.nesting -= 1;
        if self.new_line {
            self.indent();
        }
        let _ = writeln!(self.out, "</{name}>");
        self.new_line = true;
    }

    pub fn text_element(&mut self, name: &str, text: &str) {
        self.open_tag(name);
        self.out.push_str(&escape(text));
        self.close_tag(name);
    }

    /// The text is trusted not to contain `]]>`.
    pub fn cdata_element(&mut self, name: &str, text: &str) {
        self.open_tag(name);
        let _ = write!(self.out, "<![CDATA[{text}]]>");
        self.close_tag(name);
    }

    pub fn finish(self) -> String {
        self.out
    }

    fn indent(&mut self) {
        if !self.new_line {
            self.out.push('\n');
        }
        self.out.extend(std::iter::repeat("  ").take(self.nesting));
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\x1F' | '\u{FFFE}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            '\x7F'..='\u{84}' | '\u{86}'..='\u{9F}' => {
                let _ = write!(out, "&#{};", c as u32);
            }
            '\u{FFFF}' => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes_markup_and_control_characters() {
        assert_eq!(escape("a<b>&\"'\t\x01\x7F"), "a&lt;b&gt;&amp;&quot;&apos;\t\\u0001&#127;");
    }
}
