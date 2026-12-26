//! Ports of Saxon's `XMLIndenter` and `XMLEmitter`, for the output method `xml` in UTF-8.

use std::fmt::Write;

use super::tree::Attributes;

const INDENTATION: usize = 3;
const LINE_LENGTH: usize = 80;

/// Where the result of a template goes.
pub trait Output {
    fn start(&mut self, name: &str, namespace: &str, attributes: &Attributes);
    /// Raw text is written without escaping.
    fn text(&mut self, text: &str, is_raw: bool);
    fn end(&mut self);
}

/// `xsl:output`
#[derive(Default)]
pub struct OutputProperties {
    pub omits_declaration: bool,
    pub indents: bool,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
}

pub struct Serializer {
    pub out: String,
    properties: OutputProperties,
    /// Names and default namespaces of the open elements.
    open: Vec<(String, String)>,
    has_started: bool,
    has_open_tag: bool,
    /// These are the state of the indenter.
    same_line: bool,
    after_start: bool,
    after_end: bool,
    /// White space that is dropped if the indenter puts its own in its place.
    pending: Option<String>,
    line: usize,
    column: usize,
}

impl Serializer {
    pub fn new(properties: OutputProperties) -> Self {
        let after_end = !properties.omits_declaration || properties.system_id.is_some();
        let mut out = String::new();
        if !properties.omits_declaration {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        }
        Self {
            out,
            properties,
            open: Vec::new(),
            has_started: false,
            has_open_tag: false,
            same_line: false,
            after_start: false,
            after_end,
            pending: None,
            line: 0,
            column: 0,
        }
    }

    pub fn finish(mut self) -> String {
        if self.after_end && self.properties.indents {
            self.out.push('\n');
        }
        self.out
    }

    fn indent(&mut self) {
        if !self.properties.indents {
            return self.flush_pending();
        }
        self.pending = None;
        let mut spaces = self.open.len() * INDENTATION;
        if self.line > 0 {
            if spaces <= self.column {
                return;
            }
            spaces -= self.column;
        }
        self.close_start_tag();
        if self.line == 0 {
            self.out.push('\n');
        }
        self.out.extend(std::iter::repeat(' ').take(spaces));
        self.same_line = false;
    }

    fn flush_pending(&mut self) {
        if let Some(text) = self.pending.take() {
            self.close_start_tag();
            self.out.push_str(&text);
        }
    }

    fn close_start_tag(&mut self) {
        if std::mem::take(&mut self.has_open_tag) {
            self.out.push('>');
        }
    }

    fn write_document_type(&mut self, name: &str) {
        let Some(system_id) = &self.properties.system_id else { return };
        let _ = write!(self.out, "<!DOCTYPE {name}\n  ");
        let _ = match &self.properties.public_id {
            Some(public_id) => write!(self.out, "PUBLIC \"{public_id}\" \"{system_id}\""),
            None => write!(self.out, "SYSTEM \"{system_id}\""),
        };
        self.out.push_str(">\n");
    }
}

impl Output for Serializer {
    fn start(&mut self, name: &str, namespace: &str, attributes: &Attributes) {
        if self.after_start || self.after_end {
            self.indent();
        } else {
            self.flush_pending();
        }
        self.same_line = true;
        self.after_start = true;
        self.after_end = false;
        self.line = 0;
        if !std::mem::replace(&mut self.has_started, true) {
            self.write_document_type(name);
        }
        self.close_start_tag();

        let is_new = self.open.last().map_or("", |(_, outer)| outer) != namespace;
        let mut length = if is_new { 9 + utf16_length(namespace) } else { 0 };
        for (name, value) in attributes {
            length += utf16_length(name) + utf16_length(value) + 8;
        }
        let column = self.open.len() * INDENTATION + 2 + utf16_length(name);
        let separator = if length > LINE_LENGTH && self.properties.indents {
            format!("\n{}", " ".repeat(column))
        } else {
            " ".to_owned()
        };
        let _ = write!(self.out, "<{name}");
        let namespace_attribute = is_new.then(|| ("xmlns", namespace));
        let attributes = attributes.iter().map(|(name, value)| (name.as_str(), value.as_str()));
        for (index, (name, value)) in namespace_attribute.into_iter().chain(attributes).enumerate() {
            self.out.push_str(if index == 0 { " " } else { &separator });
            let _ = write!(self.out, "{name}=\"");
            escape(value, true, &mut self.out);
            self.out.push('"');
        }
        self.has_open_tag = true;
        self.open.push((name.to_owned(), namespace.to_owned()));
    }

    fn text(&mut self, text: &str, is_raw: bool) {
        if is_white(text) {
            self.flush_pending();
            self.pending = Some(text.to_owned());
            return;
        }
        self.flush_pending();
        for c in text.chars() {
            if c == '\n' {
                self.same_line = false;
                self.line += 1;
                self.column = 0;
            }
            // The original counts the line end as well.
            self.column += 1;
        }
        self.close_start_tag();
        if is_raw {
            self.out.push_str(text);
        } else {
            escape(text, false, &mut self.out);
        }
        self.after_start = false;
        self.after_end = false;
    }

    fn end(&mut self) {
        let (name, _) = self.open.pop().expect("each end has a start");
        if self.after_end && !self.same_line {
            self.indent();
        } else {
            self.flush_pending();
        }
        if std::mem::take(&mut self.has_open_tag) {
            self.out.push_str("/>");
        } else {
            let _ = write!(self.out, "</{name}>");
        }
        self.same_line = false;
        self.after_end = true;
        self.after_start = false;
        self.line = 0;
    }
}

fn is_white(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
}

fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn escape(text: &str, is_attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' if is_attribute => out.push_str("&#34;"),
            '\t' | '\n' if !is_attribute => out.push(c),
            '\0'..='\x1F' | '\u{80}'..='\u{9F}' | '\u{2028}' => {
                let _ = write!(out, "&#x{:X};", c as u32);
            }
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serialize(write: impl Fn(&mut Serializer)) -> String {
        let properties =
            OutputProperties { omits_declaration: true, indents: true, ..Default::default() };
        let mut serializer = Serializer::new(properties);
        write(&mut serializer);
        serializer.finish()
    }

    #[test]
    fn indents_elements_but_not_mixed_content() {
        let text = serialize(|s| {
            s.start("a", "", &vec![]);
            s.start("b", "", &vec![("x".to_owned(), "<\n".to_owned())]);
            s.end();
            s.text(" \n ", false);
            s.start("c", "", &vec![]);
            s.text("1 > 0", false);
            s.end();
            s.end();
        });
        assert_eq!(text, "<a>\n   <b x=\"&lt;&#xA;\"/>\n   <c>1 &gt; 0</c>\n</a>\n");
    }

    #[test]
    fn wraps_long_start_tags() {
        let long = "y".repeat(80);
        let attributes = vec![("n".to_owned(), "1".to_owned()), ("m".to_owned(), long.clone())];
        let text = serialize(|s| {
            s.start("ab", "", &attributes);
            s.end();
        });
        assert_eq!(text, format!("<ab n=\"1\"\n    m=\"{long}\"/>\n"));
    }
}
