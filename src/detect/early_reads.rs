//! Port of `ReadOfInstanceFieldInMethodInvokedByConstructorInSuperclass`: reads of fields that have
//! no value yet, because a superclass calls the method while the object is created.

use std::collections::HashSet;

use super::context::{is_synthetic, ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::{MemberId, ProgramPoint};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, MethodAnnotation, SourceLine, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::stack::At;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code().filter(|m| m.method.access & ACC_STATIC == 0) {
        Reads { method: &method, initialized: HashSet::new(), null_checked: HashSet::new() }
            .run(bugs)?;
    }
    Ok(())
}

struct Reads<'m, 'a> {
    method: &'m MethodContext<'a>,
    initialized: HashSet<MemberId>,
    null_checked: HashSet<MemberId>,
}

impl Reads<'_, '_> {
    fn run(mut self, bugs: &mut BugReporter) -> Result<()> {
        let mut found = BugAccumulator::default();
        let mut scan = self.method.stack_scan();
        while let Some(at) = scan.next()? {
            let is_own = |offset| scan.stack.item(offset).borrow().register == 0;
            match at.opcode() {
                op::PUTFIELD if is_own(1) => {
                    if let Ok(Some(field)) = at.found_field() {
                        self.initialized.insert((*field.id).clone());
                    }
                }
                op::GETFIELD if is_own(0) => self.check(&at, &mut found, bugs)?,
                _ => {}
            }
        }
        found.report(bugs);
        Ok(())
    }

    fn check(
        &mut self,
        at: &At,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let class = self.method.class;
        let Ok(Some(field)) = at.found_field() else { return Ok(()) };
        let id = &*field.id;
        let declaration = id.find_in(&class.class.fields);
        if id.class != class.class.name
            || declaration.is_some_and(is_synthetic)
            || id.name.starts_with("this$")
            || self.initialized.contains(id)
        {
            return Ok(());
        }
        let calls = class.shared.stack.fields.constructor_calls.borrow();
        let superclass = class.class.superclass.as_deref().unwrap_or_default();
        let Some(calls) = calls.upcalls(superclass, &id_of(class, self.method.method)) else {
            return Ok(());
        };
        let uses = class.shared.field_uses.borrow();
        if !uses.written_in_constructor.contains(id) {
            return Ok(());
        }
        let is_written_later = uses.written_in_initialization.contains(id)
            || uses.written_outside_initialization.contains(id);
        let mut priority =
            if !field.is_final() && is_written_later { NORMAL_PRIORITY } else { HIGH_PRIORITY };
        let next = self.method.opcode_after(&at.instruction);
        let is_tested =
            matches!(next, Some(op::IFNULL | op::IFNONNULL | op::IFEQ | op::IFNE));
        if is_tested || self.null_checked.contains(id) {
            priority += 1;
            self.null_checked.insert(id.clone());
        }
        for call in calls.keys() {
            let Some((constructor, line, is_default)) = set_too_late(class, call, id)? else {
                continue;
            };
            // The original keeps this for the next constructor.
            priority += i32::from(is_default);
            let Some((method, called_at)) =
                class.shared.describe_point(call, MethodAnnotation::SUPERCLASS_CONSTRUCTOR_ROLE)
            else {
                continue;
            };
            let kind = "UR_UNINIT_READ_CALLED_FROM_SUPER_CONSTRUCTOR";
            let mut bug = self.method.bug(kind, priority);
            let line_as =
                |line, role| BugAnnotation::SourceLine(SourceLine { role, ..line });
            bug.annotations.extend([
                class.known_field(id),
                method,
                line_as(called_at, SourceLine::CALLED_FROM_SUPERCLASS_ROLE),
                class.known_method(&constructor, MethodAnnotation::CONSTRUCTOR_ROLE),
                line_as(line, SourceLine::SET_TOO_LATE_ROLE),
            ]);
            found.add(bug, self.method.accumulated_line_at(at.pc() as usize), bugs);
        }
        Ok(())
    }
}

/// Where the constructor of the class that calls the one in the superclass sets the field, and
/// whether to its default value.
fn set_too_late(
    class: &ClassContext,
    call: &ProgramPoint,
    field: &MemberId,
) -> Result<Option<(MemberId, SourceLine, bool)>> {
    let calls = class.shared.stack.fields.constructor_calls.borrow();
    let wanted = Some(&*call.method).filter(|called| called.descriptor != "()V");
    let mut constructors = class.class.methods.iter().filter(|method| method.name == "<init>");
    let constructor =
        constructors.find(|method| calls.super_call(&id_of(class, method)) == wanted);
    let Some(method) = constructor.and_then(|method| class.method_with_code(method)) else {
        return Ok(None);
    };
    // The original visits the whole method.
    let mut first = None;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let is_match = at.opcode() == op::PUTFIELD
            && at.found_field().is_ok_and(|found| found.is_some_and(|found| *found.id == *field))
            && scan.stack.item(1).borrow().register == 0;
        if is_match && first.is_none() {
            let value = scan.stack.item(0);
            let value = value.borrow();
            let is_default = value.is_null || value.has_int_constant(0);
            first = Some((method.source_line_at(at.pc() as usize), is_default));
        }
    }
    Ok(first.map(|(line, is_default)| (id_of(class, method.method), line, is_default)))
}

fn id_of(class: &ClassContext, method: &Member) -> MemberId {
    let Member { name, descriptor, access, .. } = method;
    let method = MemberRef { class: &class.class.name, name, descriptor };
    MemberId::declared(method, access & ACC_STATIC != 0)
}
