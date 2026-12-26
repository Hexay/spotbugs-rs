//! Port of `VolatileUsage`: increments of volatile fields, and volatile references to arrays.

use std::collections::HashSet;
use std::rc::Rc;

use super::context::{is_synthetic, ClassContext, Shared, ACC_VOLATILE};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;

type Fields = HashSet<Rc<MemberId>>;

/// Assignments to volatile fields that hold arrays.
#[derive(Default)]
pub struct ArrayWrites {
    initial: Fields,
    other: Fields,
}

/// How much of `getfield`, constant, `iadd` and `putfield` came right before an instruction.
enum Increment {
    None,
    Loaded(Rc<MemberId>),
    WithConstant(Rc<MemberId>),
    Added(Rc<MemberId>),
}

pub fn visit(
    writes: &mut ArrayWrites,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        let mut increment = Increment::None;
        for instruction in method.instructions() {
            let instruction = instruction?;
            let initializer = match instruction.opcode {
                op::PUTSTATIC => Some("<clinit>"),
                op::PUTFIELD => Some("<init>"),
                _ => None,
            };
            if let Some(initializer) = initializer {
                let field = volatile_field(&method, &instruction)?;
                if let Some(field) = field.filter(|field| field.descriptor.starts_with('[')) {
                    let is_initial = method.method.name == initializer;
                    let fields = if is_initial { &mut writes.initial } else { &mut writes.other };
                    fields.insert(field);
                }
            }
            increment = increment.after(&method, &instruction, bugs)?;
        }
    }
    Ok(())
}

impl Increment {
    fn after(
        self,
        method: &MethodContext,
        instruction: &Instruction,
        bugs: &mut BugReporter,
    ) -> Result<Self> {
        Ok(match (self, instruction.opcode) {
            (Self::None, op::GETFIELD) => {
                volatile_field(method, instruction)?.map_or(Self::None, Self::Loaded)
            }
            (Self::Loaded(field), op::ICONST_1 | op::LCONST_1 | op::ICONST_M1) => {
                Self::WithConstant(field)
            }
            (Self::WithConstant(field), op::IADD | op::ISUB | op::LADD | op::LSUB) => {
                Self::Added(field)
            }
            (Self::Added(field), op::PUTFIELD) => {
                if method.found_field(instruction)?.is_some_and(|stored| stored.id == field) {
                    let is_long = field.descriptor == "J";
                    let priority = if is_long { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                    let mut bug = method.bug("VO_VOLATILE_INCREMENT", priority);
                    bug.annotations.push(method.class.known_field(&field));
                    method.add_line(instruction.pc, &mut bug);
                    bugs.report(bug);
                }
                Self::None
            }
            _ => Self::None,
        })
    }
}

fn volatile_field(
    method: &MethodContext,
    access: &Instruction,
) -> Result<Option<Rc<MemberId>>> {
    let field = method.found_field(access)?.filter(|field| field.access & ACC_VOLATILE != 0);
    Ok(field.map(|field| field.id))
}

pub fn report(writes: &mut ArrayWrites, shared: &Shared, bugs: &mut BugReporter) {
    let all = shared.stack.members.all_fields(&shared.classes, &shared.program.referenced);
    for id in all.iter().filter(|id| id.is_resolved && id.descriptor.starts_with('[')) {
        let Ok(class) = shared.classes.get(&id.class) else { continue };
        let Some(field) = id.find_in(&class.fields) else { continue };
        let is_volatile = field.access & ACC_VOLATILE != 0;
        if !is_volatile || is_synthetic(field) || !shared.classes.is_app_class(&id.class) {
            continue;
        }
        let is_constant = writes.initial.contains(id) && !writes.other.contains(id);
        let priority = if is_constant { NORMAL_PRIORITY } else { LOW_PRIORITY };
        let mut bug = BugInstance::new("VO_VOLATILE_REFERENCE_TO_ARRAY", priority);
        let class = ClassContext::new(&class, shared);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(class.known_field(id));
        bugs.report(bug);
    }
}
