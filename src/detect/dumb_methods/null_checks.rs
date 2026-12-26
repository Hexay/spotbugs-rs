use super::{Found, Spot};
use crate::bugs::{BugAnnotation, StringAnnotation, NORMAL_PRIORITY};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::Constant;

/// `NullMethodsSubDetector`: checks whether a string constant is null.
pub fn visit(spot: &Spot, found: &mut Found) -> Result<()> {
    let Some(called) = spot.called.filter(|_| spot.at.opcode() == op::INVOKESTATIC) else {
        return Ok(());
    };
    let Some((checked, message)) = offsets(called) else { return Ok(()) };
    let Some(Constant::String(text)) = spot.constant(checked) else { return Ok(()) };
    let is_text = |offset| matches!(spot.constant(offset), Some(Constant::String(_)));
    let is_swapped = message.is_some_and(|offset| !is_text(offset));
    let kind = if is_swapped { "DMI_ARGUMENTS_WRONG_ORDER" } else { "DMI_DOH" };
    let mut bug = spot.bug(kind, NORMAL_PRIORITY);
    let explanation = "Passing String constant as value that should be null checked";
    bug.annotations.extend([
        spot.called_method()?,
        BugAnnotation::string_with_role(explanation, StringAnnotation::MESSAGE_ROLE),
        BugAnnotation::string_with_role(&text, StringAnnotation::CONSTANT_ROLE),
    ]);
    bug.annotations.extend(message.and_then(|offset| spot.source_of(offset)));
    found.accumulate(spot, bug);
    Ok(())
}

/// Where the checked value and the message are on the stack.
fn offsets(called: MemberRef) -> Option<(usize, Option<usize>)> {
    let count = argument_count(called.descriptor);
    match (called.class, called.name) {
        ("com/google/common/base/Preconditions", "checkNotNull")
        | (
            "com/google/common/base/Strings",
            "nullToEmpty" | "emptyToNull" | "isNullOrEmpty",
        ) => Some((count.checked_sub(1)?, count.checked_sub(2))),
        // The original misspells the class of JUnit 5.
        (
            "junit/framework/Assert" | "org/junit/Assert" | "org/junit/jupiter/api/Assertion",
            "assertNotNull",
        ) => Some((0, (count == 2).then_some(1))),
        _ => None,
    }
}
