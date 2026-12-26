use super::{Found, Spot};
use crate::bugs::{BugAnnotation, MethodAnnotation, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::java::{double_to_string, exact_decimal};
use crate::stack::Constant;

const BIG_DECIMAL: &str = "java/math/BigDecimal";
const VALUE_OF: MemberRef =
    MemberRef { class: BIG_DECIMAL, name: "valueOf", descriptor: "(D)Ljava/math/BigDecimal;" };

/// `new BigDecimal(0.1)`, which is not exactly 0.1.
pub fn visit(spot: &Spot, found: &mut Found) -> Result<()> {
    if !spot.calls(op::INVOKESPECIAL, BIG_DECIMAL, "<init>")
        || spot.called.is_some_and(|called| called.descriptor != "(D)V")
    {
        return Ok(());
    }
    let Some(Constant::Double(value)) = spot.constant(0).filter(is_finite) else { return Ok(()) };
    let (written, exact) = (double_to_string(value), exact_decimal(value));
    if written == exact || written.strip_suffix(".0") == Some(&exact) {
        return Ok(());
    }
    let is_scary = written.len() <= 8 && exact.len() > 12 && !written.contains('E');
    let priority = if is_scary { NORMAL_PRIORITY } else { LOW_PRIORITY };
    let mut bug = spot.bug("DMI_BIGDECIMAL_CONSTRUCTED_FROM_DOUBLE", priority);
    let role = MethodAnnotation::ALTERNATIVE_TARGET_ROLE;
    let alternative = spot.method.class.called_method(VALUE_OF, true);
    bug.annotations.extend([
        spot.called_method()?,
        BugAnnotation::Method(MethodAnnotation { role, ..alternative }),
        BugAnnotation::string(&written),
        BugAnnotation::string(&exact),
        spot.line(),
    ]);
    found.report(bug);
    Ok(())
}

fn is_finite(constant: &Constant) -> bool {
    matches!(constant, Constant::Double(value) if value.is_finite())
}
