//! Port of `StringConcatenation`: building a string with `+` in a loop.

use std::collections::HashMap;

use super::context::ClassContext;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{At, OpcodeStack};

const MAX_LOOP_LENGTH: i32 = 300;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Start,
    BuilderCreated,
    FirstAppend,
    SecondAppend,
    StringOnStack,
    Stored,
}

struct Search {
    stage: Stage,
    created_at: i32,
    /// The register with the string that is extended.
    source: i32,
    /// The last store to each register, except those of concatenated strings.
    stores: HashMap<i32, i32>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut search =
            Search { stage: Stage::Start, created_at: -1, source: -1, stores: HashMap::new() };
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if let Some(created_at) = search.advance(&at, &scan.stack)? {
                let kind = "SBSC_USE_STRINGBUFFER_CONCATENATION";
                bugs.report(method.bug_at(kind, NORMAL_PRIORITY, created_at as usize));
                break;
            }
        }
    }
    Ok(())
}

impl Search {
    fn reset(&mut self) {
        self.stage = Stage::Start;
        self.created_at = -1;
        self.source = -1;
    }

    /// Returns where the string is created once the loop ends.
    fn advance(&mut self, at: &At, stack: &OpcodeStack) -> Result<Option<i32>> {
        let opcode = at.opcode();
        let is_store = matches!(opcode, op::ASTORE | op::ASTORE_0..=op::ASTORE_3);
        let stored = at.instruction.register().filter(|_| is_store).map(i32::from);
        if let Some(register) = stored.filter(|_| self.stage != Stage::StringOnStack) {
            self.stores.insert(register, at.pc());
        }
        let stores_source = stored == Some(self.source);
        let constants = &at.subject.class.constants;
        let called = match opcode {
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                Some(constants.member(at.instruction.index())?)
            }
            _ => None,
        };
        let calls_builder = |wanted: u8, name: &str| {
            let on_builder = called.filter(|m| is_builder(m.class));
            opcode == wanted && on_builder.is_some_and(|m| m.name == name)
        };
        match self.stage {
            Stage::Start => {
                if creates_builder(at)? {
                    self.stage = Stage::BuilderCreated;
                    self.created_at = at.pc();
                } else if opcode == op::INVOKEDYNAMIC
                    && constants.call_site(at.instruction.index())?.0 == "makeConcatWithConstants"
                {
                    self.stage = Stage::StringOnStack;
                    self.source = register_on_stack(1, stack);
                    self.created_at = at.pc();
                }
            }
            Stage::BuilderCreated => {
                let register = register_on_stack(0, stack);
                let descriptor = called.map_or("", |m| m.descriptor);
                let is_append = calls_builder(op::INVOKEVIRTUAL, "append");
                let takes_string = is_append && descriptor.starts_with("(Ljava/lang/String;)")
                    || calls_builder(op::INVOKESPECIAL, "<init>")
                        && descriptor == "(Ljava/lang/String;)V";
                if takes_string && register >= 0 {
                    self.stage = Stage::FirstAppend;
                    self.source = register;
                } else if is_append {
                    self.reset();
                }
            }
            Stage::FirstAppend | Stage::SecondAppend if stores_source => self.reset(),
            Stage::FirstAppend => {
                if calls_builder(op::INVOKEVIRTUAL, "append") {
                    self.stage = Stage::SecondAppend;
                }
            }
            Stage::SecondAppend => {
                if calls_builder(op::INVOKEVIRTUAL, "toString") {
                    self.stage = Stage::StringOnStack;
                }
            }
            Stage::StringOnStack if stores_source => self.stage = Stage::Stored,
            Stage::StringOnStack => self.reset(),
            Stage::Stored => {
                let target = at.branch_target().ok().filter(|target| {
                    at.pc() - target < MAX_LOOP_LENGTH && *target <= self.created_at
                });
                if let Some(target) = target {
                    let is_overwritten = self.stores.get(&self.source).is_some_and(|pc| *pc >= target);
                    let created_at = self.created_at;
                    self.reset();
                    return Ok((!is_overwritten).then_some(created_at));
                }
                if creates_builder(at)? {
                    self.stage = Stage::BuilderCreated;
                    self.created_at = at.pc();
                }
            }
        }
        Ok(None)
    }
}

fn creates_builder(at: &At) -> Result<bool> {
    let constants = &at.subject.class.constants;
    Ok(at.opcode() == op::NEW && is_builder(constants.class_name(at.instruction.index())?))
}

fn is_builder(class: &str) -> bool {
    class.starts_with("java/lang/StringBu")
}

fn register_on_stack(offset: usize, stack: &OpcodeStack) -> i32 {
    if offset < stack.depth() { stack.item(offset).borrow().register } else { -1 }
}
