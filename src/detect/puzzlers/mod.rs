//! Port of `FindPuzzlers`.

mod arithmetic;
mod boxing;
mod calls;
mod shifts;

use super::context::ClassContext;
use super::method_context::MethodContext;
use super::spot::{Found, Spot};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

// TODO: the bugs that need `report_TESTING_pattern_in_standard_detectors`, a system property.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    report_reused_entries(class, bugs);
    for method in class.methods_with_code() {
        let mut found = Found { accumulated: BugAccumulator::default(), bugs: &mut *bugs };
        visit_method(&method, &mut found)?;
        found.accumulated.report(bugs);
    }
    Ok(())
}

fn report_reused_entries(class: &ClassContext, bugs: &mut BugReporter) {
    let is_a = |supertype| {
        class.shared.classes.is_known_subtype(&class.class.name, supertype) == Ok(true)
    };
    if is_a("java/util/Map$Entry") && is_a("java/util/Iterator") {
        let kind = "PZ_DONT_REUSE_ENTRY_OBJECTS_IN_ITERATORS";
        let mut bug = class.bug(kind, NORMAL_PRIORITY);
        bug.annotations.push(BugAnnotation::string("shouldn't reuse Iterator as a Map.Entry"));
        bugs.report(bug);
    }
}

fn visit_method(method: &MethodContext, found: &mut Found) -> Result<()> {
    let mut multiplication = arithmetic::Multiplication::default();
    let mut odd_check = arithmetic::OddCheck::default();
    let mut shifts = shifts::Shifts::default();
    let mut incremented = None;
    let mut boxing = boxing::Boxing::default();
    let mut previous = op::NOP;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let spot = Spot::new(method, &at, &scan.stack, previous)?;
        calls::visit(&spot, found)?;
        find_store_before_return(&spot, found);
        multiplication.visit(&spot, found);
        find_subclass_use(&spot, found)?;
        arithmetic::find_wrong_operands(&spot, found);
        shifts.visit(&spot, found);
        let register = at.instruction.register();
        if matches!(at.opcode(), op::ISTORE | op::ISTORE_0..=op::ISTORE_3)
            && incremented == register
        {
            found.accumulate(&spot, spot.bug("DLS_OVERWRITTEN_INCREMENT", HIGH_PRIORITY));
        }
        incremented = register.filter(|_| at.opcode() == op::IINC);
        odd_check.visit(&spot, found);
        calls::find_array_text(&spot, found)?;
        boxing.visit(&spot, found)?;
        arithmetic::find_sign_mistakes(&spot, found);
        previous = at.opcode();
    }
    Ok(())
}

fn find_store_before_return(spot: &Spot, found: &mut Found) {
    let is_store = matches!(spot.at.previous[0], op::ISTORE..=op::ASTORE_3);
    if !is_store || !matches!(spot.at.opcode(), op::IRETURN..=op::ARETURN) {
        return;
    }
    let descriptor = &spot.method.method.descriptor;
    let is_last = spot.pc() + 1 == spot.method.code.bytecode.len();
    let priority = if descriptor.ends_with(")Z") {
        HIGH_PRIORITY
    } else if descriptor.ends_with(")Ljava/lang/String;") {
        LOW_PRIORITY + i32::from(is_last)
    } else {
        NORMAL_PRIORITY + i32::from(is_last)
    };
    found.report(spot.method.bug_at("DLS_DEAD_LOCAL_STORE_IN_RETURN", priority, spot.pc()));
}

fn find_subclass_use(spot: &Spot, found: &mut Found) -> Result<()> {
    let opcode = spot.at.opcode();
    if spot.method.method.name != "<clinit>"
        || !matches!(opcode, op::PUTSTATIC | op::GETSTATIC | op::INVOKESTATIC)
    {
        return Ok(());
    }
    let class = spot.method.class;
    let used = spot.method.member(&spot.at.instruction)?.class;
    let classes = &class.shared.classes;
    if used == class.class.name || classes.is_instance(used, &class.class.name) != Ok(true) {
        return Ok(());
    }
    let is_public = classes.java_class(used).is_ok_and(|c| c.access & super::context::ACC_PUBLIC != 0);
    let priority =
        NORMAL_PRIORITY - i32::from(opcode == op::GETSTATIC) + i32::from(!is_public);
    let mut bug = spot.bug("IC_SUPERCLASS_USES_SUBCLASS_DURING_INITIALIZATION", priority);
    bug.annotations.push(BugAnnotation::Class(class.foreign_class(used)));
    found.accumulate(spot, bug);
    Ok(())
}
