//! Port of `Naming`: names against the conventions. See `confusing_names` for the second half.

use super::confusing_names::{canonical_form, MethodName, NamesByForm};
use super::context::{
    ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC,
    ACC_STATIC, ACC_SYNTHETIC,
};
use crate::analysis::MissingClass;
use crate::bugs::{
    bounded_priority, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Code, Member};

const OBJECT: &str = "java/lang/Object";

/// Some classes are left half inspected, with the traits of the class before them.
#[derive(Default)]
pub struct Naming {
    pub methods: NamesByForm,
    has_seen_object: bool,
    traits: Traits,
}

#[derive(Default)]
struct Traits {
    is_exposed: bool,
    has_odd_methods: bool,
    has_odd_fields: bool,
    is_eclipse_nls: bool,
}

pub fn visit(naming: &mut Naming, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_synthetic = class.class.access & ACC_SYNTHETIC != 0
        || class.class.attributes.iter().any(|a| matches!(a, Attribute::Synthetic));
    let is_object = class.class.name == OBJECT;
    if is_synthetic || is_object && naming.has_seen_object {
        return Ok(());
    }
    if !is_object {
        compare_with_supertypes(class, bugs);
    }
    if class.class.access & ACC_INTERFACE != 0 {
        return Ok(());
    }
    if class.class.superclass.as_deref() == Some(OBJECT) && !naming.has_seen_object {
        naming.has_seen_object = true;
        if let Ok(object) = class.shared.classes.get(OBJECT) {
            visit_members(naming, &ClassContext::new(&object, class.shared), bugs);
        }
    }
    naming.has_seen_object |= is_object;
    visit_members(naming, class, bugs);
    Ok(())
}

fn compare_with_supertypes(class: &ClassContext, bugs: &mut BugReporter) {
    let simple_name = |name: &str| name.rsplit('/').next().map(str::to_owned);
    let superclass = class.class.superclass.iter();
    let superclass = superclass.map(|c| ("NM_SAME_SIMPLE_NAME_AS_SUPERCLASS", HIGH_PRIORITY, c));
    let interfaces = class.class.interfaces.iter();
    let interfaces = interfaces.map(|i| ("NM_SAME_SIMPLE_NAME_AS_INTERFACE", NORMAL_PRIORITY, i));
    for (kind, priority, supertype) in superclass.chain(interfaces) {
        if simple_name(supertype) == simple_name(&class.class.name) {
            let mut bug = class_bug(class, kind, priority);
            bug.annotations.push(BugAnnotation::Class(class.foreign_class(supertype)));
            bugs.report(bug);
        }
    }
}

fn visit_members(naming: &mut Naming, class: &ClassContext, bugs: &mut BugReporter) {
    let parts = class.class_name.split(['$', '+', '.']);
    let base_name = parts.filter(|part| !part.is_empty()).last().unwrap_or_default();
    let is_ignored = class.class_name.split('.').any(|part| length(part) == 1)
        || class.class_name.contains("Proto$");
    if !is_ignored {
        naming.traits = Traits::of(class.class);
        check_class_name(class, base_name, naming.traits.is_exposed, bugs);
    }
    for field in &class.class.fields {
        if length(&field.name) > 1
            && is_odd_field(field)
            && !(naming.traits.is_eclipse_nls && is_message(field))
        {
            let priority = naming.traits.priority(field, naming.traits.has_odd_fields);
            let mut bug = class_bug(class, "NM_FIELD_NAMING_CONVENTION", priority);
            bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
            bugs.report(bug);
        }
    }
    for method in class.class.methods.iter().filter(|m| length(&m.name) > 1) {
        let url_getters = ["isRequestedSessionIdFromURL", "isRequestedSessionIdFromUrl"];
        if url_getters.contains(&&*method.name) {
            continue;
        }
        if method.name == base_name && method.descriptor == "()V" {
            if let Some(priority) = constructor_confusion(class, method, &naming.traits) {
                let kind = "NM_METHOD_CONSTRUCTOR_CONFUSION";
                bugs.report(method_bug(class, method, kind, priority));
                continue;
            }
        } else if is_odd_method_name(&method.name) {
            let priority = naming.traits.priority(method, naming.traits.has_odd_methods);
            let mut bug = BugInstance::new("NM_METHOD_NAMING_CONVENTION", priority);
            class.add_class_and_method(method, &mut bug);
            bugs.report(bug);
        }
        if method.access & (ACC_ABSTRACT | ACC_PRIVATE) != 0 {
            continue;
        }
        if let Some(kind) = misspelled_object_method(method) {
            bugs.report(method_bug(class, method, kind, HIGH_PRIORITY));
        } else if method.access & ACC_STATIC == 0 && method.name != "<init>" {
            let form = canonical_form(&method.name, &method.descriptor);
            let name = MethodName::new(&class.class.name, method);
            naming.methods.compute_if_absent(form, Default::default).insert(name);
        }
    }
}

fn check_class_name(
    class: &ClassContext,
    base_name: &str,
    is_exposed: bool,
    bugs: &mut BugReporter,
) {
    let starts_low = |c: char| c.is_alphabetic() && !c.is_uppercase();
    if base_name.starts_with(starts_low) && !base_name.contains('_') {
        let priority = if is_exposed { NORMAL_PRIORITY } else { LOW_PRIORITY };
        bugs.report(class_bug(class, "NM_CLASS_NAMING_CONVENTION", priority));
    }
    if class.class_name.ends_with("Exception")
        && bugs.check_class(is_exception(class)) == Some(false)
    {
        bugs.report(class_bug(class, "NM_CLASS_NOT_EXCEPTION", NORMAL_PRIORITY));
    }
}

fn is_exception(class: &ClassContext) -> std::result::Result<bool, MissingClass> {
    let is_exception = |class: &ClassFile| class.name == "java/lang/Exception";
    let mut next = class.shared.classes.superclass(class.class)?;
    while let Some(class_file) = next {
        if is_exception(&class_file) {
            return Ok(true);
        }
        next = class.shared.classes.superclass(&class_file)?;
    }
    Ok(is_exception(class.class))
}

impl Traits {
    fn of(class: &ClassFile) -> Self {
        // A few odd names look like an oversight, many like another convention.
        let are_common = |odd: usize, all: usize| odd > 3 && odd > all / 3;
        let odd_fields = class.fields.iter().filter(|f| length(&f.name) > 1 && is_odd_field(f));
        let odd_methods = class.methods.iter().filter(|m| is_odd_method_name(&m.name));
        Self {
            is_exposed: is_exposed(class.access),
            has_odd_methods: are_common(odd_methods.count(), class.methods.len()),
            has_odd_fields: are_common(odd_fields.count(), class.fields.len()),
            is_eclipse_nls: class.superclass.as_deref() == Some("org/eclipse/osgi/util/NLS"),
        }
    }

    fn priority(&self, member: &Member, is_common: bool) -> i32 {
        let is_important = self.is_exposed && is_exposed(member.access) && !is_common;
        if is_important { NORMAL_PRIORITY } else { LOW_PRIORITY }
    }
}

/// The priority for a method that looks like a constructor, if there is anything wrong with it.
fn constructor_confusion(class: &ClassContext, method: &Member, traits: &Traits) -> Option<i32> {
    let code = method.code().filter(|_| !is_unusable(method))?;
    let is_constructor = |m: &Member| is_default_constructor(class.class, m);
    if class.class.methods.iter().any(is_constructor) {
        return Some(LOW_PRIORITY);
    }
    let does_something = code.bytecode.len() > 1;
    let is_instance_method =
        |m: &Member| m.access & ACC_STATIC == 0 && !std::ptr::eq(m, method);
    let has_instance_members = class.class.methods.iter().any(is_instance_method)
        || class.class.fields.iter().any(|f| f.access & ACC_STATIC == 0);
    let is_hidden = method.access & ACC_PUBLIC == 0 && class.class.access & ACC_PUBLIC != 0;
    let is_pointless = !does_something
        && !has_instance_members
        && class.class.superclass.as_deref() == Some(OBJECT);
    let has_annotations = !class.java_annotations(&class.class.attributes).is_empty();
    Some(
        NORMAL_PRIORITY - i32::from(does_something || is_hidden)
            + 2 * i32::from(is_pointless)
            + i32::from(traits.has_odd_methods)
            + i32::from(has_annotations),
    )
}

/// `markedAsNotUsable`: deprecated or only throws an exception.
fn is_unusable(method: &Member) -> bool {
    let only_throws = |code: &Code| {
        (2..10).contains(&code.bytecode.len())
            && code.bytecode.last() == Some(&op::ATHROW)
            && !code.bytecode.contains(&op::RETURN)
    };
    is_deprecated(method) || method.code().is_some_and(only_throws)
}

/// The constructor without arguments other than the enclosing instance.
fn is_default_constructor(class: &ClassFile, method: &Member) -> bool {
    let outer = class.fields.iter().find(|field| field.name.starts_with("this$"));
    let outer = outer.map_or("", |field| &field.descriptor);
    method.name == "<init>" && method.descriptor == format!("({outer})V")
}

fn misspelled_object_method(method: &Member) -> Option<&'static str> {
    match (&*method.name, &*method.descriptor) {
        ("equal", "(Ljava/lang/Object;)Z") => Some("NM_BAD_EQUAL"),
        ("hashcode", "()I") => Some("NM_LCASE_HASHCODE"),
        ("tostring", "()Ljava/lang/String;") => Some("NM_LCASE_TOSTRING"),
        _ => None,
    }
}

fn class_bug(class: &ClassContext, kind: &str, priority: i32) -> BugInstance {
    let mut bug = BugInstance::new(kind, priority);
    bug.annotations.push(BugAnnotation::Class(class.annotation()));
    bug
}

fn method_bug(class: &ClassContext, method: &Member, kind: &str, priority: i32) -> BugInstance {
    let mut bug = BugInstance::new(kind, priority);
    class.add_class_and_method(method, &mut bug);
    if is_deprecated(method) {
        bug.priority = bounded_priority(bug.priority + 1);
    }
    bug
}

pub fn is_deprecated(method: &Member) -> bool {
    method.attributes.iter().any(|a| matches!(a, Attribute::Deprecated))
}

/// A translated message in Eclipse.
fn is_message(field: &Member) -> bool {
    field.access & (ACC_STATIC | ACC_PUBLIC) == ACC_STATIC | ACC_PUBLIC
        && field.descriptor == "Ljava/lang/String;"
}

fn is_exposed(access: u16) -> bool {
    access & (ACC_PUBLIC | ACC_PROTECTED) != 0
}

fn is_odd_field(field: &Member) -> bool {
    field.access & ACC_FINAL == 0 && is_odd_method_name(&field.name)
}

/// Like a class: an upper case letter before a lower case one, no underscore.
fn is_odd_method_name(name: &str) -> bool {
    let mut letters = name.chars();
    let (first, second) = (letters.next(), letters.next());
    first.is_some_and(|c| c.is_alphabetic() && !c.is_lowercase())
        && second.is_some_and(|c| c.is_alphabetic() && c.is_lowercase())
        && !name.contains('_')
}

fn length(name: &str) -> usize {
    name.encode_utf16().count()
}
