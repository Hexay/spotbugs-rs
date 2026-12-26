//! Port of `UnconditionalValueDerefAnalysis`: which values will certainly be dereferenced later,
//! unless there is an exception.

mod set;

use std::rc::Rc;

use super::null_values::{
    annotated_arguments, called_method, dereferenced_arguments, is_assertion, method_of,
};
use super::{
    Analysis, Dataflow, Knowledge, NullFrame, NullValue, NullValues, Result, TypeFrames,
    ValueFrame, ValueNumber, ValueNumbering, ValueSet,
};
use crate::analysis::MemberId;
use crate::cfg::{Cfg, Direction, EdgeId, EdgeKind, Instruction, Location};
use crate::classfile::instructions::op;
use crate::classfile::{ClassFile, Member};
use crate::nullness::{Element, NullnessAnnotation};

pub use set::{DerefSet, Locations};

pub struct Dereferences<'a> {
    cfg: Rc<Cfg>,
    class: &'a ClassFile,
    method: &'a Member,
    numbers: Rc<Dataflow<ValueNumbering<'a>>>,
    nulls: Rc<Dataflow<NullValues<'a>>>,
    types: Rc<Dataflow<TypeFrames<'a>>>,
    knowledge: Knowledge<'a>,
}

/// Neither certainly null nor certainly not null.
fn is_doubtful(value: NullValue) -> bool {
    !value.is_non_null() && !value.is_null()
}

impl<'a> Dereferences<'a> {
    pub fn new(
        cfg: Rc<Cfg>,
        (class, method): (&'a ClassFile, &'a Member),
        numbers: Rc<Dataflow<ValueNumbering<'a>>>,
        nulls: Rc<Dataflow<NullValues<'a>>>,
        types: Rc<Dataflow<TypeFrames<'a>>>,
        knowledge: Knowledge<'a>,
    ) -> Self {
        Self { cfg, class, method, numbers, nulls, types, knowledge }
    }

    fn is_required(&self, element: Element) -> bool {
        self.knowledge.nullness().annotation(&element) == Some(NullnessAnnotation::NonNull)
    }

    /// Whether the value on top of the stack must not be null here, by an explicit check or by an
    /// annotation.
    fn requires_top(&self, at: Location, instruction: &Instruction) -> bool {
        let Knowledge { classes, members, .. } = self.knowledge;
        let code = &self.cfg.code;
        match instruction.opcode {
            op::IFNONNULL => {
                let is_field_load = code.previous(at.handle).is_some_and(|previous| {
                    matches!(code.instruction(previous).opcode, op::GETFIELD | op::GETSTATIC)
                });
                !is_field_load && code.is_explicit_null_check(at.handle)
            }
            op::ARETURN => {
                let method = method_of(code, self.knowledge);
                self.is_required(Element::Method((*method).clone()))
            }
            op::PUTFIELD | op::PUTSTATIC => instruction.member().is_some_and(|member| {
                let is_static = instruction.opcode == op::PUTSTATIC;
                let member = MemberId::as_ref(member);
                let field = members.field_with_access(classes, member, is_static);
                field.is_reference() && self.is_required(Element::Field((*field.id).clone()))
            }),
            _ => false,
        }
    }

    fn add_arguments(
        &self,
        at: Location,
        call: &Instruction,
        numbers: &ValueFrame,
        fact: &mut DerefSet,
    ) -> Result<()> {
        let nulls = self.nulls.at(at)?;
        if !nulls.frame.is_valid() {
            return Ok(());
        }
        let mut depths = dereferenced_arguments(at, call, &self.types, self.knowledge)?;
        if !self.expects_failure(at, call) {
            depths.extend(annotated_arguments(call, self.knowledge));
        }
        for depth in depths {
            if is_doubtful(*nulls.frame.stack_value(depth)?) {
                fact.add(*numbers.frame.stack_value(depth)?, at);
            }
        }
        Ok(())
    }

    /// Whether the exception that a call throws for null is caught.
    fn expects_failure(&self, at: Location, call: &Instruction) -> bool {
        let pc = self.cfg.code.position(at.handle);
        let is_caught = |exception: &str| {
            let handlers = self.method.code().into_iter().flat_map(|code| &code.handlers);
            handlers.filter(|h| h.catch_type != 0).any(|handler| {
                (i32::from(handler.start_pc)..=i32::from(handler.end_pc)).contains(&pc)
                    && self.class.constants.class_name(handler.catch_type) == Ok(exception)
            })
        };
        let parses = || {
            called_method(call, self.knowledge)
                .is_some_and(|called| called.class == "java/lang/Integer")
        };
        is_caught("java/lang/NullPointerException")
            || parses() && is_caught("java/lang/NumberFormatException")
    }

    /// The object of an instruction that comes after a check by the JVM.
    fn add_object(&self, at: Location, numbers: &ValueFrame, fact: &mut DerefSet) -> Result<()> {
        if self.cfg.block(at.block).first() != Some(at.handle) {
            return Ok(());
        }
        let check = self.cfg.predecessor(at.block, EdgeKind::FallThrough);
        let Some(check) = check.filter(|check| self.cfg.is_null_check(*check)) else {
            return Ok(());
        };
        let depth = self.cfg.code.instruction(at.handle).consumed() - 1;
        let object = *numbers.frame.stack_value(depth)?;
        let is_this = !self.cfg.code.is_static && *numbers.frame.get(0) == object;
        if is_this || object.has_flag(ValueNumber::CLASS_OBJECT) {
            return Ok(());
        }
        let before: &NullFrame = self.nulls.start(check);
        if before.frame.is_valid() && is_doubtful(*before.frame.stack_value(depth)?) {
            fact.add(object, at);
        }
        Ok(())
    }

    /// Translates numbers for merged values into those from before merging.
    fn before_edge(&self, fact: &DerefSet, id: EdgeId) -> DerefSet {
        let edge = self.cfg.edge(id);
        let source = self.numbers.result(edge.source);
        let target = self.numbers.start(edge.target);
        let mut before = fact.clone();
        if source.frame.is_valid() && target.frame.is_valid() {
            let count = if source.frame.slot_count() == target.frame.slot_count() {
                source.frame.slot_count()
            } else {
                source.frame.locals()
            };
            for slot in 0..count {
                let (old, merged) = (*source.frame.get(slot), *target.frame.get(slot));
                if old != merged {
                    before.remove(old);
                    if fact.contains(merged) {
                        before.set(old, fact.locations(merged));
                    }
                }
            }
            if count > 0 {
                translate_loads(&mut before, source, target);
            }
        }
        before.retain_known(source);
        before
    }

    fn known_non_null(&self, id: EdgeId) -> Option<ValueNumber> {
        let edge = self.cfg.edge(id);
        let nulls = self.nulls.result(edge.source);
        let decision = nulls.decision.filter(|_| nulls.frame.is_valid())?;
        decision.on_edge(edge.kind).filter(|value| value.is_non_null())?;
        decision.value
    }

    fn is_exceptional(&self, id: EdgeId) -> bool {
        let edge = self.cfg.edge(id);
        let last = || self.cfg.block(edge.source).last();
        edge.kind.is_exception()
            || edge.kind == EdgeKind::FallThrough
                && last().is_some_and(|last| self.cfg.code.is_explicit_null_check(last))
    }
}

fn translate_loads(fact: &mut DerefSet, source: &ValueFrame, target: &ValueFrame) {
    // One translation can enable the next, so the order counts.
    let mut loaded = ValueSet::new();
    loaded.extend(source.loads.iter().flat_map(|(_, values)| values).map(|value| (*value, ())));
    for old in loaded.keys() {
        let Some(load) = source.loads.source(*old) else { continue };
        for merged in target.loads.get(load).into_iter().flatten() {
            if merged.has_flag(ValueNumber::PHI_NODE)
                && fact.contains(*merged)
                && !fact.contains(*old)
                && target.loads.source(*merged) == Some(load)
            {
                fact.set(*old, fact.locations(*merged));
            }
        }
    }
}

impl Analysis for Dereferences<'_> {
    type Fact = DerefSet;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Backward
    }

    fn top(&self) -> DerefSet {
        DerefSet::top()
    }

    fn entry_fact(&self) -> Result<DerefSet> {
        Ok(DerefSet::default())
    }

    fn is_top(&self, fact: &DerefSet) -> bool {
        fact.is_top
    }

    fn is_same(&self, a: &DerefSet, b: &DerefSet) -> bool {
        a == b
    }

    fn transfer_instruction(&self, at: Location, fact: &mut DerefSet) -> Result<()> {
        if fact.is_top {
            return Ok(());
        }
        if is_assertion(self.class, &self.cfg.code, at.handle) {
            *fact = DerefSet::default();
            return Ok(());
        }
        let numbers = self.numbers.at(at)?;
        if !numbers.frame.is_valid() {
            *fact = DerefSet::top();
            return Ok(());
        }
        let instruction = self.cfg.code.instruction(at.handle);
        if instruction.is_call() {
            self.add_arguments(at, instruction, &numbers, fact)?;
        } else if self.requires_top(at, instruction) {
            let nulls = self.nulls.at(at)?;
            if nulls.frame.is_valid() && is_doubtful(*nulls.frame.peek()?) {
                fact.add(*numbers.frame.peek()?, at);
            }
        }
        self.add_object(at, &numbers, fact)
    }

    fn meet(&self, fact: DerefSet, id: EdgeId, result: &mut DerefSet, is_only: bool) -> Result<()> {
        if fact.is_top || !is_only && self.is_exceptional(id) {
            return Ok(());
        }
        let mut fact = self.before_edge(&fact, id);
        let non_null = self.known_non_null(id);
        if let Some(value) = non_null {
            fact.remove(value);
        }
        if result.is_top {
            *result = fact;
        } else {
            result.merge(&fact, non_null);
        }
        Ok(())
    }

    fn describe(&self, fact: &DerefSet) -> String {
        fact.describe(&self.cfg)
    }
}
