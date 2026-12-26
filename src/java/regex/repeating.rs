//! `Curly` and `GroupCurly`: repetitions whose rounds each match in one way only.

use super::choices::Choice;
use super::matching::{Attempt, Goal, Matched, Path};
use super::nodes::{Mode, Repeated};

impl<'p> Attempt<'p, '_> {
    /// `path` is what follows the repetition.
    pub(super) fn repeat(
        &mut self,
        repeated: &'p Repeated,
        mut path: Path<'p>,
    ) -> Matched<Option<Path<'p>>> {
        if let Some(group) = repeated.group {
            self.capture(group, self.groups[group]);
        }
        for _ in 0..repeated.min {
            let Some(end) = self.round(repeated, path.at)? else { return Ok(None) };
            // Further rounds would not get on either.
            if std::mem::replace(&mut path.at, end) == end {
                break;
            }
        }
        match repeated.mode {
            Mode::Greedy => self.repeat_greedily(repeated, path).map(Some),
            Mode::Lazy => {
                let count = repeated.min;
                self.choices.push(Choice::More { repeated, path: path.clone(), count });
                Ok(Some(path))
            }
            Mode::Possessive => {
                let mut count = repeated.min;
                while count < repeated.max {
                    let Some(end) = self.round(repeated, path.at)? else { break };
                    if std::mem::replace(&mut path.at, end) == end {
                        break;
                    }
                    count += 1;
                }
                Ok(Some(path))
            }
        }
    }

    /// Matches the body once and sets the group.
    fn round(&mut self, repeated: &'p Repeated, at: usize) -> Matched<Option<usize>> {
        let end = self.run(&repeated.body, at, Goal::Anywhere)?;
        if let (Some(group), Some(end)) = (repeated.group, end) {
            self.groups[group] = [at as i32, end as i32];
        }
        Ok(end)
    }

    fn repeat_greedily(
        &mut self,
        repeated: &'p Repeated,
        mut path: Path<'p>,
    ) -> Matched<Path<'p>> {
        let group = repeated.group;
        let before = group.map_or([-1; 2], |group| self.groups[group]);
        let mut rounds = Vec::new();
        for _ in repeated.min..repeated.max {
            match self.run(&repeated.body, path.at, Goal::Anywhere)? {
                Some(end) if end != path.at => {
                    rounds.push([path.at as i32, end as i32]);
                    path.at = end;
                }
                _ => break,
            }
        }
        if let (Some(group), Some(last)) = (group, rounds.last()) {
            self.groups[group] = *last;
        }
        if !rounds.is_empty() {
            self.choices.push(Choice::Fewer { path: path.clone(), rounds, group, before });
        }
        Ok(path)
    }

    /// Continues after one round less.
    pub(super) fn give_back(
        &mut self,
        mut path: Path<'p>,
        mut rounds: Vec<[i32; 2]>,
        group: Option<usize>,
        before: [i32; 2],
    ) -> Path<'p> {
        if let Some([start, _]) = rounds.pop() {
            path.at = start as usize;
        }
        if let Some(group) = group {
            self.groups[group] = rounds.last().copied().unwrap_or(before);
        }
        if !rounds.is_empty() {
            self.choices.push(Choice::Fewer { path: path.clone(), rounds, group, before });
        }
        path
    }

    /// Continues after another round of a lazy repetition.
    pub(super) fn one_more(
        &mut self,
        repeated: &'p Repeated,
        mut path: Path<'p>,
        count: i32,
    ) -> Matched<Option<Path<'p>>> {
        if count >= repeated.max {
            return Ok(None);
        }
        let end = self.run(&repeated.body, path.at, Goal::Anywhere)?;
        let Some(end) = end.filter(|end| *end != path.at) else { return Ok(None) };
        if let Some(group) = repeated.group {
            self.groups[group] = [path.at as i32, end as i32];
        }
        path.at = end;
        self.choices.push(Choice::More { repeated, path: path.clone(), count: count + 1 });
        Ok(Some(path))
    }
}
