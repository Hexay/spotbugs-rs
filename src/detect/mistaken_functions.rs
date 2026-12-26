//! Port of `FunctionsThatMightBeMistakenForProcedures`: methods that return a changed copy of their
//! object. It only reports with a system property.

use std::collections::HashSet;

use super::context::{is_synthetic, ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::{methods_in_call_order, MemberId};
use crate::bugs::{BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::descriptor::{argument_count, argument_types, return_type};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{At, Item, OpcodeStack};
use crate::types::Type;

/// What is known about the methods of one class.
#[derive(Default)]
struct ClassFacts {
    is_inner_class: bool,
    has_mutable_fields: bool,
    /// `okToIgnore`
    ignorable: HashSet<MemberId>,
    /// `doNotIgnore`
    important: HashSet<MemberId>,
    /// `doNotIgnoreHigh`
    very_important: HashSet<MemberId>,
}

/// How often a method returns what, and changes its object.
#[derive(Default)]
struct Counts {
    returns_self: i32,
    returns_other: i32,
    returns_new: i32,
    returns_unknown: i32,
    updates: i32,
}

pub fn visit(
    found: &mut HashSet<MemberId>,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    let fields = &class.class.fields;
    let mut facts = ClassFacts {
        is_inner_class: fields.iter().any(|field| field.name == "this$0"),
        has_mutable_fields: fields
            .iter()
            .any(|field| field.access & (ACC_FINAL | ACC_STATIC) == 0 && !is_synthetic(field)),
        ..ClassFacts::default()
    };
    for member in methods_in_call_order(class.class)? {
        if let Some(code) = member.code() {
            facts.visit_method(&MethodContext { class, method: member, code }, found)?;
        }
    }
    Ok(())
}

impl ClassFacts {
    fn visit_method(
        &mut self,
        method: &MethodContext,
        found: &mut HashSet<MemberId>,
    ) -> Result<()> {
        // Prepares what later detectors know about jumps, even if the method is of no interest.
        let mut scan = method.stack_scan();
        let class = method.class.class.name.as_str();
        let descriptor = method.method.descriptor.as_str();
        let is_own_type = |kind: &str| {
            kind.strip_prefix('L').and_then(|name| name.strip_suffix(';')) == Some(class)
        };
        if !is_own_type(return_type(descriptor)) {
            return Ok(());
        }
        let mut counts = Counts::default();
        while let Some(at) = scan.next()? {
            self.count(method, &at, &scan.stack, &mut counts)?;
        }
        let is_static = method.method.access & ACC_STATIC != 0;
        let id = MemberRef { class, name: &method.method.name, descriptor };
        let id = MemberId::declared(id, is_static);
        if counts.returns_self > 0 && counts.returns_other == 0
            || argument_types(descriptor).any(is_own_type)
            || returns_generic_type(method)
        {
            self.ignorable.insert(id);
        } else if let Some(priority) = counts.priority() {
            if priority <= HIGH_PRIORITY {
                self.very_important.insert(id.clone());
            }
            if priority <= NORMAL_PRIORITY {
                self.important.insert(id.clone());
                if !is_static {
                    found.insert(id);
                }
            }
        }
        Ok(())
    }

    fn count(
        &self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        counts: &mut Counts,
    ) -> Result<()> {
        let is_this = |item: &Item| item.is_initial_parameter && item.register == 0;
        match at.opcode() {
            op::INVOKEVIRTUAL | op::INVOKESPECIAL
                if method.method.access & ACC_STATIC == 0 && self.has_mutable_fields =>
            {
                let called = method.member(&at.instruction)?;
                let has_effect = called.name.starts_with("set")
                    || called.name.starts_with("update")
                    || called.descriptor.ends_with(")V");
                let receiver = stack.item(argument_count(called.descriptor));
                counts.updates += i32::from(has_effect && is_this(&receiver.borrow()));
            }
            op::PUTFIELD => counts.updates += i32::from(is_this(&stack.item(1).borrow())),
            op::ARETURN => self.count_return(method, &stack.item(0).borrow(), counts),
            _ => {}
        }
        Ok(())
    }

    fn count_return(&self, method: &MethodContext, returned: &Item, counts: &mut Counts) {
        if returned.is_null {
            return;
        }
        let source = returned.returned_by().filter(|_| !returned.is_initial_parameter);
        let Some(source) = source.filter(|source| !self.ignorable.contains(*source)) else {
            counts.returns_self += 1;
            return;
        };
        if source.name == "<init>" {
            let allowed = usize::from(self.is_inner_class);
            if argument_count(&source.descriptor) <= allowed {
                counts.returns_self += 1;
            } else {
                counts.returns_other += 1;
                counts.returns_new += 1;
            }
            return;
        }
        let class = method.class;
        let is_abstract = || class.shared.knowledge().nullness().access(source) & ACC_ABSTRACT != 0;
        if source.class != class.class.name && is_abstract() {
            counts.returns_unknown += 1;
        } else if self.very_important.contains(source) {
            counts.returns_other += 1;
            counts.returns_new += i32::from(self.important.contains(source));
        } else if self.important.contains(source) {
            counts.returns_other += 1;
        } else {
            counts.returns_unknown += 1;
        }
    }
}

impl Counts {
    /// Nothing for methods whose result may be ignored.
    fn priority(&self) -> Option<i32> {
        let Self { returns_self, returns_other, returns_new, returns_unknown, updates } = *self;
        if returns_other == 0
            || returns_other < returns_self
            || returns_new == 0
            || returns_new < returns_other - 1
        {
            return None;
        }
        if updates > 0 {
            return Some(LOW_PRIORITY);
        }
        let doubts = i32::from(returns_self > 0) + i32::from(returns_unknown > 0);
        Some((HIGH_PRIORITY + doubts).min(NORMAL_PRIORITY))
    }
}

/// Whether the source has type parameters or a type variable as the return type.
fn returns_generic_type(method: &MethodContext) -> bool {
    let signature = method.method.source_signature();
    let returned = signature.and_then(|signature| signature.split_once(')')).map(|(_, kind)| {
        kind.split_once('^').map_or(kind, |(kind, _)| kind)
    });
    matches!(returned.map(Type::from_generic), Some(Ok(Some(Type::Generic(_)))))
}
