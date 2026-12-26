//! Port of `ResolveAllReferences`: references to classes and methods that do not exist.

use std::collections::HashSet;

use super::context::{ClassContext, Shared, ACC_PRIVATE};
use crate::analysis::MissingClass;
use crate::bugs::{BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Constant};

const JAVA_11: u16 = 55;

/// Classes and members of the program and of what it refers to, computed for the first class.
#[derive(Default)]
pub struct Definitions(Option<HashSet<String>>);

pub fn visit(known: &mut Definitions, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let defined = known.0.get_or_insert_with(|| definitions(class.shared));
    let constants = &class.class.constants;
    let mut report = |reference: String| {
        let mut bug = class.bug("VR_UNRESOLVABLE_REFERENCE", NORMAL_PRIORITY);
        bug.annotations.push(BugAnnotation::string(&reference));
        bugs.report(bug);
    };
    for (index, constant) in (0..).zip(constants.iter()) {
        match constant {
            Constant::Class(name) => {
                let name = element_class(constants.utf8(*name)?).replace('/', ".");
                let is_checked = name.starts_with("java") || name.starts_with("org.w3c.dom");
                if is_checked && !defined.contains(&name) {
                    report(name);
                }
            }
            Constant::Methodref { .. } | Constant::InterfaceMethodref { .. } => {
                let method = constants.member(index)?;
                let target = element_class(method.class);
                let is_known = defined.contains(&target.replace('/', "."));
                if target == class.class.name || !is_known {
                    continue;
                }
                let is_found = finds(defined, class.shared, target, method.name, method.descriptor);
                if class.shared.classes.problems.check_anywhere(is_found) == Some(false) {
                    report(member_name(target, method.name, method.descriptor));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Private members only count if other classes may use them.
fn definitions(shared: &Shared) -> HashSet<String> {
    let mut defined = HashSet::new();
    for name in &shared.subtypes.classes(&shared.classes) {
        let Ok(class) = shared.classes.get(name) else { continue };
        let has_nest = has_nest(&class);
        defined.insert(name.replace('/', "."));
        let members = class.methods.iter().chain(&class.fields);
        let members = members.filter(|member| has_nest || member.access & ACC_PRIVATE == 0);
        defined.extend(members.map(|member| member_name(name, &member.name, &member.descriptor)));
    }
    defined
}

fn finds(
    defined: &HashSet<String>,
    shared: &Shared,
    class: &str,
    name: &str,
    descriptor: &str,
) -> std::result::Result<bool, MissingClass> {
    let class = shared.classes.java_class(class)?;
    if defined.contains(&member_name(&class.name, name, descriptor)) {
        return Ok(true);
    }
    let finds_in = |class: &ClassFile| finds(defined, shared, &class.name, name, descriptor);
    if let Some(superclass) = shared.classes.superclass(&class)? {
        if finds_in(&superclass)? {
            return Ok(true);
        }
    }
    for interface in shared.classes.interfaces(&class)? {
        if finds_in(&interface)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn member_name(class: &str, name: &str, descriptor: &str) -> String {
    format!("{}.{name} : {descriptor}", class.replace('/', "."))
}

/// `NestedAccessUtil.hasNest`
fn has_nest(class: &ClassFile) -> bool {
    let is_nest = |attribute: &Attribute| {
        matches!(attribute, Attribute::Other { name, .. } if name == "NestHost" || name == "NestMembers")
    };
    class.major >= JAVA_11 && class.attributes.iter().any(is_nest)
}

/// `ClassName.extractClassName`
fn element_class(name: &str) -> &str {
    let element = name.trim_start_matches('[');
    element.strip_prefix('L').and_then(|name| name.strip_suffix(';')).unwrap_or(element)
}
