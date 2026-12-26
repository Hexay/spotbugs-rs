//! Ports of `TestingGround`, which prints the operand stack, and `TestingGround2`.

use super::context::ClassContext;
use crate::bugs::BugReporter;
use crate::classfile::op;
use crate::classfile::reader::Result;
use crate::java::LINE_END;

pub fn print_stacks(class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        print!("{}{LINE_END}", method.fully_qualified_name());
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let name = op::name(at.opcode());
            print!("{:3} {name:<15} {}{LINE_END}", at.pc(), scan.stack);
        }
        print!("{LINE_END}");
    }
    Ok(())
}

/// Finds nothing.
pub fn run_stacks(class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    class.methods_with_code().try_for_each(|method| method.run_stack())
}
