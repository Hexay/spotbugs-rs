//! Ports of `DontCatchNullPointerException` and `DontCatchIllegalMonitorStateException`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::reader::Result;

pub fn null_pointer(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let bug = ("DCN_NULLPOINTER_EXCEPTION", NORMAL_PRIORITY);
    report_handlers(class, "java/lang/NullPointerException", bug, bugs)
}

pub fn illegal_monitor_state(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let bug = ("IMSE_DONT_CATCH_IMSE", HIGH_PRIORITY);
    report_handlers(class, "java/lang/IllegalMonitorStateException", bug, bugs)
}

fn report_handlers(
    class: &ClassContext,
    exception: &str,
    (kind, priority): (&str, i32),
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        for handler in &method.code.handlers {
            if class.class.constants.optional_class_name(handler.catch_type)? != Some(exception) {
                continue;
            }
            bugs.report(method.bug_at(kind, priority, usize::from(handler.handler_pc)));
        }
    }
    Ok(())
}
