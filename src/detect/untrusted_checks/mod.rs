//! Port of `FindPotentialSecurityCheckBasedOnUntrustedSource`: a method of a parameter is called
//! first as a check and then again in `doPrivileged`, where it may behave differently.

mod records;

use super::context::{ClassContext, ACC_FINAL, ACC_PUBLIC};
use super::lambdas::{bootstrap_index, bootstrap_target};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, ClassAnnotation, MethodAnnotation,
    SourceLine, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::stack::{argument_types, At, Item, OpcodeStack};
use records::{Lambda, OutsideCall, PrivilegedLambda};
pub use records::Records;

/// Names of the variables that the last instructions loaded.
type LoadedNames = Vec<Option<String>>;

pub fn visit(records: &mut Records, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_a = |supertype| class.shared.classes.is_subtype(&class.class.name, supertype);
    let is_action =
        is_a("java/security/PrivilegedAction") || is_a("java/security/PrivilegedExceptionAction");
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let Member { name, descriptor, access, .. } = method.method;
        let visitor = MethodVisitor {
            method: &method,
            id: method_id(class, method.method),
            is_privileged_run: is_action && name == "run" && descriptor.starts_with("()"),
            is_public: class.class.access & access & ACC_PUBLIC != 0,
        };
        let is_privileged = visitor.is_privileged_run
            || records.privileged_lambda(name, descriptor).is_some();
        if is_privileged || visitor.is_public {
            visitor.visit(records, &mut found, bugs)?;
        }
    }
    found.report(bugs);
    Ok(())
}

struct MethodVisitor<'a> {
    method: &'a MethodContext<'a>,
    id: MemberId,
    is_privileged_run: bool,
    is_public: bool,
}

impl MethodVisitor<'_> {
    fn visit(
        &self,
        records: &mut Records,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let mut names = LoadedNames::new();
        let mut lambda: Option<Lambda> = None;
        let mut scan = self.method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            if !scan.stack.is_top() {
                lambda = self.created_lambda(&at, &scan.stack, &mut names);
                if let Some(bug) = self.visit_call(records, &at, &scan.stack, &names) {
                    found.add(bug, self.method.accumulated_line_at(at.instruction.pc), bugs);
                }
            }
            scan.finish_instruction();
            if let Some(lambda) = lambda.as_ref().filter(|_| scan.stack.depth() > 0) {
                records.add_lambda(scan.stack.item(0), lambda.clone());
            } else {
                if !matches!(at.opcode(), op::ALOAD | op::ALOAD_0..=op::ALOAD_3) {
                    names.clear();
                }
                names.push(self.loaded_name(&at));
            }
        }
        Ok(())
    }

    fn created_lambda(
        &self,
        at: &At,
        stack: &OpcodeStack,
        names: &mut LoadedNames,
    ) -> Option<Lambda> {
        if at.opcode() != op::INVOKEDYNAMIC {
            return None;
        }
        let class = self.method.class.class;
        let body = bootstrap_target(class, bootstrap_index(class, at.instruction.index())?)?;
        let mut arguments = vec![None; stack.depth()];
        for (i, argument) in arguments.iter_mut().enumerate() {
            // The original takes names away while it counts them.
            if i >= names.len() {
                break;
            }
            let item = stack.item(i);
            if is_parameter(&item.borrow()) {
                *argument = names.pop().flatten();
            }
        }
        Some(Lambda { body: (body.name.clone(), body.descriptor.clone()), arguments })
    }

    fn visit_call(
        &self,
        records: &mut Records,
        at: &At,
        stack: &OpcodeStack,
        names: &LoadedNames,
    ) -> Option<BugInstance> {
        let class = self.method.class;
        let called = match at.opcode() {
            op::INVOKEVIRTUAL | op::INVOKESTATIC => at.found_method().ok()??,
            _ => return None,
        };
        let line = || self.method.source_line_at(at.instruction.pc);
        if at.opcode() == op::INVOKESTATIC {
            return (called.id.name == "doPrivileged")
                .then(|| self.visit_privileged_call(records, stack, line()))
                .flatten();
        }
        let named = class.shared.classes.get(at.member().ok()?.class).ok()?;
        let is_final = (named.source_access() | called.member().access) & ACC_FINAL != 0;
        // The original looks at the last argument instead of the object.
        let object = stack.item(0);
        let object = object.borrow();
        if called.id.descriptor.ends_with('V') || is_final || !object.is_initial_parameter {
            return None;
        }
        if self.is_privileged_run {
            if let Some(field) = object.field().filter(|field| field.name.starts_with("val$")) {
                let class = class.class.name.clone();
                records.add_inside_call(called.id, class, field.name.clone(), line());
            }
            return None;
        }
        let Member { name, descriptor, .. } = self.method.method;
        if let Some(lambda) = records.privileged_lambda(name, descriptor) {
            // TODO: the original fails if there is one argument less than the register.
            let register = usize::try_from(object.register).ok()?;
            let argument = lambda.arguments.get(register)?.as_ref()?;
            let outside = records.outside_call(&lambda.caller, &called.id, argument)?;
            return Some(self.describe_lambda(lambda, outside, line()));
        }
        let is_public = class.class.source_access() & self.method.method.access & ACC_PUBLIC != 0;
        if let (true, None, Some(Some(name))) = (is_public, object.field(), names.last()) {
            let class = named.name.clone();
            let call = OutsideCall { class, called: called.id, name: name.clone(), line: line() };
            records.add_outside_call(&self.id, call);
        }
        None
    }

    fn visit_privileged_call(
        &self,
        records: &mut Records,
        stack: &OpcodeStack,
        line: SourceLine,
    ) -> Option<BugInstance> {
        let action = stack.item(0);
        let action = action.borrow();
        let class = action.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        let classes = &self.method.class.shared.classes;
        if let Some((outside, inside)) =
            class.and_then(|class| records.call_pair(&self.id, class, classes))
        {
            let mut bug =
                self.method.bug("USC_POTENTIAL_SECURITY_CHECK_BASED_ON_UNTRUSTED_SOURCE", NORMAL_PRIORITY);
            bug.annotations.push(BugAnnotation::SourceLine(line));
            self.add_calls(&mut bug, outside, inside.clone());
            return Some(bug);
        }
        if let Some(Lambda { body, arguments }) = records.lambda(&action) {
            let caller = self.id.clone();
            records.add_privileged_lambda(body, PrivilegedLambda { caller, line, arguments });
        }
        None
    }

    fn describe_lambda(
        &self,
        lambda: &PrivilegedLambda,
        outside: &OutsideCall,
        line: SourceLine,
    ) -> BugInstance {
        let class = self.method.class;
        let kind = "USC_POTENTIAL_SECURITY_CHECK_BASED_ON_UNTRUSTED_SOURCE";
        let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
        bug.annotations.extend([
            class.described_class(&lambda.caller.class, ClassAnnotation::DEFAULT_ROLE),
            class.known_method(&lambda.caller, MethodAnnotation::DEFAULT_ROLE),
            BugAnnotation::SourceLine(lambda.line.clone()),
        ]);
        self.add_calls(&mut bug, outside, line);
        bug
    }

    fn add_calls(&self, bug: &mut BugInstance, outside: &OutsideCall, inside: SourceLine) {
        let class = self.method.class;
        let MemberId { name, descriptor, is_static, .. } = &outside.called;
        let called = MemberRef { class: &outside.class, name, descriptor };
        bug.annotations.extend([
            class.described_class(&outside.class, ClassAnnotation::DEFAULT_ROLE),
            BugAnnotation::Method(class.called_method(called, *is_static)),
            BugAnnotation::SourceLine(outside.line.clone()),
            BugAnnotation::SourceLine(inside),
        ]);
    }

    fn loaded_name(&self, at: &At) -> Option<String> {
        let register = match at.opcode() {
            op::ALOAD | op::ALOAD_1..=op::ALOAD_3 => at.register().ok()?,
            _ => return None,
        };
        let parameters = argument_types(&self.method.method.descriptor).count();
        let name = self.method.variable_name(register, at.pc());
        name.filter(|_| register <= parameters as i32).map(str::to_owned)
    }
}

fn method_id(class: &ClassContext, method: &Member) -> MemberId {
    const STATIC: u16 = super::context::ACC_STATIC;
    let Member { name, descriptor, access, .. } = method;
    let method = MemberRef { class: &class.class.name, name, descriptor };
    MemberId::declared(method, access & STATIC != 0)
}

fn is_parameter(item: &Item) -> bool {
    item.is_initial_parameter && item.field().is_none()
}
