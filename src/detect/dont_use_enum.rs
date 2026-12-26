//! Port of `DontUseEnum`: identifiers that later became keywords.

use super::context::{ClassContext, ACC_PROTECTED, ACC_PUBLIC};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Member};

const MEMBER_BUG: &str = "NM_FUTURE_KEYWORD_USED_AS_MEMBER_IDENTIFIER";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for field in class.class.fields.iter().filter(|f| is_reserved(&f.name)) {
        let mut bug = BugInstance::new(MEMBER_BUG, member_priority(field));
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
        bugs.report(bug);
    }
    for method in class.class.methods.iter().filter(|m| is_reserved(&m.name)) {
        let mut bug = BugInstance::new(MEMBER_BUG, member_priority(method));
        class.add_class_and_method(method, &mut bug);
        bugs.report(bug);
    }
    for method in class.methods_with_code() {
        let tables = method.code.attributes.iter().filter_map(|a| match a {
            Attribute::LocalVariables(variables) => Some(variables),
            _ => None,
        });
        for variable in tables.flatten().filter(|v| is_reserved(&v.name)) {
            let mut bug = method.bug("NM_FUTURE_KEYWORD_USED_AS_IDENTIFIER", NORMAL_PRIORITY);
            bug.annotations.push(BugAnnotation::LocalVariable(LocalVariableAnnotation {
                name: variable.name.clone(),
                register: variable.index.into(),
                pc: variable.start_pc.into(),
                role: LocalVariableAnnotation::NAMED_ROLE,
            }));
            let line = method.source_line_at(usize::from(variable.start_pc));
            bug.annotations.push(BugAnnotation::SourceLine(line));
            bugs.report(bug);
        }
    }
    Ok(())
}

fn is_reserved(name: &str) -> bool {
    matches!(name, "enum" | "assert")
}

fn member_priority(member: &Member) -> i32 {
    if member.access & (ACC_PUBLIC | ACC_PROTECTED) != 0 { HIGH_PRIORITY } else { NORMAL_PRIORITY }
}
