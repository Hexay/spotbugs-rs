//! What a dead store stores, as far as `FindDeadLocalStores` can tell from nearby instructions.

use crate::cfg::{Cfg, Handle, Instruction, Loadable, Operand};
use crate::classfile::instructions::op;

pub enum StoredValue {
    /// Not worth a report.
    Boring,
    /// With its descriptor, in which the class name is dotted.
    ClassLiteral(String),
    Constant,
    Null,
    Other,
}

impl StoredValue {
    pub fn pushed_by(cfg: &Cfg, previous: Handle, store: Handle) -> Self {
        let code = &cfg.code;
        let opcode_of = |handle| code.instruction(handle).opcode;
        let instruction = code.instruction(previous);
        match instruction.opcode {
            op::ACONST_NULL => Self::Null,
            op::ICONST_M1..=op::SIPUSH => Self::Boring,
            op::LDC | op::LDC_W => match &instruction.operand {
                // TODO: log that this is not a class.
                Operand::Constant { value: Loadable::Class(name), .. } if name.starts_with('[') => {
                    Self::Constant
                }
                Operand::Constant { value: Loadable::Class(name), .. } => {
                    Self::ClassLiteral(format!("L{};", name.replace('/', ".")))
                }
                _ => Self::Boring,
            },
            op::DUP2 => {
                let is_store =
                    matches!(opcode_of(store), op::LSTORE | op::LSTORE_0..=op::LSTORE_3);
                let next = code.next(store).map(opcode_of);
                if is_store && next == Some(op::LRETURN) { Self::Boring } else { Self::Other }
            }
            op::GETSTATIC if is_class_cache(instruction) => Self::initialized_class(cfg, store),
            _ => Self::Other,
        }
    }

    /// Recognizes how class literals were compiled before Java 5.
    fn initialized_class(cfg: &Cfg, store: Handle) -> Self {
        let start = cfg.code.position(store) - 15;
        let names = cfg.locations().filter(|at| cfg.code.position(at.handle) == start);
        let names = names.filter_map(|at| match &cfg.code.instruction(at.handle).operand {
            Operand::Constant { value: Loadable::String(name), .. } if !name.is_empty() => {
                Some(name)
            }
            _ => None,
        });
        // TODO: without a name the original fails.
        names.last().map_or(Self::Other, |name| Self::ClassLiteral(format!("L{name};")))
    }
}

fn is_class_cache(load: &Instruction) -> bool {
    load.reference().is_some_and(|field| {
        field.name.starts_with("class$") && field.descriptor == "Ljava/lang/Class;"
    })
}
