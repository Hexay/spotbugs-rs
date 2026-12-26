//! Port of `EqualsOperandShouldHaveClassCompatibleWithThis`: `equals` methods that check whether
//! their argument is of an unrelated class.

use super::{Comparison, EQUALS};
use crate::analysis::{is_local_or_anonymous, MissingClass};
use crate::bugs::{BugAccumulator, BugReporter, TypeAnnotation};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::detect::context::ClassContext;
use crate::detect::method_context::MethodContext;
use crate::stack::{At, Constant, StackScan};
use crate::types::Type;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        if (method.method.name.as_str(), method.method.descriptor.as_str()) != EQUALS {
            continue;
        }
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let Some(checked) = checked_class(&method, &at, &scan)? else { continue };
            let is_argument = {
                let argument = scan.stack.item(0);
                let argument = argument.borrow();
                argument.is_initial_parameter && argument.register == 1
            };
            if !is_argument {
                continue;
            }
            let Ok(Some(priority)) = priority(class, &checked) else { continue };
            let mut bug = method.bug("EQ_CHECK_FOR_OPERAND_NOT_COMPATIBLE_WITH_THIS", priority);
            let kind = Type::from_descriptor(&signature(&checked));
            bug.annotations.push(class.described_type(&kind, TypeAnnotation::FOUND_ROLE));
            found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            class.shared.equality.add_compared(&class.class.name, &checked);
        }
        if class.shared.classes.is_app_class(&class.class.name) {
            found.report(bugs);
        }
    }
    Ok(())
}

/// The class, or array descriptor, with which an instruction compares its operand.
fn checked_class(method: &MethodContext, at: &At, scan: &StackScan) -> Result<Option<String>> {
    let constants = &method.class.class.constants;
    let index = match at.opcode() {
        op::INSTANCEOF | op::CHECKCAST => {
            return constants.class_name(at.instruction.index()).map(|name| Some(name.to_owned()));
        }
        op::INVOKEVIRTUAL => at.instruction.index(),
        _ => return Ok(None),
    };
    let called = constants.member(index)?;
    if (called.name, called.descriptor) == EQUALS {
        let receiver = scan.stack.item(1);
        let signature = &receiver.borrow().signature;
        let class = signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        return Ok(Some(class.unwrap_or(signature).to_owned()));
    }
    if called.class != "java/lang/Class" || !matches!(called.name, "isInstance" | "cast") {
        return Ok(None);
    }
    let receiver = scan.stack.item(1);
    let receiver = receiver.borrow();
    Ok(match &receiver.constant {
        Some(Constant::String(class)) if &*receiver.signature == "Ljava/lang/Class;" => {
            Some(class.to_string())
        }
        _ => None,
    })
}

/// `None` if the classes are related.
fn priority(
    class: &ClassContext,
    checked: &str,
) -> std::result::Result<Option<i32>, MissingClass> {
    let name = &class.class.name;
    let classes = &class.shared.classes;
    if checked == name
        || !checked.starts_with('[')
            && (classes.is_known_subtype(checked, name)?
                || classes.is_known_subtype(name, checked)?)
    {
        return Ok(None);
    }
    let [this, other] = [name, checked].map(|name| Type::from_descriptor(&signature(name)));
    let compatibility = Comparison { shared: class.shared, is_identity: false }.of(&this, &other);
    let is_plain = class.class.superclass.as_deref() == Some("java/lang/Object");
    let is_lowered = is_plain && is_local_or_anonymous(name);
    Ok(Some(compatibility.priority() + i32::from(is_lowered)))
}

/// `ClassDescriptor.getSignature`
fn signature(class: &str) -> String {
    if class.starts_with('[') { class.to_owned() } else { format!("L{class};") }
}
