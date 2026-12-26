use super::{Found, Spot};
use crate::bugs::NORMAL_PRIORITY;
use crate::classfile::instructions::op;
use crate::detect::context::ACC_STATIC;
use crate::detect::method_context::MethodContext;

/// `BadCastInEqualsSubDetector`: casts in `equals` without a look at the type first.
pub struct EqualsCast {
    is_done: bool,
}

impl EqualsCast {
    pub fn new(method: &MethodContext) -> Self {
        let method = method.method;
        let is_equals = (&*method.name, &*method.descriptor) == ("equals", "(Ljava/lang/Object;)Z")
            && method.access & ACC_STATIC == 0;
        Self { is_done: !is_equals }
    }

    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        if self.is_done {
            return;
        }
        let register = |offset| spot.stack.item(offset).borrow().register;
        let opcode = spot.at.opcode();
        let is_call = |of, name, descriptor| {
            opcode == of && spot.called.is_some_and(|c| (c.name, c.descriptor) == (name, descriptor))
        };
        self.is_done = if spot.calls(op::INVOKEVIRTUAL, "java/lang/Class", "isInstance")
            || opcode == op::INSTANCEOF
            || is_call(op::INVOKEVIRTUAL, "getClass", "()Ljava/lang/Class;")
        {
            register(0) == 1
        } else if is_call(op::INVOKESPECIAL, "equals", "(Ljava/lang/Object;)Z") {
            register(0) + register(1) == 1
        } else {
            opcode == op::CHECKCAST && register(0) == 1
        };
        if self.is_done && opcode == op::CHECKCAST && !is_in_try_block(spot) {
            let kind = "BC_EQUALS_METHOD_SHOULD_WORK_FOR_ALL_OBJECTS";
            found.accumulate(spot, spot.bug(kind, NORMAL_PRIORITY));
        }
    }
}

fn is_in_try_block(spot: &Spot) -> bool {
    let mut handlers = spot.method.code.handlers.iter();
    handlers.any(|h| (usize::from(h.start_pc)..=usize::from(h.end_pc)).contains(&spot.pc()))
}
