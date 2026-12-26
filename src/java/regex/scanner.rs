//! The position of `Pattern` in the text it compiles.

use std::collections::HashMap;

use super::nodes::{Case, CharSet, Node};
use super::{sets, CASE_INSENSITIVE, COMMENTS, UNICODE_CASE, UNIX_LINES};

pub enum Failure {
    Syntax(String),
    /// The original ends with another exception, or the answer needs data that is not ported.
    Unknown,
}

pub type Parsed<T> = Result<T, Failure>;

pub struct Scanner {
    /// Ends with two zeros.
    pub(super) text: Vec<char>,
    pub(super) length: usize,
    pub(super) cursor: usize,
    pub(super) flags: i32,
    pub(super) group_count: i32,
    pub(super) group_names: HashMap<String, usize>,
    /// What the last escape sequence stands for, if not for a character or a set of them.
    pub(super) escaped: Option<Node>,
    pub(super) escaped_set: Option<CharSet>,
    pub(super) has_back_reference: bool,
    pub(super) loop_count: usize,
    /// `topClosureNodes`: loops that need not try again where they failed before.
    pub(super) outer_loops: Vec<usize>,
    /// Whether the nodes can be matched.
    pub(super) is_supported: bool,
}

fn is_space(ch: char) -> bool {
    sets::is_space(ch.into())
}

impl Scanner {
    pub fn new(mut text: Vec<char>, flags: i32) -> Self {
        let length = text.len();
        text.extend(['\0'; 2]);
        Self {
            text,
            length,
            cursor: 0,
            flags,
            group_count: 1,
            group_names: HashMap::new(),
            escaped: None,
            escaped_set: None,
            has_back_reference: false,
            loop_count: 0,
            outer_loops: Vec::new(),
            is_supported: true,
        }
    }

    pub(super) fn case(&self) -> Case {
        match (self.has(CASE_INSENSITIVE), self.has(UNICODE_CASE)) {
            (false, _) => Case::Exact,
            (true, false) => Case::Ascii,
            (true, true) => Case::Unicode,
        }
    }

    pub(super) fn has(&self, flag: i32) -> bool {
        self.flags & flag != 0
    }

    pub(super) fn error<T>(&self, message: impl Into<String>) -> Parsed<T> {
        let mut message = message.into();
        if let Some(index) = self.cursor.checked_sub(1) {
            message += &format!(" near index {index}");
        }
        Err(Failure::Syntax(message))
    }

    pub(super) fn at(&self, index: usize) -> Parsed<char> {
        self.text.get(index).copied().ok_or(Failure::Unknown)
    }

    pub(super) fn accept(&mut self, wanted: char, message: &str) -> Parsed<()> {
        if self.read()? == wanted { Ok(()) } else { self.error(message) }
    }

    pub(super) fn peek(&mut self) -> Parsed<char> {
        let mut ch = self.at(self.cursor)?;
        if !self.has(COMMENTS) {
            return Ok(ch);
        }
        while is_space(ch) || ch == '#' {
            while is_space(ch) {
                ch = self.next_escaped()?;
            }
            if ch == '#' {
                ch = self.next_escaped()?;
                while ch != '\0' && !self.is_line_separator(ch) {
                    ch = self.next_escaped()?;
                }
                if ch == '\0' && self.cursor > self.length {
                    self.cursor = self.length;
                    ch = self.at(self.cursor)?;
                }
            }
        }
        Ok(ch)
    }

    pub(super) fn read(&mut self) -> Parsed<char> {
        let mut ch = self.read_escaped()?;
        if !self.has(COMMENTS) {
            return Ok(ch);
        }
        while is_space(ch) || ch == '#' {
            while is_space(ch) {
                ch = self.read_escaped()?;
            }
            if ch == '#' {
                ch = self.read_escaped()?;
                while ch != '\0' && !self.is_line_separator(ch) {
                    ch = self.read_escaped()?;
                }
                if ch == '\0' && self.cursor > self.length {
                    self.cursor = self.length;
                    ch = self.read_escaped()?;
                }
            }
        }
        Ok(ch)
    }

    fn read_escaped(&mut self) -> Parsed<char> {
        let ch = self.at(self.cursor);
        self.cursor += 1;
        ch
    }

    pub(super) fn next(&mut self) -> Parsed<char> {
        self.cursor += 1;
        self.peek()
    }

    pub(super) fn next_escaped(&mut self) -> Parsed<char> {
        self.cursor += 1;
        self.at(self.cursor)
    }

    pub(super) fn skip(&mut self) -> Parsed<char> {
        self.cursor += 2;
        self.at(self.cursor - 1)
    }

    pub(super) fn unread(&mut self) {
        self.cursor -= 1;
    }

    fn is_line_separator(&self, ch: char) -> bool {
        ch == '\n'
            || !self.has(UNIX_LINES) && matches!(ch, '\r' | '\u{2028}' | '\u{2029}' | '\u{85}')
    }
}
