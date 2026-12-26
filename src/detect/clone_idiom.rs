//! Port of `CloneIdiom`.

use super::context::{
    is_synthetic, ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PUBLIC,
};
use crate::analysis::MethodFacts;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, ClassAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Constant, Member};

const CLONEABLE: &str = "java/lang/Cloneable";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & (ACC_INTERFACE | ACC_ABSTRACT) != 0 {
        return Ok(());
    }
    let names_cloneable = class.class.interfaces.iter().any(|name| name == CLONEABLE);
    let is_subtype = |name: &str| class.shared.classes.is_known_subtype(name, CLONEABLE);
    let is_own = is_subtype(&class.class.name);
    let is_inherited =
        is_own.is_ok() && class.class.superclass.as_deref().map(is_subtype) == Some(Ok(true));
    let is_cloneable = names_cloneable || is_own == Ok(true);
    let is_cloneable_itself = names_cloneable && !is_inherited;
    let clone = class.class.methods.iter().rfind(|m| is_public_clone(m));
    let facts = clone.map(|m| MethodFacts::of(class.class, m)).unwrap_or_default();
    if facts.is_unconditional_thrower {
        return Ok(());
    }
    let refers_to_clone = refers_to_clone(class);
    let bug = |kind, priority| {
        let mut bug = BugInstance::new(kind, priority);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.extend(clone.map(|m| BugAnnotation::Method(class.method_annotation(m))));
        bug
    };
    let Some(clone) = clone else {
        if is_cloneable_itself && !refers_to_clone {
            bugs.report(bug("CN_IDIOM", NORMAL_PRIORITY));
        }
        return Ok(());
    };
    if is_cloneable {
        let is_extensible = class.class.access & (ACC_FINAL | ACC_PUBLIC) == ACC_PUBLIC;
        if is_extensible && !calls_super_clone(class)? {
            let subclasses: Vec<_> = class.direct_subclasses().collect();
            let priority = if subclasses.is_empty() { NORMAL_PRIORITY } else { HIGH_PRIORITY };
            let mut bug = bug("CN_IDIOM_NO_SUPER_CALL", priority);
            bug.annotations.extend(subclasses);
            bugs.report(bug);
        }
    } else if !clone.attributes.iter().any(|a| matches!(a, Attribute::Deprecated)) {
        let priority = if refers_to_clone { HIGH_PRIORITY } else { NORMAL_PRIORITY };
        bugs.report(bug("CN_IMPLEMENTS_CLONE_BUT_NOT_CLONEABLE", priority));
    }
    Ok(())
}

fn is_clone(name: &str, descriptor: &str) -> bool {
    name == "clone" && descriptor.starts_with("()")
}

fn is_public_clone(method: &Member) -> bool {
    is_clone(&method.name, &method.descriptor)
        && method.access & (ACC_PUBLIC | ACC_ABSTRACT) == ACC_PUBLIC
        && !is_synthetic(method)
}

/// Whether the class calls or defines a `clone` method.
fn refers_to_clone(class: &ClassContext) -> bool {
    let constants = &class.class.constants;
    constants.iter().any(|constant| match constant {
        Constant::NameAndType { name, descriptor } => {
            let texts = constants.utf8(*name).ok().zip(constants.utf8(*descriptor).ok());
            texts.is_some_and(|(name, descriptor)| is_clone(name, descriptor))
        }
        _ => false,
    })
}

fn calls_super_clone(class: &ClassContext) -> Result<bool> {
    for method in class.methods_with_code() {
        if !is_clone(&method.method.name, &method.method.descriptor) {
            continue;
        }
        for instruction in method.instructions() {
            let instruction = instruction?;
            if instruction.opcode == op::INVOKESPECIAL {
                let called = method.member(&instruction)?;
                if is_clone(called.name, called.descriptor) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

impl ClassContext<'_> {
    /// Annotations for the direct subtypes, in the original's order.
    pub fn direct_subclasses(&self) -> impl Iterator<Item = BugAnnotation> + '_ {
        let names = self.shared.subtypes.direct(&self.shared.classes, &self.class.name);
        names.into_iter().map(|name| {
            let role = ClassAnnotation::SUBCLASS_ROLE;
            BugAnnotation::Class(ClassAnnotation { role, ..self.foreign_class(&name) })
        })
    }
}
