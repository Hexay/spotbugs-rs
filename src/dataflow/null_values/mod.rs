//! Port of `IsNullValueAnalysis`: which values are null, may be null or cannot be null.

mod assertions;
mod calls;
mod decisions;
mod edges;
mod frame;
mod model;
mod value;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::{
    Analysis, Dataflow, Frame, FrameAnalysis, Knowledge, Result, TypeFrames, ValueNumber,
    ValueNumbering,
};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, Handle, Location};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::classfile::ClassFile;
use crate::nullness::{Element, NullnessAnnotation};
use decisions::{Before, DistinctValues};

pub use assertions::is_assertion;
pub use calls::{
    annotated_arguments, arguments, called_method, dereferenced_arguments, method_of, returned_by,
    ValueSet,
};
pub use frame::{Decision, NullFrame};
pub use value::NullValue;

pub struct NullValues<'a> {
    cfg: Rc<Cfg>,
    class: &'a ClassFile,
    numbers: Rc<Dataflow<ValueNumbering<'a>>>,
    types: Rc<Dataflow<TypeFrames<'a>>>,
    knowledge: Knowledge<'a>,
    /// `TRACK_VALUE_NUMBERS_IN_NULL_POINTER_ANALYSIS`
    tracks_values: bool,
    distinct: Option<DistinctValues>,
    entry: NullFrame,
    became_null: RefCell<HashSet<(Location, ValueNumber)>>,
}

impl<'a> NullValues<'a> {
    pub fn new(
        cfg: Rc<Cfg>,
        class: &'a ClassFile,
        numbers: Rc<Dataflow<ValueNumbering<'a>>>,
        types: Rc<Dataflow<TypeFrames<'a>>>,
        knowledge: Knowledge<'a>,
    ) -> Self {
        let tracks_values = knowledge.effort.is_interprocedural();
        let mut entry = NullFrame::top(cfg.code.max_locals, tracks_values);
        entry.frame = Frame::with_locals(entry_values(&cfg, knowledge));
        Self {
            distinct: DistinctValues::find(&cfg, &numbers),
            became_null: RefCell::default(),
            cfg,
            class,
            numbers,
            types,
            knowledge,
            tracks_values,
            entry,
        }
    }

    /// Values and where they became null, by being set or by a branch.
    pub fn became_null(&self) -> HashSet<(Location, ValueNumber)> {
        self.became_null.borrow().clone()
    }

    /// `getFactAtMidEdge` for what the block ends with.
    pub fn at_mid_edge(&self, fact: NullFrame, edge: EdgeId) -> Result<NullFrame> {
        let mut result = self.top();
        self.meet_edge(fact, edge, &mut result, false)?;
        Ok(result)
    }

    /// Other places that got a value now have the same information.
    fn copy_to_equal_slots(&self, at: Location, fact: &mut NullFrame) -> Result<Option<ValueNumbers>> {
        let numbers = self.numbers.after(at)?.frame;
        if !numbers.is_valid() {
            return Ok(None);
        }
        let numbers = numbers.slots().to_vec();
        let count = fact.frame.slot_count();
        let first = count - self.cfg.code.instruction(at.handle).produced();
        for new in first..count {
            let value = *fact.frame.get(new);
            for old in (0..first).filter(|old| numbers[*old] == numbers[new]) {
                fact.frame.set(old, value);
            }
        }
        Ok(Some(numbers))
    }
}

type ValueNumbers = Vec<ValueNumber>;

fn entry_values(cfg: &Cfg, knowledge: Knowledge) -> Vec<NullValue> {
    let code = &cfg.code;
    let method = method_of(code, knowledge);
    let mut values = vec![NullValue::UNKNOWN; code.max_locals];
    let mut slot = 0;
    if !code.is_static {
        values[0] = NullValue::NON_NULL;
        slot = 1;
    }
    for (index, kind) in argument_types(&code.descriptor).enumerate() {
        let parameter = Element::Parameter((*method).clone(), index);
        let value = match knowledge.nullness().annotation(&parameter) {
            Some(NullnessAnnotation::CheckForNull) => NullValue::NULL_ON_SOME_PATH,
            Some(NullnessAnnotation::NonNull) => NullValue::NON_NULL,
            _ => NullValue::UNKNOWN,
        };
        let is_known = value != NullValue::UNKNOWN;
        values[slot] = if is_known { value.with_flags(NullValue::PARAMETER) } else { value };
        slot += size_of(kind);
    }
    values
}

impl FrameAnalysis for NullValues<'_> {
    fn merge_into(&self, fact: NullFrame, result: &mut NullFrame) {
        result.merge(fact);
    }
}

impl Analysis for NullValues<'_> {
    type Fact = NullFrame;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> NullFrame {
        NullFrame::top(self.cfg.code.max_locals, self.tracks_values)
    }

    fn entry_fact(&self) -> Result<NullFrame> {
        Ok(self.entry.clone())
    }

    fn is_top(&self, fact: &NullFrame) -> bool {
        fact.frame.is_top()
    }

    fn is_valid(&self, fact: &NullFrame) -> bool {
        fact.frame.is_valid()
    }

    fn is_same(&self, a: &NullFrame, b: &NullFrame) -> bool {
        a.is_same(b)
    }

    fn start_iteration(&self) {
        self.became_null.borrow_mut().clear();
    }

    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &NullFrame,
    ) -> Result<NullFrame> {
        let mut fact = start.clone();
        let mut before = Before::default();
        let last = self.cfg.block(block).last();
        for handle in self.cfg.block(block).handles() {
            if Some(handle) == end || !fact.frame.is_valid() {
                break;
            }
            if Some(handle) == last {
                before.last = Some(fact.clone());
            }
            if self.cfg.code.instruction(handle).opcode == op::INSTANCEOF {
                before.instance_check = Some(fact.clone());
            }
            self.transfer_instruction(Location { handle, block }, &mut fact)?;
        }
        if end.is_none() {
            fact.decision = self.decide(block, &before)?;
            if let Some(handle) = last {
                let numbers = self.numbers.after(Location { handle, block })?;
                if !numbers.frame.is_top() {
                    fact.forget_stale(&numbers);
                }
            }
        }
        Ok(fact)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut NullFrame) -> Result<()> {
        let new_null = self.run(at, fact)?;
        if !fact.frame.is_valid() {
            return Ok(());
        }
        let numbers = self.copy_to_equal_slots(at, fact)?;
        if let Some((numbers, slot)) = numbers.zip(new_null) {
            self.became_null.borrow_mut().insert((at, numbers[slot]));
        }
        Ok(())
    }

    fn meet(&self, fact: NullFrame, edge: EdgeId, result: &mut NullFrame, _: bool) -> Result<()> {
        self.meet_edge(fact, edge, result, true)
    }

    fn describe(&self, fact: &NullFrame) -> String {
        fact.describe()
    }
}
