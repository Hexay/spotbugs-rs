//! Port of `MethodReturnCheck`: calls whose result is ignored although it matters, and methods
//! that do nothing.

use std::rc::Rc;

use super::check_return::CheckReturn;
use super::context::{ClassContext, ACC_PRIVATE, ACC_PUBLIC};
use super::method_context::MethodContext;
use crate::analysis::{MemberId, MethodEffect};
use crate::bugs::{
    BugAccumulator, BugInstance, BugReporter, MethodAnnotation, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::descriptor::{argument_count, return_type};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{At, Constant, Item, OpcodeStack};

const THROWABLE: &str = "java/lang/Throwable";

const MOCKITO: [&str; 6] =
    ["doAnswer", "doCallRealMethod", "doNothing", "doReturn", "doThrow", "verify"];
const BDD_MOCKITO: [&str; 6] =
    ["then", "willThrow", "willReturn", "willDoNothing", "willCallRealMethod", "willAnswer"];

/// Lasts from one method to the next.
#[derive(Default)]
pub struct State {
    /// The call that the last instruction made, if it was one.
    last_call: Option<Call>,
    follows_new: bool,
    saw_mockito: bool,
}

struct Call {
    method: Rc<MemberId>,
    pc: usize,
}

struct Check<'a> {
    method: &'a MethodContext<'a>,
    found: BugAccumulator,
    saw_excluded_call: bool,
}

pub fn visit(state: &mut State, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let found = BugAccumulator::default();
        let mut check = Check { method: &method, found, saw_excluded_call: false };
        let mut scan = method.stack_scan();
        let mut last_pc = 0;
        while let Some(at) = scan.next_instruction()? {
            last_pc = at.instruction.pc;
            if !scan.stack.is_top() {
                check.visit_instruction(state, &at, &scan.stack, bugs)?;
            }
        }
        check.report_useless_method(last_pc, bugs);
        check.found.report(bugs);
    }
    Ok(())
}

impl Check<'_> {
    fn visit_instruction(
        &mut self,
        state: &mut State,
        at: &At,
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let opcode = at.opcode();
        if matches!(opcode, op::IF_ICMPEQ | op::IF_ICMPNE) {
            self.check_comparison(at, &stack.item(1).borrow(), &stack.item(0).borrow(), bugs);
        }
        let call = match at.instruction.is_call() {
            true => at.called_method().ok().map(|method| Call { method, pc: at.instruction.pc }),
            false => None,
        };
        if let Some(call) = &call {
            if opcode == op::INVOKESPECIAL && self.drops_new_object(at, stack)? {
                self.ignore_result(call, at.pc(), bugs);
                state.last_call = None;
                state.follows_new = false;
                return Ok(());
            }
        }
        let last_call = state.last_call.take();
        match (last_call, call) {
            (Some(last), None) if matches!(opcode, op::POP | op::POP2) => {
                // The result of a stubbing call only matters at a second `pop`.
                if std::mem::take(&mut state.saw_mockito) {
                    state.last_call = Some(last);
                } else {
                    self.ignore_result(&last, at.pc(), bugs);
                }
            }
            (_, Some(call)) => {
                state.saw_mockito |= is_stubbing(&call.method);
                if opcode == op::INVOKESPECIAL && state.follows_new && !state.saw_mockito {
                    self.check_new_object(at, stack, &call.method, bugs)?;
                }
                state.last_call = Some(call);
            }
            _ => {}
        }
        state.follows_new = opcode == op::NEW;
        Ok(())
    }

    fn check_comparison(&mut self, at: &At, left: &Item, right: &Item, bugs: &mut BugReporter) {
        for (compared, value) in [(left, right), (right, left)] {
            let Some(method) = compared.returned_by() else { continue };
            if self.is_unspecified_result(method, value) {
                let kind = "RV_CHECK_COMPARETO_FOR_SPECIFIC_RETURN_VALUE";
                let mut bug = self.bug_for(kind, NORMAL_PRIORITY, method);
                bug.annotations.extend(self.method.value_source(value, at.instruction.pc));
                self.found.add(bug, self.method.accumulated_line_at(at.instruction.pc), bugs);
                return;
            }
        }
    }

    /// `badUseOfCompareResult`
    fn is_unspecified_result(&self, method: &MemberId, value: &Item) -> bool {
        let is_static = method.is_static || !method.is_resolved;
        let is_virtual = !method.is_static || !method.is_resolved;
        let (name, descriptor) = (method.name.as_str(), method.descriptor.as_str());
        name.starts_with("compare")
            && matches!(value.constant, Some(Constant::Int(constant)) if constant != 0)
            && (!method.is_resolved || self.access(method) & ACC_PUBLIC != 0)
            && (is_static
                && name == "compare"
                && method.class.starts_with("com/google/common/primitives/")
                || is_virtual
                    && (name == "compareTo" && descriptor == "(Ljava/lang/Object;)I"
                        || name == "compare"
                            && descriptor == "(Ljava/lang/Object;Ljava/lang/Object;)I"))
    }

    /// Whether a constructor runs for an object that is nowhere else on the stack.
    fn drops_new_object(&self, at: &At, stack: &OpcodeStack) -> Result<bool> {
        let called = self.method.member(&at.instruction)?;
        if called.name != "<init>" {
            return Ok(false);
        }
        let depth = argument_count(called.descriptor);
        let object = stack.item(depth);
        let object = object.borrow();
        let is_new = object.is_newly_allocated()
            && (self.method.method.name != "<init>" || object.register != 0);
        let is_copy = |depth: usize| {
            let item = stack.item(depth);
            let item = item.borrow();
            item.is_newly_allocated() && item.signature == object.signature
        };
        Ok(is_new && !(depth + 1..stack.depth()).any(is_copy))
    }

    fn check_new_object(
        &mut self,
        at: &At,
        stack: &OpcodeStack,
        called: &Rc<MemberId>,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let kind = self.annotation(called).filter(|kind| *kind != CheckReturn::Ignore);
        let Some(kind) = kind else { return Ok(()) };
        let priority = kind.priority() + i32::from(self.is_doubtful(called));
        let mut bug = self.method.bug(kind.pattern(), priority);
        bug.annotations.push(self.method.called_method(at, stack)?);
        self.found.add(bug, self.method.accumulated_line_at(at.instruction.pc), bugs);
        Ok(())
    }

    /// `sawMethodCallWithIgnoredReturnValue`
    fn ignore_result(&mut self, call: &Call, pc: i32, bugs: &mut BugReporter) {
        let called = &call.method;
        let shared = self.method.class.shared;
        let try_block_size = self.method.any_try_block_size(pc).unwrap_or(usize::MAX);
        let mut kind = self.annotation(called);
        if kind.is_none() {
            let effect = shared.effects.of(called);
            self.saw_excluded_call |=
                matches!(effect, MethodEffect::NoneExcluded | MethodEffect::InitializesClass);
            if effect == MethodEffect::None {
                let priority = match self.returns_same_kind(called) {
                    true => HIGH_PRIORITY,
                    false => NORMAL_PRIORITY,
                } + i32::from(try_block_size <= 2);
                self.report_call("RV_RETURN_VALUE_IGNORED_NO_SIDE_EFFECT", priority, call, bugs);
            } else {
                let id = MemberId { is_resolved: true, ..(**called).clone() };
                kind = shared.mistaken_functions.contains(&id).then_some(CheckReturn::Inferred);
            }
        }
        let is_throwable = |class: &str| shared.classes.is_subtype(class, THROWABLE);
        if let Some(kind) = kind.filter(|kind| kind.priority() <= LOW_PRIORITY) {
            let priority = kind.priority()
                + match try_block_size {
                    0 | 1 => 2,
                    2 => 1,
                    _ => 0,
                }
                + i32::from(self.is_doubtful(called))
                + i32::from(self.access(called) & ACC_PRIVATE != 0)
                + i32::from(called.name == "clone" || called.name.starts_with("get"));
            let pattern = match called.name == "<init>" && is_throwable(&called.class) {
                true => "RV_EXCEPTION_NOT_THROWN",
                false => kind.pattern(),
            };
            self.report_call(pattern, priority, call, bugs);
        } else if called.is_static
            && class_of(return_type(&called.descriptor)) == Some(&called.class)
            && is_throwable(&called.class)
        {
            self.report_call("RV_EXCEPTION_NOT_THROWN", HIGH_PRIORITY, call, bugs);
        }
    }

    /// Whether the result would do as that of the method itself.
    fn returns_same_kind(&self, called: &MemberId) -> bool {
        let own = return_type(&self.method.method.descriptor);
        let returned = return_type(&called.descriptor);
        if returned == own && !matches!(returned, "Z" | "V") {
            return true;
        }
        let returned = match called.name.as_str() {
            "<init>" => Some(called.class.as_str()),
            _ => class_of(returned),
        };
        let classes = &self.method.class.shared.classes;
        returned.zip(class_of(own)).is_some_and(|(class, own)| classes.is_subtype(class, own))
    }

    fn report_useless_method(&mut self, last_pc: usize, bugs: &mut BugReporter) {
        let MethodContext { class, method, code } = *self.method;
        let id = MemberRef {
            class: &class.class.name,
            name: &method.name,
            descriptor: &method.descriptor,
        };
        let id = MemberId::declared(id, method.access & super::context::ACC_STATIC != 0);
        let is_useless = class.shared.effects.of(&id) == MethodEffect::Useless;
        if self.found.has_last() || self.saw_excluded_call || !is_useless {
            return;
        }
        let priority = match code.bytecode.len() {
            41.. => HIGH_PRIORITY,
            16.. => NORMAL_PRIORITY,
            _ => LOW_PRIORITY,
        };
        let bug = class.bug_in_method("UC_USELESS_VOID_METHOD", priority, method);
        self.found.add(bug, self.method.accumulated_line_at(last_pc), bugs);
    }

    fn report_call(&mut self, kind: &str, priority: i32, call: &Call, bugs: &mut BugReporter) {
        let bug = self.bug_for(kind, priority, &call.method);
        self.found.add(bug, self.method.source_line_at(call.pc), bugs);
    }

    fn bug_for(&self, kind: &str, priority: i32, called: &MemberId) -> BugInstance {
        let mut bug = self.method.bug(kind, priority);
        let role = MethodAnnotation::CALLED_ROLE;
        bug.annotations.push(self.method.class.known_method(called, role));
        bug
    }

    fn annotation(&self, called: &Rc<MemberId>) -> Option<CheckReturn> {
        let shared = self.method.class.shared;
        shared.check_returns.of(called, &shared.classes, &shared.stack.members)
    }

    /// Whether the annotation is not on the method itself, nor does it return its own class.
    fn is_doubtful(&self, called: &MemberId) -> bool {
        !self.method.class.shared.check_returns.is_direct(called)
            && !called.descriptor.ends_with(&format!("{};", called.class))
    }

    fn access(&self, method: &MemberId) -> u16 {
        self.method.class.shared.knowledge().nullness().access(method)
    }
}

/// Whether a call only prepares the next one, whose result does not matter then.
fn is_stubbing(method: &MemberId) -> bool {
    let name = method.name.as_str();
    method.is_static
        && match method.class.as_str() {
            "org/mockito/Mockito" => MOCKITO.contains(&name),
            "org/mockito/BDDMockito" => BDD_MOCKITO.contains(&name),
            _ => false,
        }
}

/// `ClassName.fromFieldSignature`
fn class_of(descriptor: &str) -> Option<&str> {
    descriptor.strip_prefix('L')?.strip_suffix(';')
}
