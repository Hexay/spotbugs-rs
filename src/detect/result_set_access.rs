//! Port of `BadResultSetAccess`: column and parameter indexes start at 1.

use super::context::ClassContext;
use crate::bugs::{BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::argument_count;

const FIELD_TYPES: [&str; 24] = [
    "Array",
    "AsciiStream",
    "BigDecimal",
    "BinaryStream",
    "Blob",
    "Boolean",
    "Byte",
    "Bytes",
    "CharacterStream",
    "Clob",
    "Date",
    "Double",
    "Float",
    "Int",
    "Long",
    "Object",
    "Ref",
    "RowId",
    "Short",
    "String",
    "Time",
    "Timestamp",
    "UnicodeStream",
    "URL",
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    // This also skips prepared statements in classes that do not use result sets.
    if !class.class.constants.mentions_class("java/sql/ResultSet") {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::INVOKEINTERFACE {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            let (kind, prefixes): (_, &[&str]) = match called.class {
                "java/sql/ResultSet" => ("SQL_BAD_RESULTSET_ACCESS", &["get", "update"]),
                "java/sql/PreparedStatement" => ("SQL_BAD_PREPARED_STATEMENT_ACCESS", &["set"]),
                _ => continue,
            };
            let mut types = prefixes.iter().filter_map(|prefix| called.name.strip_prefix(prefix));
            let arguments = argument_count(called.descriptor);
            if !types.any(|name| FIELD_TYPES.contains(&name))
                || arguments == 0
                || scan.stack.depth() < arguments
            {
                continue;
            }
            let index = scan.stack.item(arguments - 1);
            let index = index.borrow();
            if &*index.signature == "I" && index.could_be_zero() {
                let priority =
                    if index.has_int_constant(0) { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                bugs.report(method.bug_at(kind, priority, at.instruction.pc));
            }
        }
    }
    Ok(())
}
