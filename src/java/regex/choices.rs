//! What the matcher does when the way that it took fails.

use super::matching::{Attempt, Goal, Matched, Path};
use super::nodes::{Loop, Node, Repeated};
use super::pattern::code_point_before;

/// What to do if the current path fails. Entries that only undo something let the failure go on.
pub(super) enum Choice<'p> {
    Try(Path<'p>),
    Branch { branches: &'p [Vec<Node>], path: Path<'p> },
    /// Of a greedy character set: how many characters can still be given back.
    Shorter { path: Path<'p>, spare: usize },
    LazyOptional { body: &'p [Node], path: Path<'p> },
    /// Of a greedy repetition: the rounds that can still be given back, and the group before them.
    Fewer { path: Path<'p>, rounds: Vec<[i32; 2]>, group: Option<usize>, before: [i32; 2] },
    /// Of a lazy repetition.
    More { repeated: &'p Repeated, path: Path<'p>, count: i32 },
    /// Of a greedy loop, whose body fails here.
    LeaveLoop { body: &'p Loop, path: Path<'p> },
    /// Of a lazy loop.
    EnterLoop { body: &'p Loop, path: Path<'p>, count: i32 },
    RestoreGroup(usize, [i32; 2]),
    RestoreStart(usize, i32),
}

impl<'p> Attempt<'p, '_> {
    /// Takes the newest choice after the first `base` ones.
    pub(super) fn go_back(&mut self, base: usize) -> Matched<Option<Path<'p>>> {
        while self.choices.len() > base {
            let Some(choice) = self.choices.pop() else { break };
            let next = match choice {
                Choice::Try(path) => Some(path),
                Choice::Branch { branches, path } => self.branch(branches, path),
                Choice::Shorter { spare: 0, .. } => None,
                Choice::Shorter { mut path, spare } => {
                    let before = code_point_before(self.subject.text, path.at);
                    path.at -= before.map_or(0, |(_, length)| length);
                    self.choices.push(Choice::Shorter { path: path.clone(), spare: spare - 1 });
                    Some(path)
                }
                Choice::LazyOptional { body, path } => {
                    let end = self.run(body, path.at, Goal::Anywhere)?;
                    end.map(|at| Path { at, ..path })
                }
                Choice::Fewer { path, rounds, group, before } => {
                    Some(self.give_back(path, rounds, group, before))
                }
                Choice::More { repeated, path, count } => self.one_more(repeated, path, count)?,
                Choice::LeaveLoop { body, path } => {
                    if self.pattern.remembers_failures[body.id] {
                        self.failed.insert((body.id, path.at));
                    }
                    Some(path)
                }
                Choice::EnterLoop { body, path, count } => Some(path.round(body, count)),
                Choice::RestoreGroup(group, before) => {
                    self.groups[group] = before;
                    None
                }
                Choice::RestoreStart(group, before) => {
                    self.starts[group] = before;
                    None
                }
            };
            if next.is_some() {
                return Ok(next);
            }
        }
        Ok(None)
    }

    /// What the original does while it returns from the nodes that matched. A repetition sets its
    /// group again, although a later round of a loop around it may have changed that.
    pub(super) fn succeed(&mut self, base: usize) {
        for choice in self.choices.split_off(base).into_iter().rev() {
            match choice {
                Choice::RestoreStart(group, before) => self.starts[group] = before,
                Choice::Fewer { rounds, group: Some(group), .. } => {
                    self.groups[group] = rounds.last().copied().unwrap_or(self.groups[group]);
                }
                _ => {}
            }
        }
    }
}
