//! Port of `IntCast2LongAsInstant`: an `int` that overflowed before it became a point in time.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::context::ClassContext;
use crate::analysis::MemberId;
use crate::bugs::{BugAnnotation, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, SpecialKind};

const ACC_STATIC: u16 = 0x0008;

/// Methods with a bit for each parameter that is a point in time.
static INSTANT_PARAMETERS: LazyLock<HashMap<MemberId, u32>> = LazyLock::new(|| {
    include_str!("../../resources/longInstant.db").lines().filter_map(parse_entry).collect()
});

/// `a.b.C,method,(J)V,access|parameters`
fn parse_entry(line: &str) -> Option<(MemberId, u32)> {
    let (method, parameters) = line.split_once('|')?;
    let mut parts = method.split(',');
    let class = parts.next()?.replace('.', "/");
    let method = MemberRef { class: &class, name: parts.next()?, descriptor: parts.next()? };
    let access: u16 = parts.next()?.parse().ok()?;
    let method = MemberId::unresolved(method, access & ACC_STATIC != 0);
    Some((method, parameters.trim().parse().ok()?))
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut last_short = 0;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::SIPUSH {
                last_short = at.int_constant();
            }
            if !matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            let arguments = argument_count(called.descriptor);
            for argument in 0..arguments {
                let item = scan.stack.item(arguments - 1 - argument);
                let item = item.borrow();
                if item.special_kind != SpecialKind::ResultOfI2L {
                    continue;
                }
                let called = MemberId::unresolved(called, at.opcode() == op::INVOKESTATIC);
                let instants = INSTANT_PARAMETERS.get(&called).copied().unwrap_or(0);
                if argument > 31 || instants & 1 << argument == 0 {
                    continue;
                }
                let [last, second, third, fourth] = at.previous;
                let converts_seconds = (last, second) == (op::I2L, op::IMUL)
                    && (third == op::SIPUSH || fourth == op::SIPUSH)
                    && last_short == 1000;
                let priority = if converts_seconds { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                let mut bug = method.bug("ICAST_INT_2_LONG_AS_INSTANT", priority);
                bug.annotations.push(method.called_method(&at, &scan.stack)?);
                bug.annotations.extend(method.value_source(&item, at.instruction.pc));
                let line = method.source_line_at(at.instruction.pc);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
