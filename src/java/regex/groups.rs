//! Groups of a pattern, and the flags they can set.

use super::nodes::{Loop, Mode, Node, Repeated, Still};
use super::scanner::{Parsed, Scanner};
use super::sequences::Closure;
use super::study::Shape;
use super::{
    CANON_EQ, CASE_INSENSITIVE, COMMENTS, DOTALL, MULTILINE, UNICODE_CASE,
    UNICODE_CHARACTER_CLASS, UNIX_LINES,
};

fn flag_of(letter: char) -> Option<i32> {
    Some(match letter {
        'i' => CASE_INSENSITIVE,
        'm' => MULTILINE,
        's' => DOTALL,
        'd' => UNIX_LINES,
        'u' => UNICODE_CASE,
        'c' => CANON_EQ,
        'x' => COMMENTS,
        'U' => UNICODE_CHARACTER_CLASS | UNICODE_CASE,
        _ => return None,
    })
}

fn captured(mut body: Vec<Node>, group: Option<usize>) -> Vec<Node> {
    if let Some(group) = group {
        body.insert(0, Node::Open(group));
        body.push(Node::Close(group));
    }
    body
}

impl Scanner {
    /// `group0`
    pub(super) fn group(&mut self) -> Parsed<Vec<Node>> {
        let flags = self.flags;
        let outer_loops = self.outer_loops.len();
        // A single node that is not wrapped in a head and a tail.
        let mut is_single = false;
        let mut group = None;
        let body = if self.next()? == '?' {
            match self.skip()? {
                ':' => self.expr()?,
                ch @ ('=' | '!') => {
                    is_single = true;
                    vec![Node::Still(Still::Ahead { body: self.expr()?, is_wanted: ch == '=' })]
                }
                '>' => {
                    is_single = true;
                    vec![Node::Independent(self.expr()?)]
                }
                '<' => {
                    let ch = self.read()?;
                    if matches!(ch, '=' | '!') {
                        let body = self.expr()?;
                        let Shape { longest, is_bounded, .. } = Shape::of(&body);
                        if !is_bounded {
                            let message =
                                "Look-behind group does not have an obvious maximum length";
                            return self.error(message);
                        }
                        is_single = true;
                        self.outer_loops.truncate(outer_loops);
                        vec![Node::Still(Still::Behind { body, longest, is_wanted: ch == '=' })]
                    } else {
                        let name = self.group_name(ch)?;
                        if self.group_names.contains_key(&name) {
                            let message = format!("Named capturing group <{name}> is already defined");
                            return self.error(message);
                        }
                        let number = self.start_group();
                        self.group_names.insert(name, number);
                        group = Some(number);
                        self.expr()?
                    }
                }
                '$' | '@' => return self.error("Unknown group type"),
                _ => {
                    self.unread();
                    self.change_flags()?;
                    match self.read()? {
                        ')' => return Ok(Vec::new()),
                        ':' => self.expr()?,
                        _ => return self.error("Unknown inline modifier"),
                    }
                }
            }
        } else {
            group = Some(self.start_group());
            self.expr()?
        };
        self.accept(')', "Unclosed group")?;
        self.flags = flags;
        let Some(closure) = self.closure()? else { return Ok(captured(body, group)) };
        if !is_single {
            self.outer_loops.truncate(outer_loops);
        }
        Ok(vec![match closure {
            Closure::Optional { mode } => match mode {
                Mode::Greedy if !is_single => {
                    Node::Branch(vec![captured(body, group), Vec::new()])
                }
                Mode::Lazy if !is_single => Node::Branch(vec![Vec::new(), captured(body, group)]),
                _ => Node::Optional { body: captured(body, group), mode },
            },
            Closure::Repeated { min, max, mode, .. } => {
                if is_single || mode == Mode::Possessive {
                    let body = captured(body, group);
                    Node::Repeated(Repeated { body, min, max, mode, group: None })
                } else if Shape::of(&body).is_deterministic {
                    Node::Repeated(Repeated { body, min, max, mode, group })
                } else {
                    let is_lazy = mode == Mode::Lazy;
                    let id = self.start_loop(!is_lazy && max == i32::MAX);
                    Node::Loop(Loop { body: captured(body, group), min, max, is_lazy, id })
                }
            }
        }])
    }

    fn start_group(&mut self) -> usize {
        self.group_count += 1;
        self.group_count as usize - 1
    }

    fn start_loop(&mut self, is_endless: bool) -> usize {
        let id = self.loop_count;
        self.loop_count += 1;
        if is_endless {
            self.outer_loops.push(id);
        }
        id
    }

    /// `addFlag` and `subFlag`
    fn change_flags(&mut self) -> Parsed<()> {
        let mut ch = self.peek()?;
        while let Some(flag) = flag_of(ch) {
            self.flags |= flag;
            ch = self.next()?;
        }
        if ch == '-' {
            ch = self.next()?;
            while let Some(flag) = flag_of(ch) {
                self.flags &= !flag;
                ch = self.next()?;
            }
        }
        Ok(())
    }

    pub(super) fn group_name(&mut self, mut ch: char) -> Parsed<String> {
        if !ch.is_ascii_alphabetic() {
            return self.error("capturing group name does not start with a Latin letter");
        }
        let mut name = String::new();
        while ch.is_ascii_alphanumeric() {
            name.push(ch);
            ch = self.read()?;
        }
        if ch != '>' {
            return self.error("named capturing group is missing trailing '>'");
        }
        Ok(name)
    }
}
