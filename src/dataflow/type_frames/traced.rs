//! Port of `RefComparisonTypeFrameModelingVisitor`: types that tell where strings and the values
//! of final fields come from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::model::{consume, push};
use super::{TypeFrame, TypeFrames};
use crate::analysis::{FoundField, MemberId};
use crate::cfg::{Cfg, Instruction, Loadable, Operand};
use crate::classfile::instructions::op;
use crate::classfile::{Member, MemberRef};
use crate::dataflow::loaded_fields::find_field;
use crate::dataflow::{Knowledge, Result};
use crate::types::{ExceptionTypes, Origin, Type};

const ACC_FINAL: u16 = 0x0010;
const STRING: &str = "Ljava/lang/String;";

/// Classes whose objects should not be compared with `==`, dotted.
pub const WRAPPERS: [&str; 8] = [
    "java.lang.Boolean",
    "java.lang.Byte",
    "java.lang.Character",
    "java.lang.Double",
    "java.lang.Float",
    "java.lang.Integer",
    "java.lang.Long",
    "java.lang.Short",
];

#[derive(Default)]
pub(super) struct Trace {
    saw_intern: Cell<bool>,
    constants: RefCell<Vec<FoundField>>,
}

impl Trace {
    fn constant(&self, field: FoundField) -> Origin {
        let mut constants = self.constants.borrow_mut();
        let known = constants.iter().position(|known| known.id == field.id);
        Origin::Constant(known.unwrap_or_else(|| {
            constants.push(field);
            constants.len() - 1
        }))
    }
}

fn string(origin: Origin) -> Type {
    Type::Traced("java.lang.String".into(), origin)
}

impl<'a> TypeFrames<'a> {
    /// `SpecialTypeAnalysis`
    pub fn traced(
        cfg: Rc<Cfg>,
        method: &Member,
        exceptions: Rc<ExceptionTypes>,
        knowledge: Knowledge<'a>,
    ) -> Self {
        let mut this = Self::new(cfg, method, None, exceptions, knowledge);
        let plain = string(Origin::ParameterString).without_string_origin();
        for local in this.entry.slots_mut() {
            if local.kind.java_equals(&plain) {
                local.kind = string(Origin::ParameterString);
            }
        }
        this.trace = Some(Trace::default());
        this
    }

    /// The field that a value comes from.
    pub fn constant_field(&self, kind: &Type) -> Option<FoundField> {
        let Some(Origin::Constant(index)) = kind.origin() else { return None };
        self.trace.as_ref()?.constants.borrow().get(index).cloned()
    }

    pub fn saw_intern(&self) -> bool {
        self.trace.as_ref().is_some_and(|trace| trace.saw_intern.get())
    }

    /// Whether the instruction pushes something that only this analysis knows.
    pub(super) fn run_traced(
        &self,
        trace: &Trace,
        instruction: &Instruction,
        frame: &mut TypeFrame,
    ) -> Result<bool> {
        let kind = match (instruction.opcode, &instruction.operand) {
            (op::GETSTATIC | op::GETFIELD, Operand::Member { member, .. }) => {
                self.traced_field(trace, instruction.opcode == op::GETSTATIC, member)
            }
            (op::LDC | op::LDC_W, Operand::Constant { value: Loadable::String(text), .. }) => {
                let is_empty = text.is_empty();
                Some(string(if is_empty { Origin::EmptyString } else { Origin::StaticString }))
            }
            (op::INVOKEVIRTUAL..=op::INVOKEINTERFACE, _) => instruction
                .reference()
                .filter(|called| called.descriptor.ends_with(")Ljava/lang/String;"))
                .map(|called| traced_call(trace, called, instruction.opcode == op::INVOKESTATIC)),
            _ => None,
        };
        let Some(kind) = kind else { return Ok(false) };
        consume(frame, instruction)?;
        push(frame, kind);
        Ok(true)
    }

    fn traced_field(&self, trace: &Trace, is_static: bool, member: &MemberId) -> Option<Type> {
        let is_string = member.descriptor == STRING;
        let field = find_field(member, self.knowledge).filter(|field| {
            field.is_final() && (is_static || !is_string)
        });
        if let Some(field) = field {
            if self.knowledge.fields.value(&field).is_null {
                return Some(Type::Null);
            }
            let declared = Type::from_descriptor(&member.descriptor);
            if let Some(class) = declared.class_name().filter(|name| WRAPPERS.contains(&&***name)) {
                return Some(Type::Traced(class.clone(), trace.constant(field)));
            }
        }
        is_string.then(|| {
            let origin = string(Origin::StaticString);
            if self.is_final_by_name(member) { origin } else { origin.without_string_origin() }
        })
    }

    /// `Hierarchy.findField(...).isFinal()`, which only goes by the name of the field.
    fn is_final_by_name(&self, member: &MemberId) -> bool {
        let classes = self.knowledge.classes;
        let mut next = classes.problems.check_anywhere(classes.get(&member.class));
        while let Some(class) = next {
            if let Some(field) = class.fields.iter().find(|field| field.name == member.name) {
                return field.access & ACC_FINAL != 0;
            }
            next = classes.problems.check_anywhere(classes.superclass(&class)).flatten();
        }
        false
    }
}

/// For a method that returns a string.
fn traced_call(trace: &Trace, called: MemberRef, is_static: bool) -> Type {
    let is_of_string = called.class == "java/lang/String";
    if !is_static && is_of_string && called.name == "intern" {
        trace.saw_intern.set(true);
        return string(Origin::StaticString);
    }
    let returned = string(Origin::DynamicString);
    let is_dynamic = is_of_string || !is_static && called.name == "toString";
    if is_dynamic { returned } else { returned.without_string_origin() }
}
