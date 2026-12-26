//! Port of `LostLoggerDueToWeakReference`: configuring a logger that nothing keeps alive.

use super::context::{ClassContext, ACC_PRIVATE};
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, At, Constant, OpcodeStack};

const LOGGER: &str = "java/util/logging/Logger";
const GET_LOGGER: [(&str, &str, &str); 2] = [
    (LOGGER, "getLogger", "(Ljava/lang/String;)Ljava/util/logging/Logger;"),
    (LOGGER, "getLogger", "(Ljava/lang/String;Ljava/lang/String;)Ljava/util/logging/Logger;"),
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.mentions_method(&GET_LOGGER) {
        return Ok(());
    }
    let methods = class.methods_with_code();
    for method in methods.filter(|m| !m.method.descriptor.contains("Logger")) {
        find_lost_loggers(&method, bugs)?;
    }
    Ok(())
}

fn find_lost_loggers(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let constants = &method.class.class.constants;
    let mut found = BugAccumulator::default();
    let mut gets_logger = false;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        match at.opcode() {
            op::CHECKCAST if constants.class_name(at.instruction.index())?.contains("Logger") => {
                return Ok(());
            }
            op::GETSTATIC..=op::INVOKEINTERFACE => {}
            _ => continue,
        }
        let member = constants.member(at.instruction.index())?;
        let is_logger = member.class == LOGGER;
        if at.opcode() == op::INVOKESTATIC && is_logger && member.name == "getLogger" {
            let name = scan.stack.item(0).borrow().constant.clone();
            gets_logger |= name != Some(Constant::string(""));
        } else if at.opcode() == op::INVOKEVIRTUAL && is_logger && is_setter(member.name) {
            let priority = if is_main(method) { NORMAL_PRIORITY } else { HIGH_PRIORITY };
            let mut bug = method.bug("LG_LOST_LOGGER_DUE_TO_WEAK_REFERENCE", priority);
            let logger = scan.stack.item(argument_count(member.descriptor));
            bug.annotations.extend(method.value_source(&logger.borrow(), at.instruction.pc));
            found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
        } else if is_kept(member, &at, &scan.stack) {
            return Ok(());
        }
    }
    if gets_logger {
        found.report(bugs);
    }
    Ok(())
}

fn is_setter(name: &str) -> bool {
    matches!(name, "addHandler" | "setUseParentHandlers" | "setLevel" | "setFilter")
}

/// `MemberUtils.isMainMethod`
fn is_main(method: &MethodContext) -> bool {
    let method = method.method;
    method.access & ACC_PRIVATE == 0
        && method.name == "main"
        && matches!(method.descriptor.as_str(), "([Ljava/lang/String;)V" | "()V")
}

/// Whether a logger comes from or goes to somewhere else.
fn is_kept(member: MemberRef, at: &At, stack: &OpcodeStack) -> bool {
    let is_logger = |offset| stack.item(offset).borrow().signature.ends_with("Logger;");
    match at.opcode() {
        op::PUTFIELD | op::PUTSTATIC => member.descriptor.contains("Logger") || is_logger(0),
        op::GETFIELD | op::GETSTATIC | op::INVOKESTATIC => member.descriptor.ends_with("Logger;"),
        _ => {
            let arguments = member.descriptor.split(')').next().unwrap_or_default();
            member.descriptor.ends_with("Logger;")
                || arguments.contains("Logger")
                || (0..argument_count(member.descriptor)).any(is_logger)
        }
    }
}
