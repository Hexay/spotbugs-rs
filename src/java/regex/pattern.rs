//! `java.util.regex.Pattern` and the search methods of `Matcher`.

use std::collections::HashMap;

use super::matching::Attempt;
use super::nodes::{Case, Node, Still};
use super::scanner::{Failure, Scanner};
use super::{quoting, ALL_FLAGS, LITERAL, UNICODE_CASE, UNICODE_CHARACTER_CLASS};

/// `Matcher.groups` has room for this many.
const MIN_GROUPS: usize = 10;

pub struct Pattern {
    pub(super) nodes: Vec<Node>,
    /// Counts the whole match too.
    pub group_count: usize,
    pub group_names: HashMap<String, usize>,
    /// With those that the pattern itself sets.
    pub flags: i32,
    /// By loop, whether it need not try again where it failed before.
    pub(super) remembers_failures: Vec<bool>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The first line of the message of the `PatternSyntaxException`.
    Syntax(String),
    Unsupported,
}

/// The matcher gave up, because the pattern takes too long.
#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

/// The text and the settings of a `Matcher`.
pub struct Subject<'t> {
    pub text: &'t [u16],
    pub from: usize,
    pub to: usize,
    pub has_anchoring_bounds: bool,
    pub has_transparent_bounds: bool,
    /// `oldLast`, which `\G` matches.
    pub previous_end: usize,
}

/// `Matcher.groups`: the start and the end of every group, or -1. The first one is the whole match.
pub type Groups = Vec<[i32; 2]>;

impl<'t> Subject<'t> {
    pub fn new(text: &'t [u16]) -> Self {
        Self {
            text,
            from: 0,
            to: text.len(),
            has_anchoring_bounds: true,
            has_transparent_bounds: false,
            previous_end: 0,
        }
    }
}

impl Pattern {
    pub fn compile(pattern: &str, flags: i32) -> Result<Self, CompileError> {
        if flags & !ALL_FLAGS != 0 {
            return Err(CompileError::Syntax(format!("Unknown flag 0x{flags:x}")));
        }
        let implied = if flags & UNICODE_CHARACTER_CLASS != 0 { UNICODE_CASE } else { 0 };
        let flags = flags | implied;
        let is_literal = flags & LITERAL != 0;
        let text = if is_literal { Vec::new() } else { quoting::without_quotes(pattern) };
        let mut scanner = Scanner::new(text, flags);
        let nodes = if is_literal {
            vec![Node::slice(pattern.chars().map(u32::from).collect(), scanner.case())]
        } else {
            scanner.pattern().map_err(|failure| match failure {
                Failure::Syntax(message) => CompileError::Syntax(message),
                Failure::Unknown => CompileError::Unsupported,
            })?
        };
        if !scanner.is_supported {
            return Err(CompileError::Unsupported);
        }
        let mut remembers_failures = vec![false; scanner.loop_count];
        if !scanner.has_back_reference {
            scanner.outer_loops.iter().for_each(|id| remembers_failures[*id] = true);
        }
        Ok(Self {
            nodes,
            group_count: scanner.group_count as usize,
            group_names: scanner.group_names,
            flags: scanner.flags,
            remembers_failures,
        })
    }

    /// `Matcher.match`: from the start of the region on, and to its end if that is asked for.
    pub fn match_at_start(&self, subject: &Subject, to_end: bool) -> Result<Option<Groups>, TooLong> {
        Attempt::new(self, subject).at(subject.from, to_end)
    }

    /// `Matcher.search`: the first match that starts at `start` or later.
    pub fn search(&self, subject: &Subject, start: usize) -> Result<Option<Groups>, TooLong> {
        let mut attempt = Attempt::new(self, subject);
        let is_anchored = matches!(self.nodes.first(), Some(Node::Still(Still::Begin)));
        let mut at = start;
        while at <= subject.to {
            if let Some(groups) = attempt.at(at, false)? {
                return Ok(Some(groups));
            }
            if is_anchored {
                break;
            }
            at += code_point_at(subject.text, at).map_or(1, |(_, length)| length);
        }
        Ok(None)
    }

    pub(super) fn no_groups(&self) -> Groups {
        vec![[-1; 2]; self.group_count.max(MIN_GROUPS)]
    }
}

impl Case {
    /// Whether a character of the text is the same as one of the pattern, which is folded.
    pub(super) fn is_same(self, wanted: u32, ch: u32) -> bool {
        ch == wanted || self.fold(ch) == wanted
    }
}

/// `Character.codePointAt`, with the number of units.
pub(super) fn code_point_at(text: &[u16], at: usize) -> Option<(u32, usize)> {
    let first = u32::from(*text.get(at)?);
    let second = text.get(at + 1).map_or(0, |unit| u32::from(*unit));
    Some(match (first, second) {
        (0xd800..=0xdbff, 0xdc00..=0xdfff) => {
            (0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00), 2)
        }
        _ => (first, 1),
    })
}

/// `Character.codePointBefore`, with the number of units.
pub(super) fn code_point_before(text: &[u16], at: usize) -> Option<(u32, usize)> {
    let pair = at.checked_sub(2).and_then(|start| code_point_at(text, start));
    let single = || Some((u32::from(text[at.checked_sub(1)?]), 1));
    pair.filter(|(_, length)| *length == 2).or_else(single)
}
