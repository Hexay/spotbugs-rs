//! Port of `CallListAnalysis`: the calls that every way to an instruction starts with.

use std::rc::Rc;

use super::{Analysis, Result};
use crate::cfg::{Cfg, Direction, EdgeId, Location};
use crate::classfile::MemberRef;

pub struct CallLists {
    cfg: Rc<Cfg>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    class: String,
    pub name: String,
    descriptor: String,
}

/// `None` is top.
type Calls = Option<Vec<Call>>;

impl CallLists {
    pub fn new(cfg: Rc<Cfg>) -> Self {
        Self { cfg }
    }
}

impl From<MemberRef<'_>> for Call {
    fn from(called: MemberRef) -> Self {
        // `getClassName` does not tell arrays apart.
        let class = if called.class.starts_with('[') { "java/lang/Object" } else { called.class };
        Self {
            class: class.to_owned(),
            name: called.name.to_owned(),
            descriptor: called.descriptor.to_owned(),
        }
    }
}

impl Analysis for CallLists {
    type Fact = Calls;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> Calls {
        None
    }

    fn entry_fact(&self) -> Result<Calls> {
        Ok(Some(Vec::new()))
    }

    fn is_top(&self, fact: &Calls) -> bool {
        fact.is_none()
    }

    /// The original does not tell top from an empty list.
    fn is_same(&self, a: &Calls, b: &Calls) -> bool {
        a.as_deref().unwrap_or_default() == b.as_deref().unwrap_or_default()
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, at: Location, fact: &mut Calls) -> Result<()> {
        let instruction = self.cfg.code.instruction(at.handle);
        let called = instruction.reference().filter(|_| instruction.is_call());
        if let (Some(calls), Some(called)) = (fact, called) {
            calls.push(called.into());
        }
        Ok(())
    }

    fn meet(&self, fact: Calls, _: EdgeId, result: &mut Calls, _: bool) -> Result<()> {
        *result = match (fact, result.take()) {
            (Some(mut a), Some(b)) => {
                let shared = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
                a.truncate(shared);
                Some(a)
            }
            (a, b) => a.or(b),
        };
        Ok(())
    }

    fn describe(&self, fact: &Calls) -> String {
        let names = fact.iter().flatten().map(|call| call.name.as_str());
        names.collect::<Vec<_>>().join(",")
    }
}
