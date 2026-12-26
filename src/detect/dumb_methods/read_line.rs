use super::{Found, Spot};
use crate::bugs::NORMAL_PRIORITY;
use crate::classfile::instructions::op;

/// Looks for uses of what `readLine` returned without a check for null.
#[derive(Default)]
pub struct ReadLine {
    was_last: bool,
    /// How many instructions ago a call of `ready` was, if there was one.
    since_ready: Option<u32>,
}

impl ReadLine {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        let was_ready = self.since_ready.is_some_and(|count| count < 100);
        if self.was_last
            && !was_ready
            && opcode == op::INVOKEVIRTUAL
            && spot.called.is_some_and(|called| {
                called.class == "java/lang/String" && called.descriptor.starts_with("()")
            })
        {
            let kind = "NP_IMMEDIATE_DEREFERENCE_OF_READLINE";
            found.accumulate(spot, spot.bug(kind, NORMAL_PRIORITY));
        }
        let is_ready_call = spot.calls(op::INVOKEVIRTUAL, "java/io/BufferedReader", "ready")
            && spot.called.is_some_and(|called| called.descriptor == "()Z");
        self.since_ready =
            if is_ready_call { Some(0) } else { self.since_ready.map(|count| count + 1) };
        self.was_last = matches!(opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE)
            && spot.called.is_some_and(|called| {
                (called.name, called.descriptor) == ("readLine", "()Ljava/lang/String;")
            });
    }
}
