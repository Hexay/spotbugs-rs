//! Port of `OverridingEqualsNotSymmetrical`: `equals` methods that are not symmetric, compare
//! classes in a strange way or always return the same.

use std::collections::BTreeMap;

use super::class_constants::class_constant_bug;
use super::EQUALS;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, MethodAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::detect::context::{
    ClassContext, Shared, ACC_ABSTRACT, ACC_FINAL, ACC_PUBLIC, ACC_STATIC,
};
use crate::detect::method_context::MethodContext;
use crate::stack::{At, Constant, Item, OpcodeStack};

const EQUALS_BUILDERS: [&str; 2] = [
    "org/apache/commons/lang/builder/EqualsBuilder",
    "org/apache/commons/lang3/builder/EqualsBuilder",
];

/// The classes with an `INSTANCE_OF_EQUALS`, and their superclasses.
pub type InstanceChecks = BTreeMap<String, String>;

pub fn visit(
    instance_checks: &mut InstanceChecks,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        let member = method.method;
        if (member.name.as_str(), member.descriptor.as_str()) != EQUALS
            || member.access & (ACC_STATIC | ACC_PUBLIC) != ACC_PUBLIC
        {
            continue;
        }
        let (observed, found) = Observed::in_method(&method, bugs)?;
        let name = &class.class.name;
        if observed.is_always_false() {
            class.shared.equality.never_equal.borrow_mut().insert(name.clone());
        }
        if observed.is_unknown() {
            report_in_app(method.bug("EQ_UNUSUAL", NORMAL_PRIORITY), class, bugs);
        }
        if observed.is_instance_check() && class.class.access & ACC_ABSTRACT == 0 {
            let superclass = class.class.superclass.clone().unwrap_or_default();
            instance_checks.insert(name.clone(), superclass);
        }
        if observed.is_instance_check() || observed.is_class_check() {
            // Asking for all subtypes fixes the answer that later detectors get.
            class.shared.subtypes.all_in_order(&class.shared.classes, name);
        }
        found.report(bugs);
    }
    Ok(())
}

pub fn report(instance_checks: &mut InstanceChecks, shared: &Shared, bugs: &mut BugReporter) {
    let (name, descriptor) = EQUALS;
    for (child, parent) in &*instance_checks {
        if parent == "java/lang/Object" || !instance_checks.contains_key(parent) {
            continue;
        }
        let Ok(class) = shared.classes.get(child) else { continue };
        let class = ClassContext::new(&class, shared);
        let mut bug = class.bug("EQ_OVERRIDING_EQUALS_NOT_SYMMETRIC", NORMAL_PRIORITY);
        let equals = |class_name, role| {
            let equals = MemberRef { class: class_name, name, descriptor };
            BugAnnotation::Method(MethodAnnotation { role, ..class.called_method(equals, false) })
        };
        bug.annotations.push(equals(child, MethodAnnotation::DEFAULT_ROLE));
        bug.annotations.push(equals(parent, MethodAnnotation::OVERRIDDEN_ROLE));
        bugs.report(bug);
    }
}

/// What an `equals` method does.
#[derive(Default)]
struct Observed {
    always_true: bool,
    always_false: bool,
    /// `super.equals`
    super_equals: bool,
    supertype_check: bool,
    instance_check: bool,
    get_class: bool,
    /// Both `getClass()` and a constant, or both objects.
    class_check: bool,
    equals_calls: usize,
    /// Everything else that is typical for `equals`.
    other_idiom: bool,
    identity_check: bool,
    branch: bool,
    compares_names: bool,
}

impl Observed {
    fn in_method(method: &MethodContext, bugs: &mut BugReporter) -> Result<(Self, BugAccumulator)> {
        let is_short = matches!(method.code.bytecode.len(), 9 | 11);
        let mut this = Self { identity_check: is_short, ..Self::default() };
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            this.see(method, &at, &scan.stack, &mut found, bugs)?;
        }
        Ok((this, found))
    }

    fn is_always_false(&self) -> bool {
        self.always_false && !self.always_true
    }

    /// `INSTANCE_OF_EQUALS`, or `ABSTRACT_INSTANCE_OF` for an abstract class
    fn is_instance_check(&self) -> bool {
        self.instance_check && !self.is_decided_earlier()
    }

    /// `GETCLASS_GOOD_EQUALS`, `ABSTRACT_GETCLASS_GOOD_EQUALS` or `GETCLASS_BAD_EQUALS`
    fn is_class_check(&self) -> bool {
        self.get_class && self.class_check && !self.instance_check && !self.is_decided_earlier()
    }

    fn is_decided_earlier(&self) -> bool {
        self.always_true || self.always_false || self.super_equals || self.supertype_check
    }

    fn is_unknown(&self) -> bool {
        let is_known = self.always_true
            || self.always_false
            || self.super_equals
            || self.supertype_check
            || self.instance_check
            || self.get_class && self.class_check
            || self.equals_calls == 1
            || self.identity_check
            || self.other_idiom;
        !is_known
    }

    fn see(
        &mut self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let pc = at.instruction.pc;
        let opcode = at.opcode();
        let is_identity = matches!(opcode, op::IF_ACMPEQ | op::IF_ACMPNE);
        if pc == 2 {
            self.identity_check &= is_identity;
            self.other_idiom |= opcode == op::INVOKESTATIC
                && method.code.bytecode.len() == 6
                && matches!(at.previous, [op::ALOAD_0, op::ALOAD_1, ..] | [op::ALOAD_1, op::ALOAD_0, ..]);
        }
        self.branch |= at.instruction.is_jump();
        if opcode == op::IRETURN && !self.branch {
            self.see_constant_result(method, at, bugs);
        }
        let called = match at.instruction.is_call() {
            true => Some(method.member(&at.instruction)?),
            false => None,
        };
        let is_equals_call = called.is_some_and(|called| {
            called.name.to_lowercase().contains("equals")
                && match opcode {
                    op::INVOKESTATIC => called.descriptor.ends_with("Ljava/lang/Object;)Z"),
                    _ => called.descriptor == EQUALS.1,
                }
        });
        if is_identity || is_equals_call {
            self.check_compared_classes(method, stack, pc, found, bugs);
        }
        if is_equals_call {
            self.equals_calls += 1;
            if self.compares_names {
                let bug = method.bug_at("EQ_COMPARING_CLASS_NAMES", NORMAL_PRIORITY, pc);
                report_in_app(bug, method.class, bugs);
            }
        }
        self.compares_names = false;
        if let Some(called) = called {
            self.see_call(called, opcode, stack);
        }

        let is_argument = stack.depth() > 0 && stack.item(0).borrow().register == 1;
        if is_argument && matches!(opcode, op::INSTANCEOF | op::CHECKCAST) {
            let class = method.class.class;
            let checked = class.constants.class_name(at.instruction.index())?;
            let is_supertype = || {
                method.class.shared.classes.is_known_subtype(&class.name, checked).unwrap_or(true)
            };
            if opcode == op::CHECKCAST {
                self.other_idiom |= is_supertype();
            } else if checked == class.name {
                self.instance_check = true;
            } else {
                self.supertype_check |= is_supertype();
            }
        }
        self.other_idiom |= opcode == op::INVOKEDYNAMIC
            && method.class.class.superclass.as_deref() == Some("java/lang/Record");
        Ok(())
    }

    fn see_constant_result(&mut self, method: &MethodContext, at: &At, bugs: &mut BugReporter) {
        let kind = match at.previous[0] {
            op::ICONST_0 => {
                self.always_false = true;
                "EQ_ALWAYS_FALSE"
            }
            op::ICONST_1 => {
                self.always_true = true;
                "EQ_ALWAYS_TRUE"
            }
            _ => return,
        };
        let bug = method.bug_at(kind, HIGH_PRIORITY, at.instruction.pc);
        report_in_app(bug, method.class, bugs);
    }

    fn see_call(&mut self, called: MemberRef, opcode: u8, stack: &OpcodeStack) {
        let is_virtual = opcode == op::INVOKEVIRTUAL;
        let signature = (called.name, called.descriptor);
        self.super_equals |= opcode == op::INVOKESPECIAL && signature == EQUALS;
        self.get_class |= is_virtual && signature == ("getClass", "()Ljava/lang/Class;");
        self.other_idiom |=
            opcode != op::INVOKEINTERFACE && EQUALS_BUILDERS.contains(&called.class);
        if stack.depth() < 2 {
            return;
        }
        let [right, left] = [0, 1].map(|depth| stack.item(depth));
        let (right, left) = (right.borrow(), left.borrow());
        self.other_idiom |= (is_virtual || opcode == op::INVOKEINTERFACE)
            && called.name == "compare"
            && left.register + right.register == 1;
        self.compares_names = is_virtual
            && called.class == "java/lang/Class"
            && signature == ("getName", "()Ljava/lang/String;")
            && is_returned_by(&left, "getName")
            && is_returned_by(&right, "getClass");
    }

    /// `checkForComparingClasses`
    fn check_compared_classes(
        &mut self,
        method: &MethodContext,
        stack: &OpcodeStack,
        pc: usize,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) {
        if stack.depth() < 2 {
            return;
        }
        let [left, right] = [1, 0].map(|depth| stack.item(depth));
        let (left, right) = (left.borrow(), right.borrow());
        if [&left, &right].iter().any(|item| &*item.signature != "Ljava/lang/Class;") {
            return;
        }
        let class = method.class.class;
        let is_own = |item: &Item| {
            matches!(&item.constant, Some(Constant::String(name)) if **name == *class.name)
        };
        let [is_left_got, is_right_got] =
            [&left, &right].map(|item| is_returned_by(item, "getClass"));
        if is_left_got && is_right_got {
            self.class_check = true;
        } else if is_own(&left) && is_right_got || is_left_got && is_own(&right) {
            self.class_check = true;
            let classes = &method.class.shared.classes;
            if class.access & ACC_FINAL == 0 && classes.is_app_class(&class.name) {
                let bug = class_constant_bug(method, bugs);
                found.add(bug, method.accumulated_line_at(pc), bugs);
            }
        }
    }
}

/// Not for classes that the program only refers to.
fn report_in_app(bug: BugInstance, class: &ClassContext, bugs: &mut BugReporter) {
    if class.shared.classes.is_app_class(&class.class.name) {
        bugs.report(bug);
    }
}

fn is_returned_by(item: &Item, name: &str) -> bool {
    item.returned_by().is_some_and(|method| method.name == name)
}
