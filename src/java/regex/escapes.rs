//! Escape sequences of a pattern.

use super::nodes::{CharSet, Node, Still};
use super::scanner::{Failure, Parsed, Scanner};
use super::sets::{horizontal_space, predefined, unless, vertical_space};
use super::{UNICODE_CHARACTER_CLASS, UNIX_LINES};

fn is_high_surrogate(ch: u32) -> bool {
    (0xd800..0xdc00).contains(&ch)
}

fn is_low_surrogate(ch: u32) -> bool {
    (0xdc00..0xe000).contains(&ch)
}

impl Scanner {
    /// The character it stands for. Otherwise `escaped` or `escaped_set` is set, if asked to `create`.
    pub(super) fn escape(
        &mut self,
        in_class: bool,
        create: bool,
        is_range: bool,
    ) -> Parsed<Option<u32>> {
        let ch = self.skip()?;
        let node = match ch {
            '0' => return self.octal().map(Some),
            '1'..='9' if !in_class => {
                let group = if create { self.group_number(ch)? } else { 0 };
                Node::BackReference(group, self.case())
            }
            'A' if !in_class => Node::Still(Still::Begin),
            'B' if !in_class => self.word_boundary(false),
            'G' if !in_class => Node::Still(Still::LastMatch),
            'Z' if !in_class => {
                let is_unix = self.has(UNIX_LINES);
                Node::Still(Still::Dollar { is_unix, is_multiline: false })
            }
            'z' if !in_class => Node::Still(Still::End),
            'R' if !in_class => Node::LineEnding,
            'X' if !in_class => Node::Varying,
            'b' if !in_class => {
                let mut node = self.word_boundary(true);
                if create && self.peek()? == '{' {
                    if self.skip()? != 'g' {
                        self.unread();
                        self.unread();
                    } else if self.read()? != '}' {
                        return self.unsupported();
                    } else {
                        node = Node::Still(Still::GraphemeBoundary);
                    }
                }
                node
            }
            'k' if !in_class => {
                if self.read()? != '<' {
                    let message = "\\k is not followed by '<' for named capturing group";
                    return self.error(message);
                }
                let first = self.read()?;
                let name = self.group_name(first)?;
                let Some(group) = self.group_names.get(&name) else {
                    let message = format!("named capturing group <{name}> does not exist");
                    return self.error(message);
                };
                Node::BackReference(*group, self.case())
            }
            'v' if is_range => return Ok(Some(0x0b)),
            'D' | 'H' | 'S' | 'V' | 'W' | 'd' | 'h' | 's' | 'v' | 'w' => {
                if create {
                    self.escaped_set = Some(self.escaped_class(ch));
                }
                return Ok(None);
            }
            'N' => return self.named(),
            'a' => return Ok(Some(0x07)),
            'c' => return self.control().map(Some),
            'e' => return Ok(Some(0x1b)),
            'f' => return Ok(Some(0x0c)),
            'n' => return Ok(Some(0x0a)),
            'r' => return Ok(Some(0x0d)),
            't' => return Ok(Some(0x09)),
            'u' => return self.unicode().map(Some),
            'x' => return self.hexadecimal().map(Some),
            '1'..='9' | 'A'..='Z' | 'a'..='z' => return self.unsupported(),
            _ => return Ok(Some(ch.into())),
        };
        if create {
            self.has_back_reference |= matches!(node, Node::BackReference(..));
            self.is_supported &=
                !matches!(node, Node::Varying | Node::Still(Still::GraphemeBoundary));
            self.escaped = Some(node);
        }
        Ok(None)
    }

    fn word_boundary(&self, is_wanted: bool) -> Node {
        let is_unicode = self.has(UNICODE_CHARACTER_CLASS);
        Node::Still(Still::WordBoundary { is_wanted, is_unicode })
    }

    fn escaped_class(&self, letter: char) -> CharSet {
        let set = match letter.to_ascii_lowercase() {
            'h' => horizontal_space(),
            'v' => vertical_space(),
            letter => predefined(letter, self.has(UNICODE_CHARACTER_CLASS)),
        };
        unless(letter.is_ascii_uppercase(), set)
    }

    fn unsupported<T>(&self) -> Parsed<T> {
        self.error("Illegal/unsupported escape sequence")
    }

    /// `ref`: takes as many digits as there are groups for.
    fn group_number(&mut self, first: char) -> Parsed<usize> {
        let mut number = first as i32 - '0' as i32;
        while let Some(digit) = self.peek()?.to_digit(10) {
            let longer = number.wrapping_mul(10).wrapping_add(digit as i32);
            if self.group_count - 1 < longer {
                break;
            }
            number = longer;
            self.read()?;
        }
        Ok(number as usize)
    }

    fn control(&mut self) -> Parsed<u32> {
        if self.cursor < self.length {
            return Ok(u32::from(self.read()?) ^ 64);
        }
        self.error("Illegal control escape sequence")
    }

    fn octal(&mut self) -> Parsed<u32> {
        let Some(mut number) = self.read()?.to_digit(8) else {
            return self.error("Illegal octal escape sequence");
        };
        let most = if number <= 3 { 2 } else { 1 };
        for _ in 0..most {
            let Some(digit) = self.read()?.to_digit(8) else {
                self.unread();
                break;
            };
            number = number * 8 + digit;
        }
        // The original looks at a third digit even if it is not allowed; comments can be skipped.
        if most == 1 && number >= 0o40 {
            self.read()?;
            self.unread();
        }
        Ok(number)
    }

    fn hexadecimal(&mut self) -> Parsed<u32> {
        let first = self.read()?;
        if let Some(high) = first.to_digit(16) {
            if let Some(low) = self.read()?.to_digit(16) {
                return Ok(high * 16 + low);
            }
        } else if first == '{' && self.peek()?.is_ascii_hexdigit() {
            let mut number = 0;
            let mut ch = self.read()?;
            while let Some(digit) = ch.to_digit(16) {
                number = number * 16 + digit;
                if number > char::MAX as u32 {
                    return self.error("Hexadecimal codepoint is too big");
                }
                ch = self.read()?;
            }
            if ch != '}' {
                return self.error("Unclosed hexadecimal escape sequence");
            }
            return Ok(number);
        }
        self.error("Illegal hexadecimal escape sequence")
    }

    /// `u`: two escaped surrogates are one character.
    fn unicode(&mut self) -> Parsed<u32> {
        let high = self.four_digits()?;
        if is_high_surrogate(high) {
            let cursor = self.cursor;
            if self.read()? == '\\' && self.read()? == 'u' {
                let low = self.four_digits()?;
                if is_low_surrogate(low) {
                    return Ok(0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00));
                }
            }
            self.cursor = cursor;
        }
        Ok(high)
    }

    fn four_digits(&mut self) -> Parsed<u32> {
        let mut number = 0;
        for _ in 0..4 {
            let Some(digit) = self.read()?.to_digit(16) else {
                return self.error("Illegal Unicode escape sequence");
            };
            number = number * 16 + digit;
        }
        Ok(number)
    }

    // TODO: look the name up as `Character.codePointOf` does.
    fn named(&mut self) -> Parsed<Option<u32>> {
        if self.read()? != '{' {
            return self.error("Illegal character name escape sequence");
        }
        while self.read()? != '}' {
            if self.cursor >= self.length {
                return self.error("Unclosed character name escape sequence");
            }
        }
        Err(Failure::Unknown)
    }
}
