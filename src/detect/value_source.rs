//! Bug annotations that tell where a value on the stack comes from.

use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, IntAnnotation, LocalVariableAnnotation, MethodAnnotation, StringAnnotation,
};
use crate::classfile::LocalVariable;
use crate::stack::{Constant, Item};

impl MethodContext<'_> {
    /// `BugInstance.getValueSource`
    pub fn value_source(&self, item: &Item, pc: usize) -> Option<BugAnnotation> {
        if item.register >= 0 {
            let variable = self.local_variable(item.register, pc as i32, item.pc);
            if variable.role == LocalVariableAnnotation::NAMED_ROLE {
                return Some(BugAnnotation::LocalVariable(variable));
            }
        }
        self.member_source(item).or_else(|| match &item.constant {
            Some(Constant::String(text)) => Some(BugAnnotation::String(StringAnnotation {
                value: text.to_string(),
                role: StringAnnotation::CONSTANT_ROLE,
            })),
            Some(Constant::Int(value)) if !item.signature.starts_with('[') => {
                let role = IntAnnotation::VALUE_ROLE;
                Some(BugAnnotation::Int(IntAnnotation { value: *value, role }))
            }
            _ => None,
        })
    }

    /// `BugInstance.getFieldOrMethodValueSource`
    pub fn member_source(&self, item: &Item) -> Option<BugAnnotation> {
        if let Some(field) = item.field() {
            return Some(BugAnnotation::Field(self.class.loaded_field(field)));
        }
        item.returned_by().map(|method| {
            BugAnnotation::Method(MethodAnnotation {
                role: MethodAnnotation::RETURN_VALUE_ROLE,
                ..self.class.called_method(method.as_ref(), method.is_static)
            })
        })
    }

    /// `BugInstance.addOptionalLocalVariable`
    pub fn optional_local(&self, item: &Item, pc: usize) -> Option<BugAnnotation> {
        let variable = || self.local_variable(item.register, pc as i32 - 1, pc as i32);
        (item.register >= 0).then(|| BugAnnotation::LocalVariable(variable()))
    }

    /// Named if the variable is in scope at either position.
    pub fn local_variable(&self, register: i32, pc: i32, other_pc: i32) -> LocalVariableAnnotation {
        if self.code.local_variables().is_none() {
            return LocalVariableAnnotation::new(None, register, pc);
        }
        match self.variable_name(register, pc) {
            Some(name) => LocalVariableAnnotation::new(Some(name), register, pc),
            None => {
                let name = self.variable_name(register, other_pc);
                LocalVariableAnnotation::new(name, register, other_pc)
            }
        }
    }

    pub(super) fn variable_name(&self, register: i32, pc: i32) -> Option<&str> {
        self.variable_at(register, pc).map(|variable| variable.name.as_str())
    }

    /// `LocalVariableTable.getLocalVariable(int, int)`
    pub(super) fn variable_at(&self, register: i32, pc: i32) -> Option<&LocalVariable> {
        self.code.local_variables()?.iter().find(|variable| {
            let start = i32::from(variable.start_pc);
            i32::from(variable.index) == register
                && (start..start + i32::from(variable.length)).contains(&pc)
        })
    }
}
