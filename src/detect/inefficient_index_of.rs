//! Port of `InefficientIndexOf`: searching for a string of one character.

use super::context::ClassContext;
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::Constant;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::INVOKEVIRTUAL || scan.stack.depth() == 0 {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            let kind = match (called.class, called.name) {
                ("java/lang/String", "indexOf") => "IIO_INEFFICIENT_INDEX_OF",
                ("java/lang/String", "lastIndexOf") => "IIO_INEFFICIENT_LAST_INDEX_OF",
                _ => continue,
            };
            let offset = match called.descriptor {
                "(Ljava/lang/String;)I" => 0,
                "(Ljava/lang/String;I)I" => 1,
                _ => continue,
            };
            let searched = scan.stack.item(offset).borrow().constant.clone();
            let Some(Constant::String(searched)) = searched else { continue };
            if searched.encode_utf16().count() == 1 {
                let mut bug = method.bug(kind, LOW_PRIORITY);
                // The original means to describe the string, but renames the method instead.
                if let Some(BugAnnotation::Method(method)) = bug.annotations.last_mut() {
                    method.role = "STRING_MESSAGE";
                }
                bug.annotations.push(method.called_method(&at, &scan.stack)?);
                let line = method.source_line_at(at.instruction.pc);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
