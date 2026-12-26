//! Alternatives, sequences and repetitions of a pattern.

use super::nodes::{CharSet, Mode, Node, Repeated, Still};
use super::scanner::{Parsed, Scanner};
use super::sets::set;
use super::{CANON_EQ, DOTALL, MULTILINE, UNIX_LINES};

pub enum Closure {
    Optional { mode: Mode },
    /// `is_star`: greedy and written as `*` or `+`.
    Repeated { min: i32, max: i32, mode: Mode, is_star: bool },
}

/// `ALL`, `DOT` and `UNIXDOT`
fn dot(is_all: bool, is_unix: bool) -> CharSet {
    match (is_all, is_unix) {
        (true, _) => set(|_| true),
        (_, true) => set(|ch| ch != 0x0a),
        _ => set(|ch| !matches!(ch, 0x0a | 0x0d | 0x85 | 0x2028 | 0x2029)),
    }
}

impl Scanner {
    pub fn pattern(&mut self) -> Parsed<Vec<Node>> {
        let nodes = self.expr()?;
        if self.length == self.cursor {
            return Ok(nodes);
        }
        let is_closing = self.peek()? == ')';
        self.error(if is_closing { "Unmatched closing ')'" } else { "Unexpected internal error" })
    }

    pub(super) fn expr(&mut self) -> Parsed<Vec<Node>> {
        let mut branches = vec![self.sequence()?];
        while self.peek()? == '|' {
            self.next()?;
            branches.push(self.sequence()?);
        }
        Ok(if branches.len() == 1 { branches.remove(0) } else { vec![Node::Branch(branches)] })
    }

    fn sequence(&mut self) -> Parsed<Vec<Node>> {
        let mut nodes = Vec::new();
        loop {
            let is_unix = self.has(UNIX_LINES);
            let is_multiline = self.has(MULTILINE);
            let node = match self.peek()? {
                '(' => {
                    nodes.extend(self.group()?);
                    continue;
                }
                '[' => {
                    let members = self.class(true)?;
                    self.character(members)
                }
                '\\' => {
                    if matches!(self.next_escaped()?, 'p' | 'P') {
                        let members = self.property()?;
                        self.character(members)
                    } else {
                        self.unread();
                        self.atom()?
                    }
                }
                '^' => {
                    self.next()?;
                    Node::Still(if is_multiline { Still::Caret { is_unix } } else { Still::Begin })
                }
                '$' => {
                    self.next()?;
                    Node::Still(Still::Dollar { is_unix, is_multiline })
                }
                '.' => {
                    self.next()?;
                    Node::Character(dot(self.has(DOTALL), is_unix))
                }
                '|' | ')' => return Ok(nodes),
                ch @ ('?' | '*' | '+') => {
                    self.next()?;
                    return self.error(format!("Dangling meta character '{ch}'"));
                }
                '\0' if self.cursor >= self.length => return Ok(nodes),
                _ => self.atom()?,
            };
            nodes.push(match (self.closure()?, node) {
                (None, node) => node,
                (Some(Closure::Optional { mode }), node) => {
                    Node::Optional { body: vec![node], mode }
                }
                (Some(Closure::Repeated { min, is_star: true, .. }), Node::Character(set)) => {
                    Node::Greedy { set, min }
                }
                (Some(Closure::Repeated { min, max, mode, .. }), node) => {
                    let body = vec![node];
                    Node::Repeated(Repeated { body, min, max, mode, group: None })
                }
            });
        }
    }

    fn character(&mut self, members: CharSet) -> Node {
        if self.has(CANON_EQ) {
            self.is_supported = false;
            return Node::Varying;
        }
        Node::Character(members)
    }

    fn atom(&mut self) -> Parsed<Node> {
        let (mut text, mut last) = (Vec::new(), self.cursor);
        let mut ch = self.peek()?;
        loop {
            match ch {
                '*' | '+' | '?' | '{' => {
                    if text.len() > 1 {
                        self.cursor = last;
                        text.pop();
                    }
                    break;
                }
                '$' | '.' | '^' | '(' | '[' | '|' | ')' => break,
                '\\' => {
                    if matches!(self.next_escaped()?, 'p' | 'P') {
                        if !text.is_empty() {
                            self.unread();
                            break;
                        }
                        let members = self.property()?;
                        return Ok(self.character(members));
                    }
                    self.unread();
                    last = self.cursor;
                    if let Some(escaped) = self.escape(false, text.is_empty(), false)? {
                        text.push(escaped);
                        ch = self.peek()?;
                    } else if !text.is_empty() {
                        self.cursor = last;
                        break;
                    } else if let Some(members) = self.escaped_set.take() {
                        return Ok(Node::Character(members));
                    } else if let Some(node) = self.escaped.take() {
                        return Ok(node);
                    }
                }
                '\0' if self.cursor >= self.length => break,
                _ => {
                    last = self.cursor;
                    text.push(ch.into());
                    ch = self.next()?;
                }
            }
        }
        let case = self.case();
        Ok(match text[..] {
            [single] => Node::Character(case.single(single)),
            _ => Node::slice(text, case),
        })
    }

    pub(super) fn closure(&mut self) -> Parsed<Option<Closure>> {
        let ch = self.peek()?;
        let (min, max) = match ch {
            '?' | '*' => (0, i32::MAX),
            '+' => (1, i32::MAX),
            '{' => self.counts()?,
            _ => return Ok(None),
        };
        let mode = match if ch == '{' { self.peek()? } else { self.next()? } {
            '+' => Mode::Possessive,
            '?' => Mode::Lazy,
            _ => Mode::Greedy,
        };
        if mode != Mode::Greedy {
            self.next()?;
        }
        let is_star = mode == Mode::Greedy && ch != '{';
        Ok(Some(match ch {
            '?' => Closure::Optional { mode },
            _ => Closure::Repeated { min, max, mode, is_star },
        }))
    }

    fn counts(&mut self) -> Parsed<(i32, i32)> {
        let mut ch = self.at(self.cursor + 1)?;
        if !ch.is_ascii_digit() {
            return self.error("Illegal repetition");
        }
        self.skip()?;
        let min = self.count(&mut ch)?;
        let mut max = min;
        if ch == ',' {
            ch = self.read()?;
            max = if ch == '}' { i32::MAX } else { self.count(&mut ch)? };
        }
        if ch != '}' {
            return self.error("Unclosed counted closure");
        }
        if min | max | max.wrapping_sub(min) < 0 {
            return self.error("Illegal repetition range");
        }
        Ok((min, max))
    }

    fn count(&mut self, ch: &mut char) -> Parsed<i32> {
        let mut count = 0i32;
        while let Some(digit) = ch.to_digit(10) {
            count = count.wrapping_mul(10).wrapping_add(digit as i32);
            *ch = self.read()?;
        }
        Ok(count)
    }
}
