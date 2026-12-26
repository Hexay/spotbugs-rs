//! Port of the part of `FindSqlInjection` that looks at how a method puts its strings together.

use super::method_context::MethodContext;
use crate::cfg::{Cfg, EdgeKind, Instruction, Loadable, Location, Operand};
use crate::classfile::instructions::op;
use crate::classfile::{Attribute, Constant};
use crate::dataflow::{MethodAnalyses, Result};
use crate::types::Type;

/// The lowest position at which something was seen.
#[derive(Clone, Copy)]
pub struct FirstSeen(i32);

pub struct StringAppends {
    pub open_quote: FirstSeen,
    pub close_quote: FirstSeen,
    pub comma: FirstSeen,
    pub append: FirstSeen,
    pub unsafe_append: FirstSeen,
    pub taint: FirstSeen,
    pub serious_taint: FirstSeen,
}

impl FirstSeen {
    const NEVER: Self = Self(i32::MAX);

    pub fn is_seen(self, position: i32) -> bool {
        self.0 <= position
    }

    fn see(&mut self, position: i32) {
        self.0 = self.0.min(position);
    }
}

/// The original throws an exception.
// TODO: log it.
pub struct Failure;

impl StringAppends {
    /// `getStringAppendState`
    pub fn of_method(
        method: &MethodContext,
        analyses: &MethodAnalyses,
    ) -> std::result::Result<Self, Failure> {
        let mut this = Self {
            open_quote: FirstSeen::NEVER,
            close_quote: FirstSeen::NEVER,
            comma: FirstSeen::NEVER,
            append: FirstSeen::NEVER,
            unsafe_append: FirstSeen::NEVER,
            taint: FirstSeen::NEVER,
            serious_taint: FirstSeen::NEVER,
        };
        let (parameters, _) = method.method.descriptor.split_once(')').ok_or(Failure)?;
        if parameters.contains("java/lang/String") {
            this.taint.see(0);
        }
        let cfg = &analyses.cfg;
        for at in cfg.locations() {
            let instruction = cfg.code.instruction(at.handle);
            let position = cfg.code.position(at.handle);
            if let Some(text) = loaded_string(instruction) {
                let text = java_trim(text);
                if text.starts_with(',') || text.ends_with(',') {
                    this.comma.see(position);
                }
                this.see_close_quote(text, position);
                if is_open_quote(text) {
                    this.open_quote.see(position);
                }
                continue;
            }
            let is_concat = is_concatenation(instruction);
            if is_concat || is_append(instruction) {
                this.append.see(position);
                if previous_location(cfg, at).is_some_and(|before| !is_safe_value(cfg, before)) {
                    this.unsafe_append.see(position);
                }
                if is_concat {
                    this.see_recipe(&recipe(method, instruction).ok_or(Failure)?, position);
                }
            } else if instruction.is_call() {
                this.see_call(analyses, at, position);
            } else if instruction.opcode == op::GETFIELD {
                let field = instruction.reference();
                if field.is_some_and(|field| field.descriptor.contains("java/lang/String")) {
                    this.taint.see(position);
                }
            }
        }
        Ok(this)
    }

    fn see_close_quote(&mut self, text: &str, position: i32) {
        if is_close_quote(text) && self.open_quote.is_seen(position) {
            self.close_quote.see(position);
        }
    }

    /// Only looks at the text around the first argument.
    fn see_recipe(&mut self, recipe: &str, position: i32) {
        let Some((before, after)) = recipe.split_once('\u{1}') else { return };
        let [before, after] = [before, after].map(java_trim);
        if [before, after].iter().any(|text| text.starts_with(',') || text.ends_with(',')) {
            self.comma.see(position);
        }
        if is_open_quote(before) {
            self.open_quote.see(position);
        }
        self.see_close_quote(after, position);
    }

    fn see_call(&mut self, analyses: &MethodAnalyses, at: Location, position: i32) {
        let instruction = analyses.cfg.code.instruction(at.handle);
        let Some(called) = instruction.reference() else { return };
        let returned = called.descriptor.split_once(')').map_or("", |(_, returned)| returned);
        if !returned.contains("java/lang/String") {
            return;
        }
        if (called.class, called.name, called.descriptor)
            == ("java/lang/String", "valueOf", "(Ljava/lang/Object;)Ljava/lang/String;")
        {
            if !converts_string(analyses, at).unwrap_or(false) {
                self.taint.see(position);
            }
            return;
        }
        let is_harmless = called.class.starts_with("java/lang/String")
            || matches!(
                called.class.strip_prefix("java/lang/"),
                Some("Long" | "Integer" | "Float" | "Double" | "Short" | "Byte" | "Character")
            )
            || is_conversion(called.name);
        if is_harmless {
            return;
        }
        let is_servlet =
            ["javax/servlet", "jakarta/servlet"].iter().any(|p| called.class.starts_with(p));
        if is_servlet && called.name.starts_with("get") {
            self.serious_taint.see(position);
        }
        self.taint.see(position);
    }
}

/// Whether the argument is a string anyway, or the call unreachable.
fn converts_string(analyses: &MethodAnalyses, at: Location) -> Result<bool> {
    let frame = analyses.types()?.at(at)?;
    if !frame.is_valid() {
        return Ok(true);
    }
    let kind = &frame.peek()?.kind;
    Ok(matches!(kind, Type::Top) || kind.descriptor() == "Ljava/lang/String;")
}

fn loaded_string(instruction: &Instruction) -> Option<&str> {
    match &instruction.operand {
        Operand::Constant { value: Loadable::String(text), .. } => Some(text),
        _ => None,
    }
}

fn is_append(instruction: &Instruction) -> bool {
    let called = instruction.reference().filter(|_| instruction.opcode == op::INVOKEVIRTUAL);
    called.is_some_and(|called| {
        called.name == "append"
            && called.class.starts_with("java/lang/StringB")
            && called.descriptor[1..].starts_with(['[', 'L'])
    })
}

fn is_concatenation(instruction: &Instruction) -> bool {
    matches!(&instruction.operand, Operand::Dynamic { name, .. } if &**name == "makeConcatWithConstants")
}

/// The first argument of the bootstrap method.
fn recipe(method: &MethodContext, instruction: &Instruction) -> Option<String> {
    let class = method.class.class;
    let Operand::Dynamic { index, .. } = &instruction.operand else { return None };
    let Ok(Constant::InvokeDynamic { bootstrap, .. }) = class.constants.get(*index) else {
        return None;
    };
    let mut attributes = class.attributes.iter();
    let methods = attributes.find_map(|attribute| match attribute {
        Attribute::BootstrapMethods(methods) => Some(methods),
        _ => None,
    });
    let (_, arguments) = methods?.get(usize::from(*bootstrap))?;
    let Ok(Constant::String(text)) = class.constants.get(*arguments.first()?) else { return None };
    class.constants.utf8(*text).ok().map(str::to_owned)
}

pub fn is_safe_value(cfg: &Cfg, at: Location) -> bool {
    let instruction = cfg.code.instruction(at.handle);
    match instruction.opcode {
        op::LDC | op::LDC_W | op::GETSTATIC => true,
        op::AALOAD => {
            let index = previous_location(cfg, at);
            let array = index.and_then(|index| previous_location(cfg, index));
            array.map(|array| cfg.code.instruction(array.handle)).is_some_and(|array| {
                array.opcode == op::GETSTATIC
                    && array.reference().is_some_and(|f| f.descriptor == "[Ljava/lang/String;")
            })
        }
        _ if instruction.is_call() => {
            instruction.reference().is_some_and(|called| is_conversion(called.name))
        }
        _ => false,
    }
}

fn is_conversion(name: &str) -> bool {
    name.starts_with("to") && name.ends_with("String") && name.encode_utf16().count() > 8
}

fn previous_location(cfg: &Cfg, at: Location) -> Option<Location> {
    let mut handle = at.handle;
    while let Some(previous) = cfg.code.previous(handle) {
        if cfg.code.instruction(previous).opcode != op::NOP {
            return Some(Location { handle: previous, ..at });
        }
        handle = previous;
    }
    let mut block = at.block;
    loop {
        block = cfg.predecessor(block, EdgeKind::FallThrough)?;
        if let Some(handle) = cfg.block(block).last() {
            return Some(Location { handle, block });
        }
    }
}

fn java_trim(text: &str) -> &str {
    text.trim_matches(|c| c <= ' ')
}

fn is_open_quote(text: &str) -> bool {
    // The `$` of the pattern also matches before these.
    let text = text.strip_suffix(['\u{85}', '\u{2028}', '\u{2029}']).unwrap_or(text);
    let before = text.strip_suffix('\'').map(|before| before.chars().next_back());
    before.is_some_and(|last| !last.is_some_and(|c| c.is_ascii_alphanumeric()))
}

fn is_close_quote(text: &str) -> bool {
    let after = text.strip_prefix('\'').map(|after| after.chars().next());
    after.is_some_and(|first| !first.is_some_and(|c| c.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_quotes() {
        assert!(is_open_quote("name = '") && is_open_quote("'"));
        assert!(!is_open_quote("it'") && !is_open_quote("' "));
        assert!(is_close_quote("' and") && is_close_quote("'"));
        assert!(!is_close_quote("'s") && !is_close_quote(""));
    }
}
