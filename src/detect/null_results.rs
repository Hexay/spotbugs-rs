//! Ports of `BooleanReturnNull` and `OptionalReturnNull`: null where nobody expects it.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::descriptor::return_type;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Member;
use crate::nullness::{Element, NullnessAnnotation};

pub fn boolean(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    visit(class, bugs, "NP_BOOLEAN_RETURN_NULL", &["Ljava/lang/Boolean;"], |method| {
        if method.name.starts_with("is") { HIGH_PRIORITY } else { NORMAL_PRIORITY }
    })
}

pub fn optional(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let types = ["Ljava/util/Optional;", "Lcom/google/common/base/Optional;"];
    visit(class, bugs, "NP_OPTIONAL_RETURN_NULL", &types, |_| HIGH_PRIORITY)
}

/// `TypeReturnNull`
fn visit(
    class: &ClassContext,
    bugs: &mut BugReporter,
    kind: &str,
    types: &[&str],
    priority: fn(&Member) -> i32,
) -> Result<()> {
    for method in class.methods_with_code() {
        let member = method.method;
        if !types.contains(&return_type(&member.descriptor)) || is_nullable(class, member) {
            continue;
        }
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::ARETURN && scan.stack.item(0).borrow().is_null {
                let bug = method.bug(kind, priority(member));
                found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn is_nullable(class: &ClassContext, method: &Member) -> bool {
    let nullness = class.shared.knowledge().nullness();
    let annotation = nullness.annotation(&Element::Method(class.member_id(method)));
    annotation.is_some_and(|annotation| annotation != NullnessAnnotation::NonNull)
}
