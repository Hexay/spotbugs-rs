use std::collections::HashSet;
use std::rc::Rc;

use super::SerializableIdiom;
use crate::analysis::{MemberId, MissingClass};
use crate::bugs::{BugInstance, BugReporter, TypeAnnotation, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::detect::deep_subtypes::DeepSubtypes;
use crate::detect::method_context::MethodContext;
use crate::java::JavaHashMap;
use crate::stack::{At, Item};
use crate::types::Type;

const READ_EXTERNAL: &str = "readExternal";

/// What `readExternal` methods do. The original never forgets it, not even between classes.
#[derive(Default)]
pub struct ExternalReads {
    /// The fields that branches depend on; `None` for other values.
    checked: HashSet<Option<Rc<MemberId>>>,
    branch_target: i32,
    has_exit_in_branch: bool,
    has_exit: bool,
    overwrites: JavaHashMap<Rc<MemberId>, BugInstance>,
}

impl ExternalReads {
    fn visit(&mut self, at: &At, top: impl FnOnce() -> Option<Rc<MemberId>>) {
        match at.opcode() {
            op::IFEQ | op::IFNE | op::IFNULL | op::IFNONNULL => {
                self.checked.insert(top());
                self.branch_target = at.branch_target().unwrap_or(self.branch_target);
            }
            op::ATHROW | op::IRETURN..=op::RETURN => {
                self.has_exit = true;
                self.has_exit_in_branch |= at.pc() < self.branch_target;
            }
            _ => {}
        }
    }

    fn add_store(
        &mut self,
        field: Rc<MemberId>,
        pc: i32,
        bug: BugInstance,
        bugs: &mut BugReporter,
    ) {
        if !self.checked.contains(&Some(field.clone())) {
            self.overwrites.insert(field, bug.clone());
        } else if pc < self.branch_target {
            self.overwrites.clear();
        }
        if self.checked.is_empty() || self.has_exit {
            bugs.report(bug);
        }
    }

    /// Reports the stores unless one of the checked fields is among them.
    pub fn finish_class(&self, bugs: &mut BugReporter) {
        let is_stored = |field: &Option<Rc<MemberId>>| {
            field.as_ref().is_some_and(|field| self.overwrites.contains_key(field))
        };
        if !self.checked.is_empty() && !self.checked.iter().any(is_stored) {
            self.overwrites.iter().for_each(|(_, bug)| bugs.report(bug.clone()));
        }
    }
}

/// `visit(Code)`
pub fn visit(
    state: &mut SerializableIdiom,
    method: &MethodContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    let reads_externally = method.method.name == READ_EXTERNAL;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        if reads_externally {
            let top = || scan.stack.item(0).borrow().field().cloned().map(Rc::new);
            state.external_reads.visit(&at, top);
        }
        if at.opcode() != op::PUTFIELD {
            continue;
        }
        let Ok(Some(field)) = at.found_field().map(|found| found.map(|f| f.id)) else { continue };
        if field.class == method.class.class.name {
            let stored = scan.stack.item(0);
            visit_store(state, method, &at, field, &stored.borrow(), bugs);
        }
    }
    Ok(())
}

fn visit_store(
    state: &mut SerializableIdiom,
    method: &MethodContext,
    at: &At,
    field: Rc<MemberId>,
    stored: &Item,
    bugs: &mut BugReporter,
) {
    let is_constructor = method.method.name == "<init>";
    let transient = state.transient_fields.get_mut(&field);
    if is_default_value(stored) {
        if let Some(transient) = transient.filter(|_| is_constructor) {
            transient.is_set_to_default = true;
        }
        return;
    }
    if let Some(transient) = transient {
        if is_constructor {
            transient.is_set_in_constructor = true;
        } else {
            transient.updates += 1;
        }
    } else if let Some(suspicious) = state.suspicious_fields.get(&field.name) {
        if stored.signature.len() == 1 || stored.signature.starts_with('[') {
            return;
        }
        let bug = check_stored_type(state, method, at, suspicious, stored);
        state.field_warnings.extend(bug.ok().flatten());
    }
    if method.method.name == READ_EXTERNAL && !state.external_reads.has_exit_in_branch {
        let class = method.class;
        let kind = "SE_PREVENT_EXT_OBJ_OVERWRITE";
        let mut bug = class.bug_in_method(kind, LOW_PRIORITY, method.method);
        bug.annotations.push(class.known_field(&field));
        method.add_line(at.instruction.pc, &mut bug);
        state.external_reads.add_store(field, at.pc(), bug, bugs);
    }
}

fn is_default_value(item: &Item) -> bool {
    let is_zero = || item.constant.as_ref().is_some_and(|c| c.number_as_int() == Some(0));
    item.is_null || !item.signature.starts_with('[') && is_zero()
}

fn check_stored_type(
    state: &SerializableIdiom,
    method: &MethodContext,
    at: &At,
    field: &MemberId,
    stored: &Item,
) -> std::result::Result<Option<BugInstance>, MissingClass> {
    let class = method.class;
    let name = stored.signature.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
    let stored_class = class.shared.classes.get(name.ok_or_else(MissingClass::unnamed)?)?;
    let likelihood = DeepSubtypes::new(class.shared).is_class_serializable(&stored_class)?;
    if likelihood > 0.2 || field.descriptor == *stored.signature {
        return Ok(None);
    }
    let bias = if method.method.name == "<init>" { 0.0 } else { 1.0 };
    let mut bug = class.bug("SE_BAD_FIELD_STORE", state.facts.priority(likelihood, bias));
    bug.annotations.extend([
        class.known_field(field),
        class.described_type(&Type::of_class(&stored_class.name), TypeAnnotation::FOUND_ROLE),
    ]);
    method.add_line(at.instruction.pc, &mut bug);
    Ok(Some(bug))
}
