//! A backtracking matcher that tries the same things in the same order as `Pattern.Node.match`. It
//! keeps what is left to try on a list of its own, so that long texts do not overflow the stack.

use std::collections::HashSet;
use std::rc::Rc;

use super::choices::Choice;
use super::nodes::{Loop, Mode, Node};
use super::pattern::{code_point_at, Groups, Pattern, Subject, TooLong};

/// Where the original would seem to hang.
const MAX_STEPS: usize = 5_000_000;

pub(super) type Matched<T> = Result<T, TooLong>;

/// Where to continue: the nodes that follow each other, and what comes after them.
#[derive(Clone)]
pub(super) struct Path<'p> {
    pub at: usize,
    pub nodes: &'p [Node],
    pub rest: Rest<'p>,
}

type Rest<'p> = Option<Rc<Link<'p>>>;

pub(super) struct Link<'p> {
    step: Step<'p>,
    rest: Rest<'p>,
}

#[derive(Clone, Copy)]
enum Step<'p> {
    Nodes(&'p [Node]),
    /// The end of the body of a loop, which was entered `count` times, at last at `begin`.
    EndOfLoop { body: &'p Loop, count: i32, begin: usize },
}

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Anywhere,
    At(usize),
}

pub(super) struct Attempt<'p, 't> {
    pub pattern: &'p Pattern,
    pub subject: &'t Subject<'t>,
    pub to: usize,
    pub groups: Groups,
    /// Where the groups were entered.
    pub starts: Vec<i32>,
    pub choices: Vec<Choice<'p>>,
    /// Loops and where their bodies cannot match.
    pub failed: HashSet<(usize, usize)>,
    steps: usize,
}

impl<'p, 't> Attempt<'p, 't> {
    pub fn new(pattern: &'p Pattern, subject: &'t Subject<'t>) -> Self {
        let groups = pattern.no_groups();
        Self {
            pattern,
            subject,
            to: subject.to,
            starts: vec![-1; groups.len()],
            groups,
            choices: Vec::new(),
            failed: HashSet::new(),
            steps: 0,
        }
    }

    /// Groups that a failed attempt leaves behind stay, as in the original.
    pub fn at(&mut self, at: usize, to_end: bool) -> Matched<Option<Groups>> {
        let goal = if to_end { Goal::At(self.to) } else { Goal::Anywhere };
        let end = self.run(&self.pattern.nodes, at, goal)?;
        Ok(end.map(|end| {
            self.groups[0] = [at as i32, end as i32];
            self.groups.clone()
        }))
    }

    /// Matches nodes without a way back into them, and returns where they end.
    pub fn run(&mut self, nodes: &'p [Node], at: usize, goal: Goal) -> Matched<Option<usize>> {
        let base = self.choices.len();
        let mut path = Path { at, nodes, rest: None };
        loop {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(TooLong);
            }
            let next = if let Some((node, nodes)) = path.nodes.split_first() {
                self.enter(node, Path { nodes, ..path })?
            } else if let Some(link) = &path.rest {
                let rest = link.rest.clone();
                match link.step {
                    Step::Nodes(nodes) => Some(Path { nodes, rest, ..path }),
                    Step::EndOfLoop { body, count, begin } => {
                        Some(self.next_round(body, count, begin, Path { rest, ..path }))
                    }
                }
            } else {
                match goal {
                    Goal::At(end) if end != path.at => None,
                    _ => {
                        self.succeed(base);
                        return Ok(Some(path.at));
                    }
                }
            };
            path = match next {
                Some(next) => next,
                None => match self.go_back(base)? {
                    Some(next) => next,
                    None => return Ok(None),
                },
            };
        }
    }

    pub fn code_point(&self, at: usize) -> Option<(u32, usize)> {
        code_point_at(self.subject.text, at).filter(|_| at < self.to)
    }

    /// `path` is what follows the node.
    fn enter(&mut self, node: &'p Node, mut path: Path<'p>) -> Matched<Option<Path<'p>>> {
        let at = path.at;
        match node {
            Node::Character(set) => {
                let Some((_, length)) = self.code_point(at).filter(|(ch, _)| set(*ch)) else {
                    return Ok(None);
                };
                path.at += length;
            }
            Node::Slice(text, case) => {
                for wanted in text {
                    match self.code_point(path.at) {
                        Some((ch, length)) if case.is_same(*wanted, ch) => path.at += length,
                        _ => return Ok(None),
                    }
                }
            }
            Node::LineEnding => match self.code_point(at) {
                Some((0x0d, _)) if self.code_point(at + 1) == Some((0x0a, 1)) => {
                    self.choices.push(Choice::Try(Path { at: at + 1, ..path.clone() }));
                    path.at += 2;
                }
                Some((0x0a..=0x0d | 0x85 | 0x2028 | 0x2029, _)) => path.at += 1,
                _ => return Ok(None),
            },
            Node::Varying => return Ok(None),
            Node::BackReference(group, case) => {
                let [start, end] = self.groups[*group];
                if start < 0 {
                    return Ok(None);
                }
                let (mut old, end) = (start as usize, end as usize);
                while old < end {
                    let wanted = code_point_at(self.subject.text, old).filter(|_| old < end);
                    let found = self.code_point(path.at);
                    let (Some((wanted, length)), Some((ch, _))) = (wanted, found) else {
                        return Ok(None);
                    };
                    if case.fold(wanted) != case.fold(ch) {
                        return Ok(None);
                    }
                    old += length;
                    path.at += length;
                }
            }
            Node::Greedy { set, min } => {
                let mut count = 0;
                while let Some((_, length)) = self.code_point(path.at).filter(|(ch, _)| set(*ch)) {
                    path.at += length;
                    count += 1;
                }
                self.steps += count;
                let Some(spare) = count.checked_sub(*min as usize) else { return Ok(None) };
                self.choices.push(Choice::Shorter { path: path.clone(), spare });
            }
            Node::Optional { body, mode: Mode::Lazy } => {
                self.choices.push(Choice::LazyOptional { body, path: path.clone() });
            }
            Node::Optional { body, mode } => {
                if let Some(end) = self.run(body, at, Goal::Anywhere)? {
                    if *mode == Mode::Greedy {
                        self.choices.push(Choice::Try(path.clone()));
                    }
                    path.at = end;
                }
            }
            Node::Independent(body) => match self.run(body, at, Goal::Anywhere)? {
                Some(end) => path.at = end,
                None => return Ok(None),
            },
            Node::Repeated(repeated) => return self.repeat(repeated, path),
            Node::Branch(branches) => return Ok(self.branch(branches, path)),
            Node::Loop(body) => return Ok(Some(self.start_loop(body, path))),
            Node::Open(group) => {
                let start = std::mem::replace(&mut self.starts[*group], at as i32);
                self.choices.push(Choice::RestoreStart(*group, start));
            }
            Node::Close(group) => self.capture(*group, [self.starts[*group], at as i32]),
            Node::Still(still) => return Ok(self.holds(still, at)?.then_some(path)),
        }
        Ok(Some(path))
    }

    /// Sets a group until the path fails.
    pub fn capture(&mut self, group: usize, range: [i32; 2]) {
        let before = std::mem::replace(&mut self.groups[group], range);
        self.choices.push(Choice::RestoreGroup(group, before));
    }

    pub fn branch(&mut self, branches: &'p [Vec<Node>], path: Path<'p>) -> Option<Path<'p>> {
        let (first, others) = branches.split_first()?;
        let rest = path.link(Step::Nodes(path.nodes));
        if !others.is_empty() {
            self.choices.push(Choice::Branch { branches: others, path: path.clone() });
        }
        Some(Path { at: path.at, nodes: first, rest })
    }

    /// `Prolog.match`
    fn start_loop(&mut self, body: &'p Loop, path: Path<'p>) -> Path<'p> {
        let path = Path { nodes: &[], rest: path.link(Step::Nodes(path.nodes)), ..path };
        if body.min > 0 {
            return path.round(body, 1);
        }
        if body.max == 0 {
            return path;
        }
        if body.is_lazy {
            self.choices.push(Choice::EnterLoop { body, path: path.clone(), count: 1 });
            return path;
        }
        self.choices.push(Choice::Try(path.clone()));
        path.round(body, 1)
    }

    /// `Loop.match` and `LazyLoop.match`
    fn next_round(&mut self, body: &'p Loop, count: i32, begin: usize, path: Path<'p>) -> Path<'p> {
        if path.at <= begin {
            return path;
        }
        if count < body.min {
            return path.round(body, count + 1);
        }
        if count >= body.max || !body.is_lazy && self.failed.contains(&(body.id, path.at)) {
            return path;
        }
        if body.is_lazy {
            let count = count + 1;
            self.choices.push(Choice::EnterLoop { body, path: path.clone(), count });
            return path;
        }
        self.choices.push(Choice::LeaveLoop { body, path: path.clone() });
        path.round(body, count + 1)
    }

}

impl<'p> Path<'p> {
    fn link(&self, step: Step<'p>) -> Rest<'p> {
        // An empty step would make the chain grow with every round of a loop.
        if matches!(step, Step::Nodes([])) {
            return self.rest.clone();
        }
        Some(Rc::new(Link { step, rest: self.rest.clone() }))
    }

    /// Into the body of a loop. There are no nodes left in the path.
    pub fn round(self, body: &'p Loop, count: i32) -> Self {
        let rest = self.link(Step::EndOfLoop { body, count, begin: self.at });
        Self { at: self.at, nodes: &body.body, rest }
    }
}
