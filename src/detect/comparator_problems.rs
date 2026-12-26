//! Port of `FindComparatorProblems`.

use std::ops::Range;

use super::context::{ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, MethodAnnotation, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::OpcodeStack;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_a = |supertype| class.shared.classes.is_subtype(&class.class.name, supertype);
    let is_comparator = is_a("java/util/Comparator");
    if !is_comparator && !is_a("java/lang/Comparable") {
        return Ok(());
    }
    let compare_to = format!("(L{};)I", class.class.name);
    for method in class.methods_with_code() {
        let descriptor = &method.method.descriptor;
        let is_comparison = match method.method.name.as_str() {
            "compare" => is_comparator && descriptor.ends_with(")I"),
            "compareTo" => *descriptor == compare_to,
            _ => false,
        };
        if is_comparison && method.method.access & ACC_STATIC == 0 {
            check(&method, bugs)?;
        }
    }
    Ok(())
}

fn check(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let mut found = BugAccumulator::default();
    let mut statement_start = 0;
    // The code of earlier comparisons, from the start of their statement.
    let mut comparisons: Vec<Range<usize>> = Vec::new();
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let pc = at.instruction.pc;
        if scan.stack.depth() == 0 {
            statement_start = pc;
        }
        let bug = match at.opcode() {
            op::FCMPL..=op::DCMPG if scan.stack.depth() == 2 => {
                let code = &method.code.bytecode;
                let comparison = statement_start..pc;
                let same = comparisons
                    .iter()
                    .position(|earlier| code[earlier.clone()] == code[comparison.clone()]);
                let Some(same) = same else {
                    comparisons.push(comparison);
                    continue;
                };
                comparisons.remove(same);
                describe_repeated(method, &scan.stack, pc)
            }
            op::IRETURN if scan.stack.item(0).borrow().has_int_constant(i32::MIN) => {
                method.bug("CO_COMPARETO_RESULTS_MIN_VALUE", NORMAL_PRIORITY)
            }
            _ => continue,
        };
        found.add(bug, method.accumulated_line_at(pc), bugs);
    }
    found.report(bugs);
    Ok(())
}

/// Two comparisons of the same floating point values.
fn describe_repeated(method: &MethodContext, stack: &OpcodeStack, pc: usize) -> BugInstance {
    let (first, second) = (stack.item(0), stack.item(1));
    let (first, second) = (first.borrow(), second.borrow());
    let (class, descriptor) = match &*first.signature {
        "D" => ("java/lang/Double", "(DD)I"),
        _ => ("java/lang/Float", "(FF)I"),
    };
    let better = MemberRef { class, name: "compare", descriptor };
    let mut bug = method.bug("CO_COMPARETO_INCORRECT_FLOATING", NORMAL_PRIORITY);
    bug.annotations.extend([
        method.class.type_annotation(&first.signature),
        BugAnnotation::Method(MethodAnnotation {
            role: MethodAnnotation::SHOULD_CALL_ROLE,
            ..method.class.called_method(better, true)
        }),
    ]);
    bug.annotations.extend(method.value_source(&first, pc));
    bug.annotations.extend(method.value_source(&second, pc));
    bug
}
