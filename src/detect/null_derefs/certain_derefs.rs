//! The part of the finder for values that are null on some path and then certainly dereferenced.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::finder::{Finder, Guaranteed, GuaranteedDeref, SortedLocations};
use crate::bugs::{BugAnnotation, LocalVariableAnnotation};
use crate::cfg::{BlockId, EdgeKind, Location};
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::{
    is_assertion, AnalysisError, Dataflow, DerefSet, Dereferences, Dominators, Locations,
    NullFrame, NullValue, Result, ValueFrame, ValueNumber,
};
use crate::java::JavaHashMap;

type DoomedAt = BTreeMap<ValueNumber, SortedLocations>;

impl Finder<'_, '_> {
    pub(super) fn examine_null_values(
        &mut self,
        dereferences: &Dataflow<Dereferences>,
        found: &mut Vec<GuaranteedDeref>,
    ) -> Result<()> {
        let mut at_statements = DoomedAt::new();
        for at in self.cfg.locations() {
            let (numbers, nulls) = (self.numbers.at(at)?, self.nulls.at(at)?);
            let certain = dereferences.after(at)?;
            self.check(at, &mut at_statements, &numbers, &nulls, &certain, false);
        }
        let covered: BTreeSet<ValueNumber> = self.guaranteed.keys().copied().collect();
        let mut doomed = DoomedAt::new();
        self.examine_edges(dereferences, &mut doomed)?;
        doomed.extend(at_statements);

        let mut assigned: BTreeMap<ValueNumber, Locations> = BTreeMap::new();
        for (at, value) in self.nulls.analysis.became_null() {
            assigned.entry(value).or_default().insert(at);
        }
        let guaranteed = std::mem::take(&mut self.guaranteed);
        for (value, Guaranteed { nulls, dereferenced }) in guaranteed.iter() {
            let mut finding = GuaranteedDeref {
                value: *value,
                nulls: nulls.clone(),
                assigned: assigned.remove(value).unwrap_or_default(),
                dereferenced: dereferenced.clone(),
                doomed: doomed.remove(value).unwrap_or_default(),
                variable: self.unknown_variable(dereferenced),
                is_at_statement: covered.contains(value),
            };
            // TODO: errors are silent here in the original as well.
            if let Ok(Some(variable)) = self.variable(&finding) {
                finding.variable = variable;
            }
            let post_dominators = self.analyses.post_dominators()?;
            self.keep_first(&mut finding.dereferenced, post_dominators);
            self.keep_first(&mut finding.assigned, post_dominators);
            let mut doomed = finding.doomed.values().copied().collect();
            self.keep_first(&mut doomed, self.analyses.dominators()?);
            finding.doomed.retain(|_, at| doomed.contains(at));
            found.push(finding);
        }
        Ok(())
    }

    fn examine_edges(
        &mut self,
        dereferences: &Dataflow<Dereferences>,
        doomed: &mut DoomedAt,
    ) -> Result<()> {
        for edge in self.cfg.edges() {
            let certain = dereferences.on_edge(edge)?;
            if certain.is_empty() {
                continue;
            }
            let (source, kind) = (self.cfg.edge(edge).source, self.cfg.edge(edge).kind);
            let numbers = self.numbers.result(source);
            let nulls = self.nulls.analysis.at_mid_edge(self.nulls.result(source).clone(), edge)?;
            let block = self.cfg.block(source);
            let at = if kind.is_exception() {
                let next = self.cfg.successor(source, EdgeKind::FallThrough);
                next.zip(block.thrower).map(|(block, handle)| Location { handle, block })
            } else {
                block.last().map(|handle| Location { handle, block: source })
            };
            let is_checked = |at: &Location| {
                !is_assertion(self.method.class.class, &self.cfg.code, at.handle)
            };
            if let Some(at) = at.filter(is_checked) {
                self.check(at, doomed, numbers, &nulls, &certain, true);
            }
        }
        Ok(())
    }

    /// `checkForUnconditionallyDereferencedNullValues`
    fn check(
        &mut self,
        at: Location,
        doomed: &mut DoomedAt,
        numbers: &ValueFrame,
        nulls: &NullFrame,
        certain: &DerefSet,
        is_edge: bool,
    ) {
        let (values, known) = (&numbers.frame, &nulls.frame);
        let is_valid = values.is_valid() && known.is_valid();
        if !is_valid || values.locals() != known.locals() || certain.is_empty() {
            return;
        }
        let is_aligned = values.slot_count() == known.slot_count();
        let slots = if is_aligned { values.slot_count() } else { values.locals() };
        for slot in 0..slots {
            let (null, value) = (*known.get(slot), *values.get(slot));
            let was_returned = null.is_null_on_some_path() && null.has_flags(NullValue::RETURNED);
            if (null.is_null() || was_returned) && certain.contains(value) {
                let at = if was_returned && !is_edge { self.cfg.previous_location(at) } else { at };
                self.note(at, doomed, certain, null, value);
            }
        }
        for (value, null) in nulls.known.iter().flat_map(JavaHashMap::iter) {
            let has_source =
                null.has_flags(NullValue::RETURNED) || null.has_flags(NullValue::FIELD);
            if (null.is_null() || null.is_null_on_some_path() && has_source)
                && certain.contains(*value)
            {
                self.note(at, doomed, certain, *null, *value);
            }
        }
    }

    fn note(
        &mut self,
        at: Location,
        doomed: &mut DoomedAt,
        certain: &DerefSet,
        null: NullValue,
        value: ValueNumber,
    ) {
        let locations = certain.locations(value);
        // TODO: log that there are none.
        if locations.is_empty() {
            return;
        }
        let found = self.guaranteed.compute_if_absent(value, Guaranteed::default);
        found.nulls.push(null);
        found.dereferenced.extend(locations);
        doomed.entry(value).or_default().entry(at.handle).or_insert(at);
    }

    fn unknown_variable(&self, dereferenced: &Locations) -> BugAnnotation {
        let pc = dereferenced.first().map_or(-1, |at| self.cfg.code.position(at.handle));
        BugAnnotation::LocalVariable(LocalVariableAnnotation::new(None, -1, pc))
    }

    fn variable(&self, finding: &GuaranteedDeref) -> Result<Option<BugAnnotation>> {
        let variable_at = |at: Location| {
            let frame = self.numbers.at(at)?;
            let variable = self.method.annotation_of_value(self.cfg, at, finding.value, &frame);
            Ok::<_, AnalysisError>(variable)
        };
        for at in &finding.dereferenced {
            if let Some(variable) = variable_at(*at)? {
                return Ok(Some(variable));
            }
        }
        for at in finding.doomed.values() {
            if let Some(variable) = variable_at(*at)? {
                return Ok(Some(variable));
            }
            let instruction = self.cfg.code.instruction(at.handle);
            if let Some(called) = instruction.reference().filter(|_| instruction.is_call()) {
                let is_static = instruction.opcode == op::INVOKESTATIC;
                // BCEL gives a dynamic call the name of its method as class.
                let class = if called.class.is_empty() { called.name } else { called.class };
                let called = MemberRef { class, ..called };
                let method = self.method.class.called_method(called, is_static);
                return Ok(Some(BugAnnotation::Method(method)));
            }
        }
        for at in &finding.assigned {
            if let Some(variable) = variable_at(*at)? {
                return Ok(Some(variable));
            }
        }
        Ok(None)
    }

    /// Removes locations that one of the others dominates.
    fn keep_first(&self, locations: &mut Locations, dominators: &Rc<Dataflow<Dominators>>) {
        let all = locations.clone();
        let dominated: BTreeSet<BlockId> =
            all.iter().flat_map(|at| dominators.strictly_dominated_by(at.block)).collect();
        let follows = |at: &Location| {
            all.iter().any(|other| other.block == at.block && other.handle < at.handle)
        };
        locations.retain(|at| !dominated.contains(&at.block) && !follows(at));
    }
}
