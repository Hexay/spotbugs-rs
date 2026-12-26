//! Parts of a pattern that match nothing, but look at what is around.

use super::matching::{Attempt, Goal, Matched};
use super::nodes::Still;
use super::pattern::{code_point_at, code_point_before};
use super::sets::is_word;
use crate::java::character::{is_letter_or_digit, Types};

const LINE_FEED: u16 = 0x0a;
const CARRIAGE_RETURN: u16 = 0x0d;

fn is_line_end(unit: u16, is_unix: bool) -> bool {
    unit == LINE_FEED || !is_unix && matches!(unit, CARRIAGE_RETURN | 0x85 | 0x2028 | 0x2029)
}

fn is_mark(ch: u32) -> bool {
    Types::named(&["Mn"]).is_some_and(|types| types.contain(ch))
}

impl<'p> Attempt<'p, '_> {
    pub(super) fn holds(&mut self, still: &'p Still, at: usize) -> Matched<bool> {
        let subject = self.subject;
        let text = subject.text;
        let (start, end) = match subject.has_anchoring_bounds {
            true => (subject.from, self.to),
            false => (0, text.len()),
        };
        Ok(match still {
            Still::Begin => at == start,
            Still::End => at == end,
            Still::Caret { is_unix } => {
                let is_split = |before| {
                    !is_unix && before == CARRIAGE_RETURN && text[at] == LINE_FEED
                };
                at != end
                    && (at <= start
                        || is_line_end(text[at - 1], *is_unix) && !is_split(text[at - 1]))
            }
            Still::Dollar { is_unix, is_multiline } => {
                self.is_before_line_end(at, end, *is_unix, *is_multiline)
            }
            Still::LastMatch => at == subject.previous_end,
            Still::WordBoundary { is_wanted, is_unicode } => {
                self.is_word_boundary(at, *is_unicode) == *is_wanted
            }
            Still::GraphemeBoundary => false,
            Still::Ahead { body, is_wanted } => {
                let to = self.to;
                if subject.has_transparent_bounds {
                    self.to = text.len();
                }
                let end = self.run(body, at, Goal::Anywhere);
                self.to = to;
                end?.is_some() == *is_wanted
            }
            Still::Behind { body, longest, is_wanted } => {
                let start = if subject.has_transparent_bounds { 0 } else { subject.from };
                let mut from = at;
                let mut length = 0;
                let is_found = loop {
                    if self.run(body, from, Goal::At(at))?.is_some() {
                        break true;
                    }
                    let before = code_point_before(text, from).filter(|_| from > start);
                    let Some((_, units)) = before.filter(|_| length != *longest) else {
                        break false;
                    };
                    from -= units;
                    length += 1;
                };
                is_found == *is_wanted
            }
        })
    }

    /// `Dollar.match` and `UnixDollar.match`
    fn is_before_line_end(&self, at: usize, end: usize, is_unix: bool, is_multiline: bool) -> bool {
        if at >= end {
            return true;
        }
        let text = self.subject.text;
        let ends_here = is_line_end(text[at], is_unix);
        let is_last = at + 1 == end
            || !is_unix && at + 2 == end && text[at..end] == [CARRIAGE_RETURN, LINE_FEED];
        let is_split =
            !is_unix && text[at] == LINE_FEED && at > 0 && text[at - 1] == CARRIAGE_RETURN;
        ends_here && (is_multiline || is_last) && !is_split
    }

    /// `Bound.check`
    fn is_word_boundary(&self, at: usize, is_unicode: bool) -> bool {
        let subject = self.subject;
        let (start, end) = match subject.has_transparent_bounds {
            true => (0, subject.text.len()),
            false => (subject.from, self.to),
        };
        let is_part = |ch: u32, at: usize| {
            let is_word_character =
                if is_unicode { is_word(ch) } else { ch == '_'.into() || is_letter_or_digit(ch) };
            is_word_character || is_mark(ch) && self.has_base_character(at, start)
        };
        let before = code_point_before(subject.text, at).filter(|_| at > start);
        let after = code_point_at(subject.text, at).filter(|_| at < end);
        let is_left = before.is_some_and(|(ch, _)| is_part(ch, at - 1));
        is_left != after.is_some_and(|(ch, _)| is_part(ch, at))
    }

    /// Whether the marks up to `at` belong to a letter or digit.
    fn has_base_character(&self, at: usize, start: usize) -> bool {
        let characters = (start..=at).rev().filter_map(|at| code_point_at(self.subject.text, at));
        let mut bases = characters.map(|(ch, _)| ch).skip_while(|ch| is_mark(*ch));
        bases.next().is_some_and(is_letter_or_digit)
    }
}
