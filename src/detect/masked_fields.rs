//! Port of `FindMaskedFields`: fields with the name of an inherited one.

use std::rc::Rc;

use super::context::{
    is_synthetic, ClassContext, Shared, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED,
    ACC_PUBLIC, ACC_STATIC,
};
use super::naming::is_deprecated;
use super::unread_fields::FieldUses;
use crate::analysis::MemberId;
use crate::bugs::{
    bounded_priority, BugAnnotation, BugInstance, BugReporter, FieldAnnotation, NORMAL_PRIORITY,
};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};

/// A bug whose priority depends on how the program uses both fields.
pub struct Mask {
    bug: BugInstance,
    masking: MemberId,
    masked: Rc<MemberId>,
}

// TODO: locals, which the original only looks at with `-Dfindbugs.maskedfields.locals=true`.
pub fn visit(found: &mut Vec<Mask>, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_INTERFACE != 0 {
        return Ok(());
    }
    let mut superclass = class.class.superclass.clone();
    while let Some(name) = superclass.filter(|name| name != "java/lang/Object") {
        let Ok(ancestor) = class.shared.classes.get(&name) else {
            bugs.report_missing_class(&name);
            break;
        };
        for masked in ancestor.fields.iter().filter(|field| may_be_masked(&ancestor, field)) {
            let mut fields = class.class.fields.iter().rev();
            let masking = fields.find(|field| {
                field.name == masked.name && field.access & (ACC_STATIC | ACC_PRIVATE) == 0
            });
            found.extend(masking.map(|masking| describe(class, masking, &ancestor, masked)));
        }
        superclass = ancestor.superclass.clone();
    }
    Ok(())
}

pub fn report(found: &mut Vec<Mask>, shared: &Shared, bugs: &mut BugReporter) {
    let uses = shared.field_uses.borrow();
    for Mask { mut bug, masking, masked } in found.drain(..) {
        let is_scanned = uses.scanned_classes.contains(&masked.class.replace('/', "."));
        let masked_score = if is_scanned { score(&masked, &uses) } else { 2 };
        let masking_score = score(&masking, &uses);
        let total = masked_score + masking_score;
        if masked_score == 0 || masking_score == 0 || total < 3 {
            bug.priority = bounded_priority(bug.priority + 1);
        } else if total >= 5 {
            bug.priority = bounded_priority(bug.priority - 1);
        }
        bugs.report(bug);
    }
}

fn score(field: &MemberId, uses: &FieldUses) -> i32 {
    [&uses.read, &uses.written, &uses.written_outside_initialization]
        .iter()
        .map(|fields| i32::from(fields.contains(field)))
        .sum()
}

fn may_be_masked(class: &ClassFile, field: &Member) -> bool {
    let is_stream = |suffix| class.name.starts_with("java/io") && class.name.ends_with(suffix);
    let is_exempt = match field.name.as_str() {
        "serialVersionUID" => true,
        "in" => is_stream("InputStream"),
        "out" => is_stream("OutputStream"),
        name => name.encode_utf16().count() == 1,
    };
    let is_inherited = field.access & (ACC_PUBLIC | ACC_PROTECTED) != 0;
    is_inherited && field.access & ACC_STATIC == 0 && !is_exempt
}

fn describe(class: &ClassContext, masking: &Member, ancestor: &ClassFile, masked: &Member) -> Mask {
    let descriptor = masked.descriptor.as_str();
    let mut priority = NORMAL_PRIORITY;
    if masking.access & ACC_FINAL != 0 {
        priority += 1;
    } else if descriptor.starts_with('L') && !descriptor.starts_with("Ljava/lang/")
        || descriptor.starts_with('[')
    {
        priority -= 1;
    }
    // For the original, deprecation is an access flag, but only of the masked field.
    if descriptor != masking.descriptor {
        priority += 2;
    } else if masked.access != masking.access || is_deprecated(masked) {
        priority += 1;
    }
    priority += i32::from(is_synthetic(masked) || masked.name.contains('$'));

    let shared = class.shared;
    let id = instance_field(ancestor, masked);
    let id = shared.stack.members.field(&shared.classes, id.as_ref(), false);
    let field = |role, field| BugAnnotation::Field(FieldAnnotation { role, ..field });
    let mut bug = class.bug("MF_CLASS_MASKS_FIELD", priority);
    bug.annotations.extend([
        field("FIELD_MASKING", class.field_annotation(masking)),
        field("FIELD_MASKED", class.referenced_field(MemberId::as_ref(&id), false)),
    ]);
    Mask { bug, masking: instance_field(class.class, masking), masked: id }
}

fn instance_field(class: &ClassFile, field: &Member) -> MemberId {
    let Member { name, descriptor, .. } = field;
    MemberId::declared(MemberRef { class: &class.name, name, descriptor }, false)
}
