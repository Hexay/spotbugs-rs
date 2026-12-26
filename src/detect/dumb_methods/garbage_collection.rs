use super::{Found, Spot};
use crate::bugs::{BugInstance, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::detect::method_context::MethodContext;

/// `OOM_CATCH_LEN`: how long a handler for `OutOfMemoryError` may be.
const HANDLER_LENGTH: usize = 20;

/// Looks for explicit garbage collection outside of benchmarks.
#[derive(Default)]
pub struct GarbageCollection {
    first: Option<(BugInstance, usize)>,
    measures_time: bool,
}

impl GarbageCollection {
    /// Whether the original leaves out the remaining checks of the instruction.
    pub fn visit(&mut self, spot: &Spot, is_main: bool) -> bool {
        const SYSTEM: &str = "java/lang/System";
        let is_static_call = |name| spot.calls(op::INVOKESTATIC, SYSTEM, name);
        self.measures_time |= is_static_call("currentTimeMillis") || is_static_call("nanoTime");
        let name = &spot.method.method.name;
        let is_collection = is_static_call("gc")
            || spot.calls(op::INVOKEVIRTUAL, "java/lang/Runtime", "gc");
        if !is_collection
            || spot.called.is_some_and(|called| called.descriptor != "()V")
            || spot.method.class.class_name.starts_with("java.lang")
            || name.starts_with("gc")
            || name.ends_with("gc")
            || self.first.is_some()
        {
            return false;
        }
        if is_main || name.starts_with("test") {
            return true;
        }
        self.first = Some((spot.method.bug_at("DM_GC", HIGH_PRIORITY, spot.pc()), spot.pc()));
        false
    }

    pub fn finish(self, method: &MethodContext, found: &mut Found) {
        let Some((bug, pc)) = self.first.filter(|_| !self.measures_time) else { return };
        let constants = &method.class.class.constants;
        let handles_lack_of_memory = method.code.handlers.iter().any(|handler| {
            let start = usize::from(handler.handler_pc);
            (start..=start + HANDLER_LENGTH).contains(&pc)
                && handler.catch_type != 0
                && constants.class_name(handler.catch_type) == Ok("java/lang/OutOfMemoryError")
        });
        if !handles_lack_of_memory {
            found.report(bug);
        }
    }
}
