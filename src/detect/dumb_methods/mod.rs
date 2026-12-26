//! Port of `DumbMethods`.

mod absolute_values;
mod big_decimals;
mod bits;
mod boxing;
mod calls;
mod comparisons;
mod equals_cast;
mod garbage_collection;
mod min_max;
mod null_checks;
mod random;
mod ranges;
mod read_line;

use super::context::{is_main_method, ClassContext};
use super::method_context::MethodContext;
use super::spot::{Found, Spot};
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

// TODO: the bugs that need `report_TESTING_pattern_in_standard_detectors`, a system property.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = Found { accumulated: BugAccumulator::default(), bugs: &mut *bugs };
        visit_method(&method, &mut found)?;
    }
    Ok(())
}

fn visit_method(method: &MethodContext, found: &mut Found) -> Result<()> {
    let is_main = is_main_method(method.method)
        || method.class.class_name.to_lowercase().contains("benchmark");
    let mut boxing = boxing::Boxing::default();
    let mut absolute_values = absolute_values::AbsoluteValues::default();
    let mut comparisons = comparisons::Comparisons::default();
    let mut equals_cast = equals_cast::EqualsCast::new(method);
    let mut generator = random::FreshGenerator::default();
    let mut bounds = min_max::Bounds::default();
    let mut addition = bits::ByteAddition::default();
    let mut read_line = read_line::ReadLine::default();
    let mut fraction = random::RandomFraction::default();
    let mut garbage_collection = garbage_collection::GarbageCollection::default();
    let mut has_constructed = false;
    let mut previous = op::NOP;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let spot = Spot::new(method, &at, &scan.stack, previous)?;
        previous = at.opcode();
        boxing.check_last_call(&spot, found)?;
        absolute_values.visit(&spot, found);
        comparisons.visit(&spot, found);
        ranges::visit(&spot, found)?;
        equals_cast.visit(&spot, found);
        generator.visit(&spot)?;
        null_checks::visit(&spot, found)?;
        bounds.visit(&spot, found);
        random::find_negative_index(&spot, found);
        bits::visit(&spot, found);
        addition.visit(&spot, found);
        read_line.visit(&spot, found);
        fraction.visit(&spot, found);
        calls::visit(&spot, is_main, found)?;
        big_decimals::visit(&spot, found)?;
        if garbage_collection.visit(&spot, is_main) {
            continue;
        }
        boxing.check_constructed(&spot, found)?;
        if has_constructed
            && spot.calls(op::INVOKEVIRTUAL, "java/lang/Object", "getClass")
            && spot.called.is_some_and(|called| called.descriptor == "()Ljava/lang/Class;")
        {
            found.accumulate(&spot, spot.bug("DM_NEW_FOR_GETCLASS", NORMAL_PRIORITY));
        }
        has_constructed = at.opcode() == op::INVOKESPECIAL
            && spot.called.is_some_and(|called| called.name == "<init>");
    }
    std::mem::take(&mut found.accumulated).report(found.bugs);
    absolute_values.finish(found.bugs);
    garbage_collection.finish(method, found);
    generator.finish(found);
    Ok(())
}
