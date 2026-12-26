//! Port of `NumberConstructor`: `new Integer(1)` instead of `Integer.valueOf(1)`.

use super::context::ClassContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, MethodAnnotation, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::Constant;

const JAVA_5: u16 = 49;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.major < JAVA_5 {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::INVOKESPECIAL {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            let Some(boxed) = boxed_type(called) else { continue };
            let is_float = matches!(called.class, "java/lang/Float" | "java/lang/Double");
            let value = scan.stack.item(0);
            let value = value.borrow().constant.as_ref().and_then(Constant::number_as_long);
            let is_cached = value.map_or(true, |value| (-128..=127).contains(&value));
            let (kind, priority) = match (is_float, is_cached) {
                (true, _) => ("DM_FP_NUMBER_CTOR", LOW_PRIORITY),
                (false, true) => ("DM_NUMBER_CTOR", NORMAL_PRIORITY),
                (false, false) => ("DM_NUMBER_CTOR", LOW_PRIORITY),
            };
            let mut bug = BugInstance::new(kind, priority);
            let descriptor = format!("({boxed})L{};", called.class);
            let factory = MemberRef { name: "valueOf", descriptor: &descriptor, ..called };
            bug.annotations.extend([
                BugAnnotation::Class(class.annotation()),
                BugAnnotation::Method(class.method_annotation(method.method)),
                method.called_method(&at, &scan.stack)?,
                BugAnnotation::Method(MethodAnnotation {
                    role: MethodAnnotation::SHOULD_CALL_ROLE,
                    ..class.called_method(factory, true)
                }),
            ]);
            found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
        }
        found.report(bugs);
    }
    Ok(())
}

/// The parameter type of a constructor that has a matching `valueOf`.
fn boxed_type<'a>(called: MemberRef<'a>) -> Option<&'a str> {
    let primitive = match called.class {
        "java/lang/Byte" => "B",
        "java/lang/Character" => "C",
        "java/lang/Short" => "S",
        "java/lang/Integer" => "I",
        "java/lang/Long" => "J",
        "java/lang/Float" => "F",
        "java/lang/Double" => "D",
        _ => return None,
    };
    let parameter = called.descriptor.strip_prefix('(')?.strip_suffix(")V")?;
    let is_boxable = parameter == primitive || parameter == "Ljava/lang/String;";
    (called.name == "<init>" && is_boxable).then_some(parameter)
}
