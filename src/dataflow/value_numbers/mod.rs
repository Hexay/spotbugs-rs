//! Port of `ValueNumberAnalysis`: which words have the same value.

mod frame;
mod loads;
mod model;
mod number;

use std::cell::RefCell;
use std::rc::Rc;

use super::loaded_fields::LoadedFields;
use super::{transfer_instructions, Analysis, FrameAnalysis, Knowledge, Result};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, Handle, Location};
use crate::fast_hash::FastMap;
use model::{Constants, Model};

pub use frame::ValueFrame;
pub use loads::Load;
pub use number::{ValueNumber, ValueNumbers};

pub struct ValueNumbering<'a> {
    cfg: Rc<Cfg>,
    model: Model<'a>,
    /// The values of the local variables at the start.
    entry: Vec<ValueNumber>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    numbers: ValueNumbers,
    constants: Constants,
    /// By the block that starts an exception handler.
    exceptions: FastMap<BlockId, ValueNumber>,
    before: FastMap<Location, ValueFrame>,
    after: FastMap<Location, ValueFrame>,
}

impl<'a> ValueNumbering<'a> {
    pub fn new(cfg: Rc<Cfg>, knowledge: Knowledge<'a>) -> Self {
        let mut state = State::default();
        let entry = (0..cfg.code.max_locals).map(|_| state.numbers.fresh(0)).collect();
        let fields = LoadedFields::new(&cfg.code, knowledge);
        let model = Model { code: cfg.code.clone(), fields, knowledge };
        Self { cfg, model, entry, state: RefCell::new(state) }
    }

    pub fn entry_value(&self, local: usize) -> ValueNumber {
        self.entry[local]
    }

    pub fn is_this(&self, value: ValueNumber) -> bool {
        !self.cfg.is_static() && self.entry[0].number == value.number
    }

    pub fn with_numbers<T>(&self, use_them: impl FnOnce(&mut ValueNumbers) -> T) -> T {
        use_them(&mut self.state.borrow_mut().numbers)
    }
}

impl FrameAnalysis for ValueNumbering<'_> {
    fn merge_into(&self, fact: ValueFrame, result: &mut ValueFrame) {
        self.with_numbers(|numbers| result.merge(&fact, numbers));
    }
}

impl Analysis for ValueNumbering<'_> {
    type Fact = ValueFrame;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> ValueFrame {
        ValueFrame::top(self.cfg.code.max_locals)
    }

    fn make_top(&self, fact: &mut ValueFrame) {
        fact.frame.set_top();
    }

    fn entry_fact(&self) -> Result<ValueFrame> {
        let mut fact = self.top();
        fact.frame = super::Frame::with_locals(self.entry.clone());
        Ok(fact)
    }

    fn is_top(&self, fact: &ValueFrame) -> bool {
        fact.frame.is_top()
    }

    fn is_valid(&self, fact: &ValueFrame) -> bool {
        fact.frame.is_valid()
    }

    fn is_same(&self, a: &ValueFrame, b: &ValueFrame) -> bool {
        a.is_same(b)
    }

    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &ValueFrame,
    ) -> Result<ValueFrame> {
        if let Some(thrower) = self.cfg.block(block).thrower.filter(|_| start.frame.is_valid()) {
            if self.cfg.code.instruction(thrower).is_call() {
                let mut fact = start.clone();
                self.model.run_failed_call(thrower, &mut fact);
                return Ok(fact);
            }
        }
        transfer_instructions(self, block, end, start)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut ValueFrame) -> Result<()> {
        let State { numbers, constants, before, after, .. } = &mut *self.state.borrow_mut();
        before.insert(at, fact.clone());
        self.model.run(at.handle, fact, numbers, constants)?;
        after.insert(at, fact.clone());
        Ok(())
    }

    fn meet(
        &self,
        mut fact: ValueFrame,
        edge: EdgeId,
        result: &mut ValueFrame,
        _: bool,
    ) -> Result<()> {
        let State { numbers, exceptions, .. } = &mut *self.state.borrow_mut();
        let target = self.cfg.edge(edge).target;
        if self.cfg.block(target).is_handler() && fact.frame.is_valid() {
            let exception = *exceptions.entry(target).or_insert_with(|| numbers.fresh(0));
            fact.frame.clear_stack();
            fact.frame.push(exception);
        }
        result.merge(&fact, numbers);
        Ok(())
    }

    fn describe(&self, fact: &ValueFrame) -> String {
        fact.frame.describe("|", |_, value| value.to_string())
    }

    fn recorded_before(&self, at: Location) -> Option<ValueFrame> {
        Some(self.state.borrow().before.get(&at).cloned().unwrap_or_else(|| self.top()))
    }

    fn recorded_after(&self, at: Location) -> Option<ValueFrame> {
        Some(self.state.borrow().after.get(&at).cloned().unwrap_or_else(|| self.top()))
    }
}
