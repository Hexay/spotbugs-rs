//! Character classes and properties of a pattern.

use std::cell::Cell;
use std::rc::Rc;

use super::names::{is_block, is_script};
use super::nodes::{Case, CharSet};
use super::scanner::{Parsed, Scanner};
use super::sets::{binary, intersection, negated, posix, property, set, union, unless};
use super::UNICODE_CHARACTER_CLASS;
use crate::java::character::{to_lower_case, to_upper_case};

/// `BitClass`: the single characters of a class, which are shared by all sets made of it.
struct Bits(Rc<[Cell<bool>; Bits::SIZE as usize]>);

impl Bits {
    const SIZE: u32 = 256;

    fn new() -> Self {
        Self(Rc::new([const { Cell::new(false) }; Self::SIZE as usize]))
    }

    fn add(&self, ch: u32, case: Case) {
        let others = match case {
            Case::Exact => [ch; 2],
            Case::Ascii if ch >= 128 => [ch; 2],
            Case::Ascii | Case::Unicode => [to_lower_case(ch), to_upper_case(ch)],
        };
        for ch in others.into_iter().chain([ch]) {
            if let Some(bit) = self.0.get(ch as usize) {
                bit.set(true);
            }
        }
    }

    fn set(&self) -> CharSet {
        let bits = self.0.clone();
        set(move |ch| bits.get(ch as usize).is_some_and(Cell::get))
    }
}

/// Characters whose other case is outside of `Bits`.
fn has_distant_case(ch: u32) -> bool {
    matches!(ch, 0xff | 0xb5 | 0x49 | 0x69 | 0x53 | 0x73 | 0x4b | 0x6b | 0xc5 | 0xe5)
}

fn add(members: &mut Option<CharSet>, more: CharSet) {
    *members = Some(match members.take() {
        Some(members) => union(members, more),
        None => more,
    });
}

impl Scanner {
    /// `clazz`
    pub(super) fn class(&mut self, consume: bool) -> Parsed<CharSet> {
        let bits = Bits::new();
        let mut has_bits = false;
        let mut members: Option<CharSet> = None;
        let mut newest: Option<CharSet> = None;
        let mut ch = self.next()?;
        let is_negated = ch == '^' && self.at(self.cursor - 1)? == '[';
        if is_negated {
            ch = self.next()?;
        }
        loop {
            match ch {
                '[' => {
                    let inner = self.class(true)?;
                    newest = Some(inner.clone());
                    add(&mut members, inner);
                    ch = self.peek()?;
                    continue;
                }
                '&' => {
                    if self.next()? == '&' {
                        let right = self.intersected()?;
                        if std::mem::take(&mut has_bits) {
                            if members.is_none() {
                                newest = Some(bits.set());
                            }
                            add(&mut members, bits.set());
                        }
                        let is_missing = right.is_none();
                        newest = right.or(newest);
                        members = Some(match (members.take(), newest.clone()) {
                            (None, _) if is_missing => return self.error("Bad class syntax"),
                            (Some(left), Some(right)) => intersection(left, right),
                            (None, Some(right)) => right,
                            // The original fails when it matches.
                            (left, None) => {
                                self.is_supported = false;
                                left.unwrap_or_else(|| bits.set())
                            }
                        });
                        ch = self.peek()?;
                        continue;
                    }
                    self.unread();
                }
                '\0' if self.cursor >= self.length => {
                    return self.error("Unclosed character class");
                }
                ']' if members.is_some() || has_bits => {
                    if consume {
                        self.next()?;
                    }
                    if has_bits {
                        add(&mut members, bits.set());
                    }
                    return Ok(unless(is_negated, members.unwrap_or_else(|| bits.set())));
                }
                _ => {}
            }
            newest = self.range(&bits)?;
            match newest.clone() {
                Some(range) => add(&mut members, range),
                None => has_bits = true,
            }
            ch = self.peek()?;
        }
    }

    /// The right side of `&&`, if there is one.
    fn intersected(&mut self) -> Parsed<Option<CharSet>> {
        let mut right = None;
        let mut ch = self.next()?;
        while !matches!(ch, ']' | '&') {
            if ch == '[' {
                add(&mut right, self.class(true)?);
            } else {
                self.unread();
                right = Some(self.class(false)?);
            }
            ch = self.peek()?;
        }
        Ok(right)
    }

    /// Nothing if it only added to `bits`.
    fn range(&mut self, bits: &Bits) -> Parsed<Option<CharSet>> {
        let ch = self.peek()?;
        let first = if ch == '\\' {
            if matches!(self.next_escaped()?, 'p' | 'P') {
                return self.property().map(Some);
            }
            let is_range = self.at(self.cursor + 1)? == '-';
            self.unread();
            match self.escape(true, true, is_range)? {
                Some(first) => first,
                None => return Ok(self.escaped_set.take()),
            }
        } else {
            self.next()?;
            ch.into()
        };
        if self.peek()? != '-' || matches!(self.at(self.cursor + 1)?, '[' | ']') {
            return Ok(self.bits_or_single(bits, first));
        }
        self.next()?;
        let ch = self.peek()?;
        let last = if ch == '\\' {
            self.escape(true, false, true)?
        } else {
            self.next()?;
            Some(ch.into())
        };
        match last {
            Some(last) if last >= first => Ok(Some(self.case().range(first, last))),
            _ => self.error("Illegal character range"),
        }
    }

    fn bits_or_single(&self, bits: &Bits, ch: u32) -> Option<CharSet> {
        let case = self.case();
        if ch < Bits::SIZE && !(case == Case::Unicode && has_distant_case(ch)) {
            bits.add(ch, case);
            return None;
        }
        Some(case.single(ch))
    }

    /// What follows the backslash of `\p` or `\P`, where the cursor is.
    pub(super) fn property(&mut self) -> Parsed<CharSet> {
        let is_negated = self.at(self.cursor)? == 'P';
        let is_one_letter = self.next()? != '{';
        if is_one_letter {
            self.unread();
        }
        self.next()?;
        let name = if is_one_letter {
            let name = self.at(self.cursor)?.to_string();
            self.read()?;
            name
        } else {
            self.family_name()?
        };
        self.named_property(&name).map(|named| unless(is_negated, named))
    }

    fn named_property(&mut self, name: &str) -> Parsed<CharSet> {
        if let Some((key, value)) = name.split_once('=') {
            let key = key.to_lowercase();
            let found = match &*key {
                "sc" | "script" => self.without_data(is_script(value)),
                "blk" | "block" => self.without_data(is_block(value)),
                "gc" | "general_category" => property(value),
                _ => None,
            };
            let message = || format!("Unknown Unicode property {{name=<{key}>, value=<{value}>}}");
            return found.map_or_else(|| self.error(message()), Ok);
        }
        let mut rest = name;
        let found = if let Some(block) = name.strip_prefix("In") {
            self.without_data(is_block(block))
        } else if let Some(name) = name.strip_prefix("Is") {
            rest = name;
            let known = binary(name).or_else(|| property(name));
            known.or_else(|| self.without_data(is_script(name)))
        } else {
            let named = posix(name).filter(|_| self.has(UNICODE_CHARACTER_CLASS));
            named.or_else(|| property(name))
        };
        let message = || format!("Unknown character property name {{In/Is{rest}}}");
        found.map_or_else(|| self.error(message()), Ok)
    }

    // TODO: the characters of scripts and blocks.
    fn without_data(&mut self, is_known: bool) -> Option<CharSet> {
        self.is_supported &= !is_known;
        is_known.then(|| negated(set(|_| true)))
    }

    fn family_name(&mut self) -> Parsed<String> {
        let start = self.cursor;
        self.text[self.length] = '}';
        while self.read()? != '}' {}
        self.text[self.length] = '\0';
        let end = self.cursor;
        if end > self.length {
            return self.error("Unclosed character family");
        }
        if start + 1 >= end {
            return self.error("Empty character family");
        }
        Ok(self.text[start..end - 1].iter().collect())
    }
}
