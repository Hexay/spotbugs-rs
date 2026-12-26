//! `UnreadFields.report`: what the uses of all fields in the program add up to.

use std::collections::HashMap;
use std::rc::Rc;

use super::field_uses::FieldUses;
use super::null_only::NullOnly;
use super::reflective_report::{self, unwritten_kind};
use super::{inner_classes, is_read_by_framework, UnreadFields};
use crate::analysis::{FoundField, MemberId, ProgramPoint, ProgramPoints};
use crate::bugs::{
    bounded_priority, BugAccumulator, BugAnnotation, BugInstance, BugReporter, MethodAnnotation,
    SourceLine, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::Member;
use crate::detect::context::{is_synthetic, Shared, ACC_PROTECTED, ACC_PUBLIC};
use crate::detect::naming::is_deprecated;
use crate::java::{compare_strings, JavaHashMap};

/// A field of a class that was visited.
pub(super) struct Declared {
    pub field: FoundField,
    pub is_synthetic: bool,
    pub is_deprecated: bool,
    /// Has an annotation such as `SerializedName`.
    pub is_read_by_framework: bool,
}

pub(super) type Fields = JavaHashMap<Rc<MemberId>, Declared>;

pub(super) struct Report<'r, 's> {
    pub shared: &'r Shared<'s>,
    pub uses: &'r FieldUses,
}

pub(super) fn report(mut found: UnreadFields, shared: &Shared, bugs: &mut BugReporter) {
    found.reflective.resolve();
    report_all(&Report { shared, uses: &shared.field_uses.borrow() }, &mut found, bugs);
    shared.field_uses.borrow_mut().accesses.clear();
}

fn report_all(report: &Report, found: &mut UnreadFields, bugs: &mut BugReporter) {
    let uses = report.uses;
    let mut fields = report.declared_fields();
    fields.retain(|id, declared| {
        let is_injected = uses.unknown_annotations.contains_key(id)
            && !uses.written.contains(id)
            && !found.reflective.written.contains(id);
        !is_injected
            && !uses.container_fields.contains(id)
            && (!declared.is_synthetic || id.name.starts_with("this$"))
            && !id.name.starts_with('_')
    });
    reflective_report::report(report, &found.reflective, &mut fields, bugs);
    let mut accumulated = BugAccumulator::default();
    report.unwritten_fields(&fields, &mut accumulated, bugs);
    fields.retain(|id, _| !uses.read.contains(id));
    for (id, declared) in fields.iter() {
        if id.is_resolved && !id.name.contains("class$") {
            inner_classes::report_write_only(report, declared, &mut found.anonymous_classes, bugs);
        }
    }
    accumulated.report(bugs);
}

impl Declared {
    fn new(id: Rc<MemberId>, member: Option<&Member>, is_read_by_framework: bool) -> Self {
        Self {
            field: FoundField { id, access: member.map_or(0, |member| member.access) },
            is_synthetic: member.is_some_and(is_synthetic),
            is_deprecated: member.is_some_and(is_deprecated),
            is_read_by_framework,
        }
    }

    pub fn is_open(&self) -> bool {
        self.field.access & (ACC_PUBLIC | ACC_PROTECTED) != 0
    }

    /// `lowerPriorityIfDeprecated`
    pub fn lower_if_deprecated(&self, bug: &mut BugInstance) {
        if self.is_deprecated {
            bug.priority = bounded_priority(bug.priority + 1);
        }
    }
}

impl Report<'_, '_> {
    fn declared_fields(&self) -> Fields {
        let Self { shared, uses } = *self;
        let all = shared.stack.members.all_fields(&shared.classes, &shared.program.referenced);
        let mut fields = Fields::new();
        for id in all {
            if !uses.scanned_classes.contains(&id.class.replace('/', ".")) {
                continue;
            }
            let declared = shared.with_class(&id.class, |class| {
                let member = Some(&id).filter(|id| id.is_resolved);
                let member = member.and_then(|id| id.find_in(&class.class.fields));
                let annotations = member.map(|member| class.java_annotations(&member.attributes));
                let is_read = annotations
                    .is_some_and(|all| all.iter().any(|a| is_read_by_framework(&a.descriptor)));
                Declared::new(id.clone(), member, is_read)
            });
            if let Some(declared) = declared {
                fields.insert(id, declared);
            }
        }
        fields
    }

    pub fn is_reflective(&self, class: &str) -> bool {
        self.shared.reflective_classes.borrow().contains(class)
    }

    /// A bug with the class and the field.
    pub fn bug(&self, kind: &str, priority: i32, field: &MemberId) -> BugInstance {
        let mut bug = BugInstance::new(kind, priority);
        self.shared.with_class(&field.class, |class| {
            bug.annotations.push(BugAnnotation::Class(class.annotation()));
            bug.annotations.push(class.known_field(field));
        });
        bug
    }

    /// `addClassFieldAndAccess`
    pub fn bug_with_access(&self, kind: &str, priority: i32, field: &MemberId) -> BugInstance {
        let mut bug = self.bug(kind, priority, field);
        let access = self.uses.accesses.get(field).cloned();
        bug.annotations.extend(access.map(BugAnnotation::SourceLine));
        bug
    }

    pub fn place(&self, point: &ProgramPoint) -> Option<(BugAnnotation, SourceLine)> {
        self.shared.describe_point(point, MethodAnnotation::DEFAULT_ROLE)
    }

    fn unwritten_fields(
        &self,
        fields: &Fields,
        accumulated: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) {
        let uses = self.uses;
        let mut read: Vec<&Declared> = fields.iter().map(|(_, declared)| declared).collect();
        read.retain(|declared| uses.read.contains(&declared.field.id));
        read.sort_by(|a, b| {
            let ([a, b], order) = ([&a.field.id, &b.field.id], compare_strings);
            order(&a.class, &b.class)
                .then_with(|| order(&a.name, &b.name))
                .then_with(|| order(&a.descriptor, &b.descriptor))
                .then_with(|| a.is_static.cmp(&b.is_static))
        });
        let is_null_only = |id: &MemberId| !uses.written_non_null.contains(id);
        let mut null_only = NullOnly::default();
        for declared in read.iter().filter(|declared| is_null_only(&declared.field.id)) {
            null_only.add(&declared.field.id, uses);
        }
        read.retain(|declared| {
            let id = &declared.field.id;
            !is_null_only(id) || !null_only.suggests_reflection(id, uses)
        });

        let is_late = |id: &MemberId| {
            !is_null_only(id)
                && !id.is_static
                && uses.assumed_non_null.contains_key(id)
                && !uses.written_in_constructor.contains(id)
                && !uses.written_in_initialization.contains(id)
        };
        let late: Vec<_> = read.iter().map(|d| &d.field.id).filter(|id| is_late(id)).collect();
        self.late_fields(&late, accumulated, bugs);
        for declared in read.iter().filter(|d| !uses.written.contains(&d.field.id)) {
            self.unwritten_field(declared, bugs);
        }
        for declared in read.iter().filter(|d| is_null_only(&d.field.id)) {
            self.null_field(declared, accumulated, bugs);
        }
    }

    fn late_fields(
        &self,
        fields: &[&Rc<MemberId>],
        accumulated: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) {
        let uses = self.uses;
        let mut use_counts: HashMap<&str, usize> = HashMap::new();
        for id in fields {
            *use_counts.entry(&id.class).or_default() += uses.assumed_non_null[*id].len();
        }
        for id in fields {
            let points = &uses.assumed_non_null[*id];
            if use_counts[id.class.as_str()] >= 8
                || points.len() >= 4
                || !id.is_resolved
                || uses.of_native_classes.contains(*id)
                || !id.descriptor.starts_with(['L', '['])
            {
                continue;
            }
            for (_, annotation, line) in self.places(points) {
                let kind = "UWF_FIELD_NOT_INITIALIZED_IN_CONSTRUCTOR";
                let mut bug = self.bug(kind, LOW_PRIORITY, id);
                bug.annotations.push(annotation);
                accumulated.add(bug, line, bugs);
            }
        }
    }

    fn places<'p>(
        &'p self,
        points: &'p ProgramPoints,
    ) -> impl Iterator<Item = (&'p ProgramPoint, BugAnnotation, SourceLine)> + 'p {
        points.keys().filter_map(|point| {
            let (method, line) = self.place(point)?;
            Some((point, method, line))
        })
    }

    fn unwritten_field(&self, declared: &Declared, bugs: &mut BugReporter) {
        let id = &declared.field.id;
        if !id.is_resolved || self.uses.of_native_classes.contains(id) {
            return;
        }
        let priority = NORMAL_PRIORITY
            + i32::from(self.is_reflective(&id.class))
            + i32::from(!declared.field.is_reference())
            + i32::from(!self.uses.annotations(id).is_empty());
        bugs.report(self.bug_with_access(unwritten_kind(declared), priority, id));
    }

    fn null_field(
        &self,
        declared: &Declared,
        accumulated: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) {
        let uses = self.uses;
        let id = &declared.field.id;
        if !id.is_resolved || uses.of_native_classes.contains(id) {
            return;
        }
        let class_name = id.class.replace('/', ".");
        let mut priority = NORMAL_PRIORITY + i32::from(!uses.annotations(id).is_empty());
        if uses.abstract_classes.contains(&class_name) {
            priority += 1 + i32::from(!uses.with_concrete_subclass.contains(&class_name));
        }
        let is_reflective = i32::from(self.is_reflective(&id.class));
        if let Some(points) = uses.assumed_non_null.get(id) {
            let use_priority = match points.len() {
                15.. => priority + 2,
                7.. => priority + 1,
                _ => priority,
            };
            let kind = if declared.is_open() {
                "NP_UNWRITTEN_PUBLIC_OR_PROTECTED_FIELD"
            } else {
                "NP_UNWRITTEN_FIELD"
            };
            for (point, annotation, line) in self.places(points) {
                let mut bug = BugInstance::new(kind, use_priority);
                self.shared.with_class(&point.method.class, |class| {
                    bug.annotations.push(BugAnnotation::Class(class.annotation()));
                    bug.annotations.push(annotation);
                    bug.annotations.push(class.known_field(id));
                });
                accumulated.add(bug, line, bugs);
            }
            priority += is_reflective - i32::from(points.len() < 7);
        } else {
            priority += is_reflective
                + i32::from(id.is_static)
                + i32::from(declared.field.is_final())
                + i32::from(uses.of_serializable_or_native_classes.contains(id));
        }
        if uses.written.contains(id) {
            let mut bug = self.bug_with_access("UWF_NULL_FIELD", priority, id);
            declared.lower_if_deprecated(&mut bug);
            bugs.report(bug);
        }
    }
}
