//! Ports of `LockAnalysis` and `LockSet`: how often each value is locked.

use std::rc::Rc;

use super::{
    Analysis, Dataflow, MethodAnalyses, Result, ValueFrame, ValueNumber, ValueNumbering,
};
use crate::cfg::{Cfg, Direction, EdgeId, Location};
use crate::classfile::instructions::op;

const TOP: i32 = -1;
const BOTTOM: i32 = -2;

/// Counts by the number of the value, in the order of their first change.
#[derive(Debug, Clone)]
pub struct LockSet {
    counts: Vec<(i32, i32)>,
    default: i32,
}

pub struct Locks<'a> {
    cfg: Rc<Cfg>,
    numbers: Rc<Dataflow<ValueNumbering<'a>>>,
    is_synchronized: bool,
}

/// Port of `LockChecker`, which spares the analysis of methods without monitors.
pub struct LockChecker<'a> {
    locks: Option<Rc<Dataflow<Locks<'a>>>>,
    /// What is locked everywhere if there are no monitors.
    constant: LockSet,
}

impl<'a> LockChecker<'a> {
    /// Unlike the analysis, this knows no lock of a static method without monitors.
    pub fn new(analyses: &MethodAnalyses<'a>) -> Result<Self> {
        let code = &analyses.cfg.code;
        let is_monitor = |opcode| matches!(opcode, op::MONITORENTER | op::MONITOREXIT);
        let mut locks = None;
        let mut constant = LockSet::of(None);
        if code.handles().any(|handle| is_monitor(code.instruction(handle).opcode)) {
            locks = Some(analyses.locks()?.clone());
        } else if analyses.is_synchronized() {
            let numbers = analyses.value_numbers()?;
            let this = (!analyses.cfg.is_static()).then(|| numbers.analysis.entry_value(0));
            constant = LockSet::of(this);
        }
        Ok(Self { locks, constant })
    }

    pub fn at(&self, at: Location) -> Result<LockSet> {
        match &self.locks {
            Some(locks) => locks.at(at),
            None => Ok(self.constant.clone()),
        }
    }
}

impl LockSet {
    /// Nothing is locked, or only `value`.
    pub fn of(value: Option<ValueNumber>) -> Self {
        Self { counts: value.iter().map(|value| (value.number, 1)).collect(), default: 0 }
    }

    pub fn count(&self, number: i32) -> i32 {
        let known = self.counts.iter().find(|(value, _)| *value == number);
        known.map_or(self.default, |(_, count)| *count)
    }

    pub fn is_locked(&self, value: ValueNumber) -> bool {
        self.count(value.number) > 0
    }

    /// `getNumLockedObjects`
    pub fn locked_count(&self) -> usize {
        self.locked_numbers().count()
    }

    pub fn locks_nothing(&self) -> bool {
        self.locked_count() == 0
    }

    pub fn locked_numbers(&self) -> impl Iterator<Item = i32> + '_ {
        self.counts.iter().filter(|(_, count)| *count > 0).map(|(number, _)| *number)
    }

    /// `containsReturnValue`
    pub fn locks_returned_value(&self, numbers: &ValueNumbering) -> bool {
        numbers.with_numbers(|numbers| {
            let flags = ValueNumber::RETURN_VALUE;
            self.locked_numbers().any(|number| numbers.for_number(number).has_flag(flags))
        })
    }

    /// `intersectWith`: forgets the locks that `other` does not hold.
    pub fn keep_common(&mut self, other: &Self) {
        for (number, count) in &mut self.counts {
            if *count > 0 && other.count(*number) <= 0 {
                *count = 0;
            }
        }
    }

    fn set(&mut self, number: i32, count: i32) {
        match self.counts.iter_mut().find(|(value, _)| *value == number) {
            Some(known) => known.1 = count,
            None => self.counts.push((number, count)),
        }
    }

    fn change(&mut self, number: i32, delta: i32) {
        let count = self.count(number);
        if count >= 0 {
            self.set(number, if count + delta < 0 { BOTTOM } else { count + delta });
        }
    }

    fn meet(&mut self, other: &Self) {
        for (number, count) in &mut self.counts {
            *count = merge(*count, other.count(*number));
        }
        for (number, count) in &other.counts {
            self.set(*number, merge(self.count(*number), *count));
        }
        self.default = 0;
    }

    fn is_subset_of(&self, other: &Self) -> bool {
        self.counts.iter().all(|(number, count)| other.count(*number) == *count)
    }
}

fn merge(a: i32, b: i32) -> i32 {
    match (a, b) {
        (TOP, other) | (other, TOP) => other,
        (a, b) if a == b => a,
        _ => BOTTOM,
    }
}

impl<'a> Locks<'a> {
    pub fn new(
        cfg: Rc<Cfg>,
        numbers: Rc<Dataflow<ValueNumbering<'a>>>,
        is_synchronized: bool,
    ) -> Self {
        Self { cfg, numbers, is_synchronized }
    }

    fn change_top(&self, frame: &ValueFrame, fact: &mut LockSet, delta: i32) -> Result<()> {
        if frame.frame.is_valid() {
            fact.change(frame.frame.peek()?.number, delta);
        }
        Ok(())
    }
}

impl Analysis for Locks<'_> {
    type Fact = LockSet;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> LockSet {
        LockSet { counts: Vec::new(), default: TOP }
    }

    fn entry_fact(&self) -> Result<LockSet> {
        let numbers = &self.numbers.analysis;
        let locked = self.is_synchronized.then(|| match self.cfg.is_static() {
            true => numbers.with_numbers(|numbers| numbers.class_object(&self.cfg.code.class)),
            false => numbers.entry_value(0),
        });
        Ok(LockSet::of(locked))
    }

    fn is_top(&self, fact: &LockSet) -> bool {
        fact.default == TOP
    }

    fn is_valid(&self, _: &LockSet) -> bool {
        true
    }

    fn is_same(&self, a: &LockSet, b: &LockSet) -> bool {
        a.is_subset_of(b) && b.is_subset_of(a)
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, at: Location, fact: &mut LockSet) -> Result<()> {
        let instruction = self.cfg.code.instruction(at.handle);
        let delta = match instruction.opcode {
            op::MONITORENTER => 1,
            op::MONITOREXIT => -1,
            op::INVOKEVIRTUAL | op::INVOKEINTERFACE => {
                match instruction.reference().map(|called| (called.name, called.descriptor)) {
                    Some(("lock" | "lockInterruptibly", "()V")) => 1,
                    Some(("unlock", "()V")) => -1,
                    _ => return Ok(()),
                }
            }
            _ => {
                let unlocks = instruction.is_return() && self.is_synchronized;
                if unlocks && !self.cfg.is_static() {
                    fact.change(self.numbers.analysis.entry_value(0).number, -1);
                }
                return Ok(());
            }
        };
        self.change_top(&self.numbers.at(at)?, fact, delta)
    }

    fn meet(&self, fact: LockSet, _: EdgeId, result: &mut LockSet, _: bool) -> Result<()> {
        result.meet(&fact);
        Ok(())
    }

    fn describe(&self, fact: &LockSet) -> String {
        let default = (fact.default == 0).then(|| "default=0".to_owned());
        let counts = fact.counts.iter().filter(|(_, count)| *count != 0).map(|(number, count)| {
            match *count {
                TOP => format!("{number}=TOP"),
                BOTTOM => format!("{number}=BOTTOM"),
                count => format!("{number}={count}"),
            }
        });
        format!("[{}]", default.into_iter().chain(counts).collect::<Vec<_>>().join(","))
    }
}
