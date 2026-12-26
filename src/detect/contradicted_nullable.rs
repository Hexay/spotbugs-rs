//! Port of `InconsistentAnnotations`: parameters that are marked as nullable but always used.

use super::context::ClassContext;
use super::null_facts::parameter_variable;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::reader::Result;
use crate::nullness::{Element, When};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let nullness = class.shared.knowledge().nullness();
    for method in class.methods_with_code() {
        let id = class.member_id(method.method);
        let dereferenced = class.shared.nullness.dereferenced.borrow().get(&id).copied();
        let dereferenced = dereferenced.unwrap_or(0);
        for parameter in (0..32).filter(|index| dereferenced & 1 << index != 0) {
            let element = Element::Parameter(id.clone(), parameter);
            if nullness.direct_annotation(&element) == Some(When::Unknown) {
                let kind = "NP_PARAMETER_MUST_BE_NONNULL_BUT_MARKED_AS_NULLABLE";
                let mut bug = method.plain_bug(kind, NORMAL_PRIORITY);
                // The original takes the index of the parameter for that of the variable.
                let local = parameter as i32 + i32::from(!id.is_static);
                bug.annotations.push(parameter_variable(&method, local));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
