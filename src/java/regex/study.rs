//! `Pattern.Node.study`: whether there is a longest match.

use super::nodes::{Node, Repeated};

/// `TreeInfo`
#[derive(Clone, Copy)]
pub struct Shape {
    pub longest: i32,
    pub is_bounded: bool,
    pub is_deterministic: bool,
}

impl Shape {
    const EMPTY: Self = Self { longest: 0, is_bounded: true, is_deterministic: true };

    pub fn of(nodes: &[Node]) -> Self {
        let mut shape = Self::EMPTY;
        shape.study(nodes);
        shape
    }

    fn study(&mut self, nodes: &[Node]) {
        for (index, node) in nodes.iter().enumerate() {
            match node {
                Node::Still(_) | Node::Open(_) | Node::Close(_) => {}
                Node::Character(_) => self.lengthen(1),
                Node::Slice(text, _) => self.lengthen(text.len() as i32),
                Node::LineEnding => self.lengthen(2),
                Node::Varying => self.is_deterministic = false,
                Node::BackReference(..) => self.is_bounded = false,
                Node::Greedy { .. } => {
                    // The original forgets that there is no longest match.
                    if self.is_bounded {
                        self.lengthen(i32::MAX);
                    }
                    self.is_deterministic = false;
                }
                Node::Optional { body, .. } => {
                    self.study(body);
                    self.is_deterministic = false;
                }
                Node::Independent(body) => self.study(body),
                Node::Repeated(Repeated { body, min, max, .. }) => {
                    let before = std::mem::replace(self, Self::of(body));
                    self.is_bounded &= before.is_bounded;
                    if self.is_bounded {
                        self.longest =
                            self.longest.wrapping_mul(*max).wrapping_add(before.longest);
                        self.is_bounded = self.longest >= before.longest;
                    }
                    self.is_deterministic &= min == max && before.is_deterministic;
                }
                Node::Branch(branches) => {
                    let branches: Vec<Self> = branches.iter().map(|b| Self::of(b)).collect();
                    let longest = branches.iter().map(|b| b.longest).max().unwrap_or(-1).max(-1);
                    let rest = Self::of(&nodes[index + 1..]);
                    self.lengthen(longest);
                    self.lengthen(rest.longest);
                    self.is_bounded &= rest.is_bounded && branches.iter().all(|b| b.is_bounded);
                    self.is_deterministic = false;
                    return;
                }
                Node::Loop(_) => {
                    self.is_bounded = false;
                    self.is_deterministic = false;
                    return;
                }
            }
        }
    }

    fn lengthen(&mut self, length: i32) {
        self.longest = self.longest.wrapping_add(length);
    }
}
