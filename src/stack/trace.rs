//! The trace that the original prints with `-Docstack.debug=true`, for comparing the two.
//! Set `SPOTBUGS_STACK_TRACE` to get it.

use std::fmt;
use std::sync::OnceLock;

use super::constant::Constant;
use super::item::{Item, Items, Source};
use super::machine::OpcodeStack;
use super::operands::{At, Subject};
use crate::analysis::MemberId;
use crate::bugs::method_source_form;

fn is_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("SPOTBUGS_STACK_TRACE").is_some())
}

pub fn method(subject: &Subject) {
    if is_enabled() {
        let method = subject.method;
        println!(" --- {} {} {}", subject.class.name, method.name, method.descriptor);
    }
}

pub fn instruction(at: &At, stack: &OpcodeStack) {
    if !is_enabled() {
        return;
    }
    println!("{:4}: {stack}", at.pc());
}

/// `OpcodeStack.toString`
impl fmt::Display for OpcodeStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_top {
            return f.write_str("TOP");
        }
        write!(f, "{}::{}", List(&self.stack), List(&self.locals))
    }
}

struct List<'a>(&'a Items);

impl fmt::Display for List<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let items = self.0.iter().map(|item| match item {
            Some(item) => item.borrow().to_string(),
            None => "null".to_owned(),
        });
        write!(f, "[{}]", items.collect::<Vec<_>>().join(", "))
    }
}

/// `Item.toString`
impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "< {}", self.signature)?;
        if let Some(label) = self.special_kind.label() {
            write!(f, ", {label}")?;
        }
        match &self.constant {
            Some(Constant::String(text)) => write!(f, ", \"{text}\"")?,
            Some(constant) => write!(f, ", {constant}")?,
            None => {}
        }
        match &self.source {
            Some(Source::Field(field)) => {
                f.write_str(", ")?;
                if !matches!(self.field_loaded_from_register, -1 | i32::MAX) {
                    write!(f, "{}:", self.field_loaded_from_register)?;
                }
                f.write_str(&member_name(field, " "))?;
            }
            Some(Source::Method(method)) => {
                let name = match method.is_resolved {
                    true => member_name(method, ""),
                    false => method_source_form(&method.class, &method.name, &method.descriptor),
                };
                write!(f, ", return value from {name}")?;
            }
            None => {}
        }
        if self.is_initial_parameter {
            f.write_str(", IP")?;
        }
        if self.is_null {
            f.write_str(", isNull")?;
        }
        if self.register != -1 {
            write!(f, ", r{}", self.register)?;
        }
        if self.could_be_zero() && !self.is_zero() {
            f.write_str(", cbz")?;
        }
        f.write_str(" >")
    }
}

/// Only resolved members are shown with their descriptor.
fn member_name(member: &MemberId, separator: &str) -> String {
    let name = format!("{}.{}", member.class.replace('/', "."), member.name);
    if !member.is_resolved {
        return name;
    }
    let modifier = if member.is_static { "static " } else { "" };
    format!("{modifier}{name}{separator}{}", member.descriptor)
}
