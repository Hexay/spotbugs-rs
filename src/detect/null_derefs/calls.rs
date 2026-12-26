//! Null as an argument, as a result or in a field that must not have it.

use super::properties::*;
use super::MethodSearch;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, IntAnnotation, MethodAnnotation, SourceLine, WarningProperties,
    HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Instruction, Location};
use crate::classfile::descriptor::argument_types;
use crate::classfile::instructions::op;
use crate::dataflow::{arguments, called_method, NullValue, Result, ValueFrame};
use crate::detect::context::ACC_PRIVATE;
use crate::nullness::{Element, NullnessAnnotation};

const DANGEROUS_ROLE: &str = "METHOD_DANGEROUS_TARGET_ACTUAL_GUARANTEED_NULL";

/// The index of an argument that is null, and its depth in the stack.
type NullArgument = (usize, usize);

struct Call<'c> {
    at: Location,
    instruction: &'c Instruction,
    called: &'c MemberId,
    numbers: &'c ValueFrame,
    arguments: Vec<NullArgument>,
    is_caught: bool,
}

impl MethodSearch<'_, '_> {
    /// `checkCallSitesAndReturnInstructions`
    pub(super) fn examine_uses(&mut self) -> Result<()> {
        let must_not_return_null = self.must_not_return_null();
        self.analyses.types()?;
        for at in self.cfg.locations() {
            let numbers = self.numbers.at(at)?;
            if !numbers.frame.is_valid() {
                continue;
            }
            let instruction = self.cfg.code.instruction(at.handle);
            match instruction.opcode {
                op::ARETURN if must_not_return_null => self.examine_return(at, &numbers)?,
                op::PUTFIELD => self.examine_store(at, instruction, &numbers)?,
                _ if instruction.is_call() => self.examine_call(at, instruction, &numbers)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn null_on_top(&self, at: Location) -> Result<Option<NullValue>> {
        let frame = self.nulls.at(at)?.frame;
        let top = frame.is_valid().then(|| frame.peek().copied()).transpose()?;
        Ok(top.filter(|value| value.is_null()))
    }

    fn default_line(&self, at: Location) -> BugAnnotation {
        BugAnnotation::SourceLine(self.line(at, SourceLine::DEFAULT_ROLE))
    }

    fn examine_return(&mut self, at: Location, numbers: &ValueFrame) -> Result<()> {
        let Some(null) = self.null_on_top(at)? else { return Ok(()) };
        let (kind, priority) = match self.method.method.name.as_str() {
            "clone" => ("NP_CLONE_COULD_RETURN_NULL", NORMAL_PRIORITY),
            "toString" => ("NP_TOSTRING_COULD_RETURN_NULL", NORMAL_PRIORITY),
            _ if null.is_on_exception_path() => ("NP_NONNULL_RETURN_VIOLATION", NORMAL_PRIORITY),
            _ => ("NP_NONNULL_RETURN_VIOLATION", HIGH_PRIORITY),
        };
        let mut bug = self.method.plain_bug(kind, priority);
        bug.annotations.extend(self.variable(at, *numbers.frame.peek()?, numbers));
        self.accumulate(bug, self.line(at, SourceLine::DEFAULT_ROLE));
        Ok(())
    }

    fn examine_store(
        &mut self,
        at: Location,
        instruction: &Instruction,
        numbers: &ValueFrame,
    ) -> Result<()> {
        let Some(field) = instruction.member() else { return Ok(()) };
        if self.null_on_top(at)?.is_none() {
            return Ok(());
        }
        let knowledge = self.analyses.knowledge();
        let field = knowledge.members.field(knowledge.classes, MemberId::as_ref(field), false);
        let element = Element::Field((*field).clone());
        if self.annotation(&element) != Some(NullnessAnnotation::NonNull) {
            return Ok(());
        }
        let mut bug = self.method.plain_bug("NP_STORE_INTO_NONNULL_FIELD", HIGH_PRIORITY);
        bug.annotations.push(self.method.class.known_field(&field));
        bug.annotations.extend(self.variable(at, *numbers.frame.peek()?, numbers));
        bug.annotations.push(self.default_line(at));
        self.bugs.report(bug);
        Ok(())
    }

    fn examine_call(
        &mut self,
        at: Location,
        instruction: &Instruction,
        numbers: &ValueFrame,
    ) -> Result<()> {
        let Some(reference) = instruction.reference() else { return Ok(()) };
        let descriptor = reference.descriptor;
        let is_equals = reference.name == "equals" && descriptor == "(Ljava/lang/Object;)Z";
        if is_equals || !argument_types(descriptor).any(|kind| kind.starts_with(['L', '['])) {
            return Ok(());
        }
        let frame = self.nulls.at(at)?.frame;
        if !frame.is_valid() {
            return Ok(());
        }
        let mut null_arguments = Vec::new();
        for (index, (_, depth)) in arguments(descriptor).into_iter().enumerate() {
            let value = *frame.stack_value(depth)?;
            let is_uncertain =
                value.is_on_exception_path() || value.has_flags(NullValue::RETURNED);
            if value.is_null() && !is_uncertain {
                null_arguments.push((index, depth));
            }
        }
        let pc = self.position(at);
        let is_caught = self.method.catches_null_indirectly(pc);
        if null_arguments.is_empty()
            || self.method.catches_null_explicitly(pc)
            || is_caught && self.is_test()
        {
            return Ok(());
        }
        let called = called_method(instruction, self.analyses.knowledge());
        let Some(called) = &called else { return Ok(()) };
        let arguments = null_arguments;
        let call = Call { at, instruction, called, numbers, arguments, is_caught };
        // The original skips the call after a missing class.
        if self.examine_dereferences(&call)? {
            self.examine_annotations(&call)?;
        }
        Ok(())
    }

    fn start_bug(&self, kind: &str, priority: i32, call: &Call) -> BugInstance {
        let priority = priority + i32::from(call.is_caught);
        let mut bug = self.method.plain_bug(kind, priority);
        let role = MethodAnnotation::CALLED_ROLE;
        bug.annotations.push(self.method.class.known_method(call.called, role));
        bug
    }

    fn variable_passed(&self, call: &Call, depth: usize) -> Result<Option<BugAnnotation>> {
        let value = *call.numbers.frame.stack_value(depth)?;
        Ok(self.variable(call.at, value, call.numbers))
    }

    /// `checkUnconditionallyDereferencedParam`. False if a class is missing.
    fn examine_dereferences(&mut self, call: &Call) -> Result<bool> {
        let Call { at, instruction, called, .. } = *call;
        let knowledge = self.analyses.knowledge();
        let types = self.analyses.types()?;
        let targets = types.analysis.concrete_call_targets(instruction, &types.at(at)?);
        let Some(targets) = self.bugs.check_class(targets) else { return Ok(false) };
        let is_annotated = |index: usize| {
            let element = Element::Parameter(called.clone(), index);
            self.annotation(&element) == Some(NullnessAnnotation::NonNull)
        };
        let arguments = call.arguments.iter().copied();
        let candidates = arguments.filter(|(index, _)| *index < 32 && !is_annotated(*index));
        let candidates: Vec<NullArgument> = candidates.collect();
        let mask = candidates.iter().fold(0u32, |mask, (index, _)| mask | 1 << index);
        let known = knowledge.nullness.dereferenced.borrow();
        let dereferenced = |target: &MemberId| known.get(target).map_or(0, |all| all & mask);
        let dangerous: Vec<_> = targets.iter().filter(|t| dereferenced(&t.id) != 0).collect();
        let violated = dangerous.iter().fold(0, |all, target| all | dereferenced(&target.id));
        let Some(first) = dangerous.first() else { return Ok(true) };

        let mut properties = WarningProperties::default();
        let are_all = dangerous.len() == targets.len();
        let is_only = are_all && dangerous.len() == 1;
        if are_all {
            properties.add(ALL_DANGEROUS_TARGETS);
        }
        if is_only {
            properties.add(MONOMORPHIC_CALL_SITE);
        }
        let is_private_call = is_only && first.member().access & ACC_PRIVATE != 0;
        let is_direct = matches!(instruction.opcode, op::INVOKESTATIC | op::INVOKESPECIAL);
        let is_virtual = !is_private_call && !is_direct;
        let (kind, priority) = match is_virtual {
            false => ("NP_NULL_PARAM_DEREF_NONVIRTUAL", HIGH_PRIORITY),
            true if are_all => ("NP_NULL_PARAM_DEREF_ALL_TARGETS_DANGEROUS", NORMAL_PRIORITY),
            true => return Ok(true),
        };
        properties.add(ACTUAL_PARAMETER_GUARANTEED_NULL);
        if self.is_safe_parsing(called, at) {
            return Ok(true);
        }
        let mut bug = self.start_bug(kind, priority, call);
        bug.annotations.push(self.default_line(at));
        self.add_method_properties(&mut properties);
        for (index, depth) in candidates.iter().filter(|(index, _)| violated & 1 << index != 0) {
            properties.add(ARG_DEFINITELY_NULL);
            bug.annotations.extend(self.variable_passed(call, *depth)?);
            bug.annotations.push(parameter(*index, "INT_NULL_ARG"));
        }
        if is_virtual {
            let methods = dangerous.iter();
            let class = self.method.class;
            let targets = methods.map(|t| class.entire_known_method(&t.id, DANGEROUS_ROLE));
            bug.annotations.extend(targets);
        }
        drop(known);
        self.report(bug, properties, at);
        Ok(true)
    }

    /// `checkNonNullParam`
    fn examine_annotations(&mut self, call: &Call) -> Result<()> {
        let nullness = self.analyses.knowledge().nullness();
        for &(index, depth) in &call.arguments {
            if !nullness.must_be_nonnull(call.called, index) {
                continue;
            }
            let mut properties = WarningProperties::default();
            self.add_location_properties(&mut properties, &[call.at], false);
            if self.is_duplicated(&mut properties, call.at, false) {
                return Ok(());
            }
            let is_private = nullness.access(call.called) & ACC_PRIVATE != 0;
            let is_lowered = is_private && !call.is_caught;
            let priority = HIGH_PRIORITY + i32::from(is_lowered);
            let mut bug = self.start_bug("NP_NONNULL_PARAM_VIOLATION", priority, call);
            bug.annotations.push(parameter(index, "INT_NULL_ARG"));
            bug.annotations.extend(self.variable_passed(call, depth)?);
            bug.annotations.push(self.default_line(call.at));
            properties.decorate(&mut bug, self.method.class.shared.is_relaxed);
            self.bugs.report(bug);
        }
        Ok(())
    }

    /// `safeCallToPrimateParseMethod`
    pub(super) fn is_safe_parsing(&self, called: &MemberId, at: Location) -> bool {
        const CAUGHT: [&str; 4] = [
            "java/lang/NumberFormatException",
            "java/lang/IllegalArgumentException",
            "java/lang/RuntimeException",
            "java/lang/Exception",
        ];
        let pc = self.position(at);
        called.class == "java/lang/Integer"
            && CAUGHT.iter().any(|class| self.method.try_block_size(class, pc).is_some())
    }
}

/// `addParameterAnnotation`
pub(super) fn parameter(index: usize, role: &'static str) -> BugAnnotation {
    BugAnnotation::Int(IntAnnotation { value: index as i32 + 1, role })
}
