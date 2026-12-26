//! Port of `DontReusePublicIdentifiers`: names that the standard library uses.

use std::collections::HashSet;
use std::sync::OnceLock;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    simple_name, BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::Instructions;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Member};

struct Names {
    packages: Vec<&'static str>,
    identifiers: HashSet<&'static str>,
}

impl Names {
    /// Reads the calls that fill the sets in the original source.
    fn get() -> &'static Self {
        static NAMES: OnceLock<Names> = OnceLock::new();
        NAMES.get_or_init(|| {
            let source = include_str!("../../resources/PublicIdentifiers.java");
            let added = |set: &'static str| {
                let calls = source.lines().filter_map(move |l| l.trim().strip_prefix(set));
                calls.filter_map(|call| call.strip_prefix(".add(\"")?.strip_suffix("\");"))
            };
            Self {
                packages: added("STANDARD_LIBRARY_PACKAGES").collect(),
                identifiers: added("PUBLIC_IDENTIFIERS").collect(),
            }
        })
    }
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let Names { packages, identifiers } = Names::get();
    let (package, _) = class.class_name.rsplit_once('.').unwrap_or_default();
    if packages.iter().any(|standard| package.starts_with(standard)) {
        return Ok(());
    }
    if identifiers.contains(simple_name(&class.class_name)) {
        let kind = "PI_DO_NOT_REUSE_PUBLIC_IDENTIFIERS_CLASS_NAMES";
        bugs.report(class.bug(kind, NORMAL_PRIORITY));
    }
    for field in class.class.fields.iter().filter(|f| identifiers.contains(f.name.as_str())) {
        let kind = "PI_DO_NOT_REUSE_PUBLIC_IDENTIFIERS_FIELD_NAMES";
        let mut bug = class.bug(kind, NORMAL_PRIORITY);
        bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
        bugs.report(bug);
    }
    for method in class.class.methods.iter().filter(|m| identifiers.contains(m.name.as_str())) {
        if is_new(class, method) {
            let kind = "PI_DO_NOT_REUSE_PUBLIC_IDENTIFIERS_METHOD_NAMES";
            let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
            class.add_class_and_method(method, &mut bug);
            bug.annotations.push(BugAnnotation::SourceLine(class.entire_method(method)));
            bugs.report(bug);
        }
    }
    for method in class.methods_with_code() {
        check_variables(&method, identifiers, bugs)?;
    }
    Ok(())
}

/// Whether no supertype has such a method. False if one is missing.
fn is_new(class: &ClassContext, method: &Member) -> bool {
    let classes = &class.shared.classes;
    let supertypes = classes.superclasses(class.class).and_then(|mut supertypes| {
        supertypes.extend(classes.all_interfaces(&class.class.name)?);
        Ok(supertypes)
    });
    classes.problems.check(supertypes).is_some_and(|supertypes| {
        let mut inherited = supertypes.iter().flat_map(|class| &class.methods);
        !inherited.any(|m| m.name == method.name && m.descriptor == method.descriptor)
    })
}

fn check_variables(
    method: &MethodContext,
    identifiers: &HashSet<&str>,
    bugs: &mut BugReporter,
) -> Result<()> {
    let tables = method.code.attributes.iter().filter_map(|attribute| match attribute {
        Attribute::LocalVariables(variables) => Some(variables),
        _ => None,
    });
    // The original looks at variables after the code, so all are found at its last instruction.
    let mut pc = 0;
    for instruction in Instructions::new(&method.code.bytecode) {
        pc = instruction?.pc;
    }
    let is_reused = |name: &str| name != "this" && identifiers.contains(name);
    for variable in tables.flatten().filter(|variable| is_reused(&variable.name)) {
        let kind = "PI_DO_NOT_REUSE_PUBLIC_IDENTIFIERS_LOCAL_VARIABLE_NAMES";
        let mut bug = method.bug(kind, NORMAL_PRIORITY);
        let (name, register) = (Some(variable.name.as_str()), variable.index.into());
        let local = LocalVariableAnnotation::new(name, register, pc as i32);
        bug.annotations.push(BugAnnotation::LocalVariable(local));
        bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(pc)));
        bugs.report(bug);
    }
    Ok(())
}
