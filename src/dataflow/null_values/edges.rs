//! `IsNullValueAnalysis.meetInto`: what the way from one block to another tells about null.

use super::frame::NullFrame;
use super::value::NullValue;
use super::NullValues;
use crate::cfg::{BlockId, EdgeId, EdgeKind, Location};
use crate::dataflow::{Analysis, AnalysisError, Result, ValueFrame, ValueNumber};

/// A frame that is only copied once it is changed. As in the original, some questions are asked
/// about the frame before the changes.
struct Changed<'f> {
    original: &'f NullFrame,
    copy: Option<NullFrame>,
}

impl Changed<'_> {
    fn get(&mut self) -> &mut NullFrame {
        self.copy.get_or_insert_with(|| self.original.clone())
    }
}

impl NullValues<'_> {
    pub(super) fn meet_edge(
        &self,
        fact: NullFrame,
        edge: EdgeId,
        result: &mut NullFrame,
        follows_loads: bool,
    ) -> Result<()> {
        let mut changed = Changed { original: &fact, copy: None };
        if fact.frame.is_valid() {
            self.cross_edge(edge, &mut changed, follows_loads)?;
        }
        let merged = changed.copy;
        result.merge(merged.unwrap_or(fact));
        Ok(())
    }

    fn cross_edge(&self, id: EdgeId, fact: &mut Changed, follows_loads: bool) -> Result<()> {
        let edge = self.cfg.edge(id);
        let leaving = self.cfg.outgoing(edge.source).iter();
        let is_normal = |edge: &&EdgeId| !self.cfg.edge(**edge).kind.is_exception();
        if !edge.kind.is_exception() && leaving.filter(is_normal).count() > 1 {
            fact.get().change_all(NullValue::after_split);
        }
        if edge.kind == EdgeKind::SwitchDefault {
            fact.get().move_to_exception_path();
        }
        if self.cfg.block(edge.target).is_handler() {
            self.enter_handler(edge.target, fact.get());
            return Ok(());
        }
        if matches!(edge.kind, EdgeKind::IfCmp | EdgeKind::FallThrough) {
            self.apply_decision(id, fact)?;
        }
        if edge.kind == EdgeKind::FallThrough && self.cfg.is_null_check(edge.source) {
            self.pass_null_check(id, fact)?;
        }
        let target = self.numbers.start(edge.target);
        if follows_loads && target.has_merged_loads {
            let source = self.numbers.result(edge.source);
            let known: Vec<ValueNumber> =
                fact.original.known.iter().flat_map(|known| known.keys()).copied().collect();
            for old in known {
                let numbers = source.loads.source(old).and_then(|load| target.loads.get(load));
                for new in numbers.into_iter().flatten() {
                    fact.get().renumber(old, *new);
                }
            }
        }
        Ok(())
    }

    fn enter_handler(&self, handler: BlockId, fact: &mut NullFrame) {
        fact.frame.clear_stack();
        let caught = self.cfg.block(handler).catches.as_ref().and_then(Option::as_ref);
        let class = caught.and_then(|kind| kind.class_name().cloned());
        if let Some("java.lang.CloneNotSupportedException" | "java.lang.InterruptedException") =
            class.as_deref()
        {
            for value in fact.frame.slots_mut().iter_mut().filter(|value| value.might_be_null()) {
                *value = NullValue::NULL_ON_COMPLEX_PATH;
            }
        }
        fact.move_to_exception_path();
        fact.frame.push(NullValue::NON_NULL);
    }

    fn apply_decision(&self, id: EdgeId, fact: &mut Changed) -> Result<()> {
        let edge = self.cfg.edge(id);
        let Some(decision) = fact.original.decision else { return Ok(()) };
        let Some(value) = decision.on_edge(edge.kind) else {
            fact.copy = Some(self.top());
            return Ok(());
        };
        let Some((tested, last)) = decision.value.zip(self.cfg.block(edge.source).last()) else {
            return Ok(());
        };
        let at = Location { handle: last, block: edge.source };
        let before = self.numbers.at(at)?;
        let target = self.numbers.start(edge.target);
        self.replace_values(fact, tested, &before, target, value)?;
        if value.is_null() {
            self.became_null.borrow_mut().insert((at, tested));
            let position = self.cfg.code.position(last);
            let other = self.distinct.as_ref().and_then(|d| d.other_than(tested, position));
            if let Some(other) = other {
                let value = NullValue::CHECKED_NON_NULL;
                self.replace_values(fact, other, &before, target, value)?;
            }
        }
        Ok(())
    }

    /// After the check for null that comes with an instruction, its object is not null.
    fn pass_null_check(&self, id: EdgeId, fact: &mut Changed) -> Result<()> {
        let target = self.cfg.edge(id).target;
        let Some(first) = self.cfg.block(target).first() else {
            return Err(AnalysisError::Failed("no instruction after a null check".to_owned()));
        };
        let depth = self.cfg.code.instruction(first).consumed() - 1;
        let object = *fact.original.frame.stack_value(depth)?;
        if object.is_null() {
            fact.copy = Some(self.top());
        } else if !object.is_non_null() {
            let numbers = self.numbers.start(target);
            let number = *numbers.frame.stack_value(depth)?;
            let value = NullValue::used_at(Location { handle: first, block: target });
            self.replace_values(fact, number, numbers, numbers, value)?;
        }
        Ok(())
    }

    /// `before` can have more slots than the frame, for the operands of a comparison.
    fn replace_values(
        &self,
        fact: &mut Changed,
        number: ValueNumber,
        before: &ValueFrame,
        target: &ValueFrame,
        value: NullValue,
    ) -> Result<()> {
        if !target.frame.is_valid() {
            return Err(AnalysisError::Failed("Invalid frame".to_owned()));
        }
        let fact = fact.get();
        let same = before.loads.source(number).and_then(|load| target.loads.get(load));
        for other in same.into_iter().flatten().filter(|other| **other != number) {
            fact.set_known(*other, value);
        }
        fact.set_known(number, value);
        let count = fact.frame.slot_count().min(before.frame.slot_count());
        for slot in (0..count).filter(|slot| *before.frame.get(*slot) == number) {
            let corresponding = *target.frame.get(slot);
            for (slot, other) in target.frame.slots().iter().enumerate() {
                if *other == corresponding {
                    fact.frame.set(slot, value);
                }
            }
        }
        Ok(())
    }
}
