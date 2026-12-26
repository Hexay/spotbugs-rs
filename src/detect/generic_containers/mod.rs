//! Port of `FindUnrelatedTypesInGenericContainer`: containers that are asked for something they
//! cannot hold, or for themselves.

mod calls;
mod matching;

use super::analyzed_method::argument;
use super::context::{is_synthetic, ClassContext};
use super::equality::Compatibility;
use super::method_context::MethodContext;
use super::test_cases::is_likely_test;
use crate::analysis::MemberId;
use crate::bugs::{
    warning_properties, BugAccumulator, BugAnnotation, BugReporter, FieldAnnotation,
    LocalVariableAnnotation, WarningProperties, HIGH_PRIORITY, IGNORE_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Instruction, Location};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::classfile::{reader, MemberRef};
use crate::dataflow::{
    has_parameters_of_map, MethodAnalyses, Result, TypeFrame, ValueFrame, ValueNumber,
};
use crate::types::{Generic, Type};
use calls::{checks_of, Check};
use matching::{compare, is_generic_collection};

warning_properties! { "edu.umd.cs.findbugs.props.GeneralWarningProperty";
    NOISY_BUG "NOISY_BUG" AtMostMedium
}

const CALLS: [u8; 4] =
    [op::INVOKEINTERFACE, op::INVOKEVIRTUAL, op::INVOKESPECIAL, op::INVOKESTATIC];

/// The original throws an exception that ends its work on the class.
struct Unexpected;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if is_synthetic(method.method) || !method.has_opcode(&CALLS) {
            continue;
        }
        // TODO: log errors other than skipped methods.
        let Ok(analyses) = method.analyses() else { continue };
        let mut found = BugAccumulator::default();
        let mut search = Search { method: &method, analyses: &analyses, bugs, found: &mut found };
        match search.run() {
            Ok(Ok(())) => found.report_unshared(bugs),
            // TODO: log the exception.
            Ok(Err(Unexpected)) => return Ok(()),
            Err(_) => {}
        }
    }
    Ok(())
}

struct Search<'s, 'a> {
    method: &'s MethodContext<'a>,
    analyses: &'s MethodAnalyses<'a>,
    bugs: &'s mut BugReporter,
    found: &'s mut BugAccumulator,
}

struct Call<'c> {
    at: Location,
    /// As in the instruction.
    named: MemberRef<'c>,
    is_static: bool,
    next: Option<&'c Instruction>,
    types: TypeFrame,
    numbers: ValueFrame,
}

impl Call<'_> {
    /// The value at the same place in one of the frames: the container, or an argument.
    fn container<'f, V: Clone>(&self, frame: &'f crate::dataflow::Frame<V>) -> Result<&'f V> {
        if self.is_static {
            return argument(frame, self.named, 0);
        }
        frame.stack_value(argument_types(self.named.descriptor).map(size_of).sum())
    }

    /// Whether the result goes to an assertion, or into something that cannot be told.
    fn is_followed_by(&self, assertion: &str) -> bool {
        self.next.is_some_and(|next| {
            next.opcode == op::INVOKEDYNAMIC
                || next.is_call() && next.member().is_some_and(|called| called.name == assertion)
        })
    }
}

impl Search<'_, '_> {
    fn run(&mut self) -> Result<std::result::Result<(), Unexpected>> {
        let (types, numbers) = (self.analyses.types()?, self.analyses.value_numbers()?);
        let code = &self.analyses.cfg.code;
        let shared = self.method.class.shared;
        for at in self.analyses.cfg.locations() {
            let instruction = code.instruction(at.handle);
            if !CALLS.contains(&instruction.opcode) {
                continue;
            }
            let Some(named) = instruction.member() else { continue };
            let named = MemberId::as_ref(named);
            let is_static = instruction.opcode == op::INVOKESTATIC;
            let called = shared.stack.members.method(&shared.classes, named, is_static);
            for check in checks_of(MemberId::as_ref(&called)) {
                let is_known = shared.classes.is_known_subtype(&called.class, check.container);
                if !is_known.unwrap_or(is_multiset_of_collections(&called.class, &check)) {
                    continue;
                }
                let types = types.at(at)?;
                if !types.is_valid() {
                    continue;
                }
                let kind = &argument(&types, named, check.argument)?.kind;
                if matches!(kind, Type::Top | Type::Null) {
                    continue;
                }
                let numbers = numbers.at(at)?;
                // TODO: log an error.
                if !numbers.frame.is_valid() {
                    continue;
                }
                let next = code.next(at.handle).map(|next| code.instruction(next));
                let call = Call { at, named, is_static, next, types, numbers };
                if self.check(&call, &check)?.is_err() {
                    return Ok(Err(Unexpected));
                }
            }
        }
        Ok(Ok(()))
    }

    fn check(&mut self, call: &Call, check: &Check) -> Result<std::result::Result<(), Unexpected>> {
        let name = call.named.name;
        let container = *call.container(&call.numbers.frame)?;
        let element = *argument(&call.numbers.frame, call.named, check.argument)?;
        if container == element {
            if name.starts_with("contains") && call.is_followed_by("assertFalse") {
                return Ok(Ok(()));
            }
            self.report_self_call(call, container);
        }
        let Type::Generic(operand) = &call.container(&call.types)?.kind else { return Ok(Ok(())) };
        if !self.is_checked_container(operand, check) {
            return Ok(Ok(()));
        }
        let actual = &argument(&call.types, call.named, check.argument)?.kind;
        let parameters = operand.parameters().unwrap_or_default();
        let whole = Type::Generic(operand.clone());
        let is_all = check.parameter.is_none();
        let expected = check.parameter.map_or(&whole, |index| &parameters[index]);
        let compared = match (is_all, actual) {
            (false, _) => actual,
            (true, Type::Generic(generic)) => {
                match generic.parameters().and_then(<[Type]>::first) {
                    Some(parameter) => parameter,
                    None => return Ok(Err(Unexpected)),
                }
            }
            (true, _) => return Ok(Ok(())),
        };
        let shared = self.method.class.shared;
        let Some(found) = compare(shared, expected, actual, is_all) else {
            return Ok(Err(Unexpected));
        };
        let is_self = !is_all
            && expected.descriptor() != "Ljava/lang/Object;"
            && (whole.java_equals(actual)
                || actual.parameters().is_some_and(|known| are_equal(known, parameters)));
        if !is_self && (found == Compatibility::SeemsOk || found.priority() == IGNORE_PRIORITY) {
            return Ok(Ok(()));
        }
        let is_asserted = if name.starts_with("contains") || name == "remove" {
            call.is_followed_by("assertFalse")
        } else {
            name == "get" && call.is_followed_by("assertNull")
        };
        if is_asserted {
            return Ok(Ok(()));
        }
        let is_noisy = name == "get" && self.is_result_dereferenced(call.at)?;
        let expected = expected.upper_bound();
        let mut priority = found.priority();
        if !operand.class_name.starts_with("java.util") {
            priority = priority.max(NORMAL_PRIORITY);
        }
        if is_likely_test(self.method.class, self.method.method) {
            priority = priority.max(NORMAL_PRIORITY);
        } else if is_self {
            priority = HIGH_PRIORITY;
        }
        let class = self.method.class;
        let targets = class.equals_methods(&class_or_object(compared));
        if class.are_comparable(&targets, &class_or_object(expected)) {
            priority += 2;
        }
        let cfg = &self.analyses.cfg;
        let mut bug = self.method.method_gen_bug("GC_UNRELATED_TYPES", priority, cfg);
        bug.annotations.extend(class.found_and_expected_types(actual, expected));
        bug.annotations.push(self.called(call));
        bug.annotations.extend(self.invoked_on(call, container));
        bug.annotations.extend(self.passed(call, element));
        bug.annotations.extend(class.equals_used(targets.iter().map(|target| &target.id)));
        if is_noisy {
            let mut properties = WarningProperties::default();
            properties.add(NOISY_BUG);
            properties.decorate(&mut bug, class.shared.is_relaxed);
        }
        let line = self.method.source_line_of(cfg, call.at);
        self.found.add(bug, line, self.bugs);
        Ok(Ok(()))
    }

    fn report_self_call(&mut self, call: &Call, container: ValueNumber) {
        let (kind, priority) = match call.named.name {
            "removeAll" => ("DMI_USING_REMOVEALL_TO_CLEAR_COLLECTION", NORMAL_PRIORITY),
            name if name.ends_with("All") => ("DMI_VACUOUS_SELF_COLLECTION_CALL", NORMAL_PRIORITY),
            _ => ("DMI_COLLECTIONS_SHOULD_NOT_CONTAIN_THEMSELVES", HIGH_PRIORITY),
        };
        let cfg = &self.analyses.cfg;
        let mut bug = self.method.method_gen_bug(kind, priority, cfg);
        bug.annotations.push(self.called(call));
        bug.annotations.extend(self.invoked_on(call, container));
        let line = self.method.source_line_of(cfg, call.at);
        self.found.add(bug, line, self.bugs);
    }

    /// Whether the type parameters of a class are known to be those of the container.
    fn is_checked_container(&self, operand: &Generic, check: &Check) -> bool {
        let count = check.parameter_count();
        if operand.parameters().map_or(0, <[Type]>::len) != count {
            return false;
        }
        let shared = self.method.class.shared;
        let name = operand.class_name.replace('.', "/");
        is_generic_collection(shared, &name)
            && (count != 2
                || !shared.classes.is_subtype(&name, "java/util/Map")
                || has_parameters_of_map(&name, &shared.classes))
    }

    fn is_result_dereferenced(&self, at: Location) -> Result<bool> {
        let dereferenced = self.analyses.dereferences()?.at(at)?;
        let after = self.analyses.value_numbers()?.after(at)?;
        let result = *after.frame.peek()?;
        let is_dereferenced = dereferenced.values().any(|value| value == result);
        Ok(is_dereferenced)
    }

    fn called(&self, call: &Call) -> BugAnnotation {
        BugAnnotation::Method(self.method.class.called_method(call.named, call.is_static))
    }

    fn invoked_on(&self, call: &Call, value: ValueNumber) -> Option<BugAnnotation> {
        let roles = (LocalVariableAnnotation::INVOKED_ON_ROLE, FieldAnnotation::INVOKED_ON_ROLE);
        self.source(call, value, roles)
    }

    fn passed(&self, call: &Call, value: ValueNumber) -> Option<BugAnnotation> {
        let roles = (LocalVariableAnnotation::ARGUMENT_ROLE, FieldAnnotation::ARGUMENT_ROLE);
        self.source(call, value, roles)
    }

    /// With the roles for a local variable and for a field.
    fn source(
        &self,
        call: &Call,
        value: ValueNumber,
        roles: (&'static str, &'static str),
    ) -> Option<BugAnnotation> {
        let cfg = &self.analyses.cfg;
        let mut found = self.method.annotation_of_value(cfg, call.at, value, &call.numbers)?;
        match &mut found {
            BugAnnotation::LocalVariable(local) => local.role = roles.0,
            BugAnnotation::Field(field) => field.role = roles.1,
            _ => {}
        }
        Some(found)
    }
}

/// The original knows this without the library.
fn is_multiset_of_collections(class: &str, check: &Check) -> bool {
    class == "com/google/common/collect/Multiset" && check.container == "java/util/Collection"
}

fn are_equal(a: &[Type], b: &[Type]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.java_equals(b))
}

/// `createClassOrObjectDescriptorFromSignature`
fn class_or_object(kind: &Type) -> String {
    match kind {
        Type::Array(..) => Type::object().descriptor(),
        _ => kind.descriptor(),
    }
}
