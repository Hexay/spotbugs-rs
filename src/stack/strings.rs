//! Calls that build strings: `StringBuilder` and `makeConcatWithConstants`.

use std::rc::Rc;

use super::constant::Constant;
use super::item::ItemRef;
use super::kind::SpecialKind::ServletRequestTainted;
use super::machine::OpcodeStack;
use super::operands::{argument_count, return_type, At, Result, StackError};
use crate::classfile::{self, Attribute};

/// What a call does to the contents of a `StringBuilder`.
#[derive(Default)]
pub(super) struct Appended {
    pub text: Option<Rc<str>>,
    pub is_unknown: bool,
    pub is_tainted: bool,
    pub builder: Option<ItemRef>,
}

impl OpcodeStack {
    pub(super) fn append(&self, name: &str, descriptor: &str) -> Result<Appended> {
        let mut appended = Appended::default();
        match (name, descriptor) {
            ("<init>", "()V") => appended.text = Some("".into()),
            ("<init>", "(Ljava/lang/String;)V") | ("toString", _)
                if name == "<init>" || self.depth() >= 1 =>
            {
                let item = self.item_or_fail(0)?;
                appended.text = match &item.borrow().constant {
                    Some(Constant::String(text)) => Some(text.clone()),
                    None => None,
                    Some(_) => return Err(StackError),
                };
                appended.is_tainted = item.borrow().is_tainted();
            }
            ("append", _) if !descriptor.contains("II)") && self.depth() >= 2 => {
                let (builder, value) = (self.item(1), self.item(0));
                appended.is_tainted = value.borrow().is_tainted() || builder.borrow().is_tainted();
                let known = match (&builder.borrow().constant, &value.borrow().constant) {
                    (Some(text), Some(value)) => Some(format!("{text}{value}")),
                    _ => None,
                };
                match known {
                    Some(text) => appended.text = Some(text.into()),
                    None => self.forget_constant(&builder),
                }
                appended.builder = Some(builder);
            }
            ("append", _) => {
                appended.is_unknown = true;
                if descriptor.starts_with("([CII)") {
                    let builder = self.item_or_fail(3)?;
                    self.forget_constant(&builder);
                    appended.builder = Some(builder);
                }
            }
            _ => {}
        }
        Ok(appended)
    }

    pub(super) fn forget_constant(&self, item: &ItemRef) {
        item.borrow_mut().constant = None;
        let register = item.borrow().register;
        if register >= 0 {
            let local = self.local(register);
            let is_same_type = local.borrow().signature == item.borrow().signature;
            if is_same_type {
                local.borrow_mut().constant = None;
            }
        }
    }

    pub(super) fn call_dynamic(&mut self, at: &At) -> Result<()> {
        let constants = &at.subject.class.constants;
        let classfile::Constant::InvokeDynamic { bootstrap, name_and_type } =
            constants.get(at.instruction.index())?
        else {
            return Err(StackError);
        };
        let (name, descriptor) = constants.name_and_type(*name_and_type)?;
        let arguments = argument_count(descriptor);
        let mut text = None;
        let mut is_tainted = false;
        let mut injection = None;
        if name == "makeConcatWithConstants" && matches!(arguments, 1 | 2) {
            let last = self.item_or_fail(0)?;
            let first = self.item_or_fail(arguments - 1)?;
            is_tainted = last.borrow().is_tainted() || first.borrow().is_tainted();
            injection = last.borrow().injection.clone();
            let (first, last) = (&first.borrow().constant, &last.borrow().constant);
            text = match (first, last) {
                (Some(value), _) if arguments == 1 => {
                    Some(concat_recipe(at, *bootstrap)?.replace('\u{1}', &value.to_string()))
                }
                (Some(first), Some(last)) => Some(format!("{first}{last}")),
                _ => None,
            };
        }
        self.pop_many(arguments)?;
        self.push_type(return_type(descriptor), at.pc());
        if (text.is_some() || is_tainted) && self.depth() > 0 {
            let result = self.item(0);
            let mut result = result.borrow_mut();
            result.constant = text.map(|text| Constant::string(&text));
            if is_tainted {
                result.injection = injection;
                result.special_kind = ServletRequestTainted;
            }
        }
        Ok(())
    }
}

fn concat_recipe<'a>(at: &At<'a>, bootstrap: u16) -> Result<&'a str> {
    let class = at.subject.class;
    let methods = class.attributes.iter().find_map(|attribute| match attribute {
        Attribute::BootstrapMethods(methods) => Some(methods),
        _ => None,
    });
    let (_, arguments) = methods.and_then(|m| m.get(usize::from(bootstrap))).ok_or(StackError)?;
    match class.constants.get(*arguments.first().ok_or(StackError)?)? {
        classfile::Constant::String(text) => Ok(class.constants.utf8(*text)?),
        _ => Err(StackError),
    }
}
