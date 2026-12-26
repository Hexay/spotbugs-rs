//! `ST_WRITE_TO_STATIC_FROM_INSTANCE_METHOD`

use std::rc::Rc;

use super::method_visit::MethodVisit;
use crate::analysis::{FoundField, MemberId, MissingClass};
use crate::bugs::{BugReporter, IGNORE_PRIORITY, LOW_PRIORITY};
use crate::dataflow;
use crate::detect::context::{is_synthetic, ACC_PRIVATE, ACC_PUBLIC};
use crate::stack::{At, OpcodeStack};

const BUNDLE_ACTIVATOR: &str = "org/osgi/framework/BundleActivator";

/// What a null check before the write tells about the old value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OldValue {
    Unknown,
    Null,
    NonNull,
}

impl MethodVisit<'_, '_> {
    pub(super) fn check_static_write(
        &mut self,
        at: &At,
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) {
        let Ok(id) = at.field() else { return };
        if id.name.starts_with("class$") {
            return;
        }
        let shared = self.method.class.shared;
        let field = shared.stack.members.field_with_access(&shared.classes, MemberId::as_ref(&id), true);
        let mut priority = LOW_PRIORITY;
        if field.is_reference() {
            match self.old_value(&field, at.pc()).unwrap_or(OldValue::Unknown) {
                OldValue::Null => return,
                OldValue::NonNull if stack.item(0).borrow().is_null => priority += 1,
                OldValue::NonNull => priority -= 1,
                OldValue::Unknown => {}
            }
        }
        priority += self.adjustment(&id);
        if self.is_bundle_callback() {
            bugs.check_class(self.adjust_for_bundle(&field, &mut priority));
        }
        let kind = "ST_WRITE_TO_STATIC_FROM_INSTANCE_METHOD";
        let mut bug = self.method.bug(kind, priority);
        bug.annotations.push(self.method.class.known_field(&id));
        let line = self.method.accumulated_line_at(at.pc() as usize);
        self.bugs.add(bug, line, bugs);
    }

    fn old_value(&self, field: &FoundField, pc: i32) -> dataflow::Result<OldValue> {
        let analyses = self.method.analyses()?;
        let numbers = analyses.value_numbers()?;
        let nullness = analyses.null_values()?;
        let numbers = numbers.at_pc(pc)?;
        let nullness = nullness.at_pc(pc)?;
        let loads = numbers.loads.static_field(field).into_iter().flatten();
        let known = loads.filter_map(|number| nullness.known_value(*number));
        let known = known.map(|value| match () {
            _ if value.is_non_null() => OldValue::NonNull,
            _ if value.is_null() => OldValue::Null,
            _ => OldValue::Unknown,
        });
        Ok(known.into_iter().find(|v| *v != OldValue::Unknown).unwrap_or(OldValue::Unknown))
    }

    fn adjustment(&self, field: &Rc<MemberId>) -> i32 {
        let class = self.method.class;
        let member = self.method.method;
        let is_public = class.class.access & member.access & ACC_PUBLIC != 0;
        let is_private = (class.class.access | member.access) & ACC_PRIVATE != 0;
        let is_synthetic_field = class.shared.classes.get(&field.class).is_ok_and(|declaring| {
            field.is_resolved && field.find_in(&declaring.fields).is_some_and(is_synthetic)
        });
        let is_generated = class.class_name.contains('$')
            || is_synthetic(member)
            || is_synthetic_field
            || field.name.contains('$');
        let is_setting = field.name.contains("DEBUG")
            || field.name.contains("VERBOSE") && field.descriptor == "Z";
        -i32::from(!self.class.has_open_constructor) + i32::from(self.has_lock)
            - i32::from(!self.has_static_call && !self.reads_static_field)
            - i32::from(is_public)
            + i32::from(is_private)
            + i32::from(is_generated)
            + 2 * i32::from(is_setting)
    }

    fn is_bundle_callback(&self) -> bool {
        matches!(&*self.id.name, "start" | "stop")
            && self.id.descriptor == "(Lorg/osgi/framework/BundleContext;)V"
    }

    fn adjust_for_bundle(
        &self,
        field: &FoundField,
        priority: &mut i32,
    ) -> Result<(), MissingClass> {
        let classes = &self.method.class.shared.classes;
        let is_bundle = |name| classes.is_instance(name, BUNDLE_ACTIVATOR);
        *priority += i32::from(is_bundle(&self.id.class)?);
        if field.is_reference() {
            let element = field.id.descriptor.trim_start_matches('[');
            let stored = element.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
            let stored = stored.unwrap_or(element);
            if is_bundle(stored)? {
                *priority = IGNORE_PRIORITY;
            }
        }
        Ok(())
    }
}
