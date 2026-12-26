//! Port of `MutableStaticFields`: static fields that other code can change.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::context::{
    ClassContext, Shared, ACC_FINAL, ACC_INTERFACE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
    ACC_SYNTHETIC, ACC_VOLATILE,
};
use super::method_context::MethodContext;
use crate::analysis::{FoundField, MemberId};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, SourceLine, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};

const COLLECTION_TYPES: [&str; 9] = [
    "java/util/Collection",
    "java/util/List",
    "java/util/Set",
    "java/util/Map",
    "java/util/AbstractList",
    "java/util/SortedSet",
    "java/util/SortedMap",
    "java/util/NavigableMap",
    "java/util/Dictionary",
];
const MUTABLE_COLLECTIONS: [&str; 11] = [
    "java/util/ArrayList",
    "java/util/HashSet",
    "java/util/HashMap",
    "java/util/Hashtable",
    "java/util/IdentityHashMap",
    "java/util/LinkedHashSet",
    "java/util/LinkedList",
    "java/util/LinkedHashMap",
    "java/util/TreeSet",
    "java/util/TreeMap",
    "java/util/Properties",
];
const PACKAGE_LOCAL: u16 = 0;

#[derive(Default)]
pub struct StaticFields {
    /// With their access flags.
    candidates: Vec<(MemberId, u16)>,
    uses: HashMap<Rc<MemberId>, Uses>,
    created: Created,
}

#[derive(Default)]
struct Uses {
    is_read: bool,
    is_used_outside_package: bool,
    is_reassigned: bool,
    is_assigned_twice_initially: bool,
    may_hold_mutable_value: bool,
    holds_new_collection: bool,
    first_initial: Option<SourceLine>,
}

/// What the last instructions put on the stack. Only `has_zero` is reset between methods.
#[derive(Default)]
struct Created {
    has_zero: bool,
    has_empty_array: bool,
    has_collection: bool,
}

pub fn visit(fields: &mut StaticFields, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let is_exposed_class =
        class.class.access & ACC_PUBLIC != 0 && !class.class_name.starts_with("sun.");
    let is_eclipse_nls = class.class.superclass.as_deref() == Some("org/eclipse/osgi/util/NLS");
    for field in class.class.fields.iter().filter(|_| is_exposed_class) {
        let is_message = is_eclipse_nls && field.descriptor == "Ljava/lang/String;";
        if is_interesting(field.access, &field.descriptor) && !is_message {
            let (name, descriptor) = (field.name.as_str(), field.descriptor.as_str());
            let member = MemberRef { class: &class.class.name, name, descriptor };
            fields.candidates.push((MemberId::declared(member, true), field.access));
        }
    }
    for method in class.methods_with_code() {
        fields.created.has_zero = false;
        fields.visit_code(&method)?;
    }
    Ok(())
}

fn is_interesting(access: u16, descriptor: &str) -> bool {
    access & (ACC_PUBLIC | ACC_PROTECTED) != PACKAGE_LOCAL
        && access & ACC_STATIC != 0
        && access & ACC_VOLATILE == 0
        && (access & ACC_FINAL == 0 || descriptor.starts_with('[') || is_collection(descriptor))
}

fn is_collection(descriptor: &str) -> bool {
    let class = descriptor.strip_prefix('L').and_then(|d| d.strip_suffix(';'));
    class.is_some_and(|c| COLLECTION_TYPES.contains(&c) || MUTABLE_COLLECTIONS.contains(&c))
}

fn package(class: &str) -> &str {
    class.rsplit_once('/').map_or("", |(package, _)| package)
}

impl StaticFields {
    fn visit_code(&mut self, method: &MethodContext) -> Result<()> {
        let is_initializer = method.method.name == "<clinit>";
        let mut written = HashSet::new();
        for instruction in method.instructions() {
            let instruction = instruction?;
            match instruction.opcode {
                op::GETSTATIC | op::PUTSTATIC => {
                    let field = method.found_field(&instruction)?.filter(|field| {
                        field.access & ACC_SYNTHETIC == 0
                            && is_interesting(field.access, &field.id.descriptor)
                    });
                    if let Some(field) = field {
                        self.record_use(method, &instruction, &field, is_initializer)?;
                        if instruction.opcode == op::PUTSTATIC
                            && !written.insert(field.id.clone())
                            && is_initializer
                        {
                            self.uses.entry(field.id).or_default().is_assigned_twice_initially =
                                true;
                        }
                    }
                }
                op::ANEWARRAY | op::NEWARRAY => {
                    self.created.has_empty_array |= self.created.has_zero;
                    self.created.has_zero = false;
                    continue;
                }
                op::ICONST_0 => {
                    self.created.has_zero = true;
                    self.created.has_empty_array = false;
                    continue;
                }
                op::INVOKESPECIAL | op::INVOKESTATIC if is_initializer => {
                    let called = method.member(&instruction)?;
                    let created = if instruction.opcode == op::INVOKESTATIC {
                        self.is_collection_factory(called).then_some(true)
                    } else {
                        constructs_collection(called, method.class.shared)
                    };
                    if let Some(is_mutable) = created {
                        self.created.has_collection = is_mutable;
                        continue;
                    }
                }
                _ => {}
            }
            self.created = Created::default();
        }
        Ok(())
    }

    fn record_use(
        &mut self,
        method: &MethodContext,
        instruction: &Instruction,
        field: &FoundField,
        is_initializer: bool,
    ) -> Result<()> {
        let named = method.member(instruction)?;
        let class = &method.class.class.name;
        let shared = method.class.shared;
        let uses = self.uses.entry(field.id.clone()).or_default();
        if instruction.opcode == op::GETSTATIC {
            uses.is_read = true;
        } else {
            uses.holds_new_collection |=
                field.access & ACC_FINAL != 0 && self.created.has_collection;
            uses.is_reassigned |= !(is_initializer && named.class == class);
            uses.may_hold_mutable_value |= !self.created.has_empty_array
                && !shared.called_methods.is_empty_array(&field.id)
                && method.class.is_mutable_type(named.descriptor);
        }
        uses.is_used_outside_package |= package(class) != package(&field.id.class);
        if is_initializer && uses.first_initial.is_none() {
            uses.first_initial = Some(method.source_line_at(instruction.pc));
        }
        Ok(())
    }

    fn is_collection_factory(&self, called: MemberRef) -> bool {
        match (called.class, called.name) {
            ("java/util/Arrays", "asList") => !self.created.has_empty_array,
            ("com/google/common/collect/Lists", "newArrayList" | "newLinkedList")
            | ("com/google/common/collect/Sets", "newHashSet" | "newTreeSet") => true,
            _ => false,
        }
    }
}

/// Whether a constructor call makes a mutable collection; `None` if it makes something else.
fn constructs_collection(called: MemberRef, shared: &Shared) -> Option<bool> {
    if called.name != "<init>" {
        return None;
    }
    if MUTABLE_COLLECTIONS.contains(&called.class) {
        return Some(true);
    }
    let class = shared.classes.get(called.class).ok()?;
    if !MUTABLE_COLLECTIONS.contains(&class.superclass.as_deref()?) {
        return None;
    }
    // Anything but `new HashMap() {{ put("a", "b"); }}` may well be immutable.
    let is_initializer = |method: &Member| matches!(&*method.name, "<init>" | "<clinit>");
    Some(class.methods.iter().all(is_initializer))
}

pub fn report(fields: &mut StaticFields, shared: &Shared, bugs: &mut BugReporter) {
    let unused = Uses::default();
    for (field, access) in &fields.candidates {
        let Ok(class) = shared.classes.get(&field.class) else { continue };
        let uses = fields.uses.get(field).unwrap_or(&unused);
        let is_in_interface = class.access & ACC_INTERFACE != 0;
        let Some((kind, priority)) = judge(field, *access, is_in_interface, uses) else {
            continue;
        };
        let class = ClassContext::new(&class, shared);
        let priority = if uses.is_read { priority } else { LOW_PRIORITY };
        let mut bug = BugInstance::new(kind, priority);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(class.known_field(field));
        bug.annotations.extend(uses.first_initial.clone().map(BugAnnotation::SourceLine));
        bugs.report(bug);
    }
}

fn judge(
    field: &MemberId,
    access: u16,
    is_in_interface: bool,
    uses: &Uses,
) -> Option<(&'static str, i32)> {
    let descriptor = &field.descriptor;
    let is_final = access & ACC_FINAL != 0;
    let could_be_final = !is_final && !uses.is_reassigned;
    let could_be_package_local = !uses.is_used_outside_package;
    let is_hashtable = descriptor == "Ljava/util/Hashtable;";
    let is_array = descriptor.starts_with('[') && uses.may_hold_mutable_value;
    let high_if = |is_high| if is_high { HIGH_PRIORITY } else { NORMAL_PRIORITY };
    if is_final && !is_hashtable && !is_array && !uses.holds_new_collection {
        return None;
    }
    Some(if could_be_package_local && is_in_interface {
        ("MS_OOI_PKGPROTECT", NORMAL_PRIORITY)
    } else if could_be_package_local && could_be_final && (is_hashtable || is_array) {
        ("MS_FINAL_PKGPROTECT", NORMAL_PRIORITY)
    } else if could_be_final && !is_hashtable && !is_array {
        let kind = match uses.is_assigned_twice_initially {
            true => "MS_SHOULD_BE_REFACTORED_TO_BE_FINAL",
            false => "MS_SHOULD_BE_FINAL",
        };
        let is_constant_name = field.name == field.name.to_uppercase();
        (kind, high_if(is_constant_name || descriptor.starts_with('L')))
    } else if could_be_package_local && uses.holds_new_collection {
        ("MS_MUTABLE_COLLECTION_PKGPROTECT", NORMAL_PRIORITY)
    } else if could_be_package_local {
        ("MS_PKGPROTECT", NORMAL_PRIORITY)
    } else if is_hashtable {
        ("MS_MUTABLE_HASHTABLE", high_if(!is_final))
    } else if is_array {
        ("MS_MUTABLE_ARRAY", high_if(descriptor.contains('L') || !is_final))
    } else if uses.holds_new_collection {
        ("MS_MUTABLE_COLLECTION", HIGH_PRIORITY)
    } else {
        ("MS_CANNOT_BE_FINAL", NORMAL_PRIORITY)
    })
}
