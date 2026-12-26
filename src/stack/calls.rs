//! Port of `OpcodeStack.processMethodCall`.

use std::rc::Rc;

use super::constant::Constant;
use super::factories::is_servlet_type;
use super::injection::HttpParameterInjection;
use super::item::{Item, ItemRef, Source};
use super::kind::SpecialKind::*;
use super::machine::OpcodeStack;
use super::operands::{argument_count, return_type, At, Result};
use super::strings::Appended;
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;

impl OpcodeStack {
    pub(super) fn call(&mut self, at: &At) -> Result<()> {
        let called = at.member()?;
        let MemberRef { class, name, descriptor } = called;
        let is_static = at.opcode() == op::INVOKESTATIC;
        let arguments = argument_count(descriptor);
        let top = (self.depth() > 0).then(|| self.item(0));

        if top.is_some() && is_boxing(called) {
            return self.box_or_unbox(at, return_type(descriptor));
        }
        let first_argument = usize::from(!is_static);
        for offset in first_argument..(first_argument + arguments).min(self.depth()) {
            let item = self.item(offset);
            let is_builder = matches!(
                &*item.borrow().signature,
                "Ljava/lang/StringBuilder;" | "Ljava/lang/StringBuffer;"
            );
            if is_builder {
                self.forget_constant(&item);
            }
        }
        let is_constructor = at.opcode() == op::INVOKESPECIAL && name == "<init>";
        let wraps_servlet_writer = is_constructor
            && class.starts_with("java/io")
            && class.ends_with("Writer")
            && arguments > 0
            && self.item_or_fail(arguments - 1)?.borrow().is_servlet_writer();
        let is_tainted = top.as_ref().is_some_and(|top| top.borrow().is_tainted());
        let injection = top.as_ref().and_then(|top| top.borrow().injection.clone());

        let mut appended = Appended::default();
        if matches!(class, "java/lang/StringBuffer" | "java/lang/StringBuilder") {
            appended = self.append(name, descriptor)?;
        } else if is_constructor && self.opens_for_appending(called)? {
            return self.mark_opened_for_appending(at, called);
        } else if at.opcode() == op::INVOKEINTERFACE && self.reads_request(at, called)?
            || is_static && self.call_factory(called)?
        {
            return Ok(());
        }

        self.push_result(at, called, !is_static)?;
        let Appended { text, is_unknown, is_tainted: taints, builder } = appended;
        if builder.as_ref().is_some_and(|builder| builder.borrow().is_newly_allocated()) {
            self.item_or_fail(0)?.borrow_mut().special_kind = NewlyAllocated;
        }
        if wraps_servlet_writer {
            self.item_or_fail(0)?.borrow_mut().special_kind = ServletOutput;
        }
        if (is_unknown || text.is_some() || taints) && self.depth() > 0 {
            let result = self.item(0);
            result.borrow_mut().constant = text.map(Constant::String);
            if !is_unknown && taints {
                result.borrow_mut().injection = injection;
                result.borrow_mut().special_kind = ServletRequestTainted;
            }
            if let Some(builder) = builder {
                let builder = builder.borrow().clone();
                let mut updated = result.borrow_mut();
                updated.register = builder.register;
                updated.source = builder.source;
                updated.injection = updated.injection.take().or(builder.injection);
                drop(updated);
                if builder.register >= 0 {
                    self.set_local(builder.register, result);
                }
            }
            return Ok(());
        }
        self.describe_result(at, called, top.as_ref(), injection.filter(|_| is_tainted), is_tainted)
    }

    /// Special kinds of values that well-known methods return.
    fn describe_result(
        &mut self,
        at: &At,
        called: MemberRef,
        top: Option<&ItemRef>,
        injection: Option<Rc<HttpParameterInjection>>,
        is_tainted: bool,
    ) -> Result<()> {
        let MemberRef { class, name, descriptor } = called;
        let is_static = at.opcode() == op::INVOKESTATIC;
        let constant = top.and_then(|top| top.borrow().constant.clone());
        let is_random = matches!(class, "java/util/Random" | "java/security/SecureRandom")
            && matches!((name, descriptor), ("nextInt", "()I") | ("nextLong", "()J"));
        let is_hash = at.opcode() == op::INVOKEVIRTUAL && (name, descriptor) == ("hashCode", "()I")
            || is_static
                && class == "java/lang/System"
                && (name, descriptor) == ("identityHashCode", "(Ljava/lang/Object;)I");
        if is_random {
            self.replace_top(|item| item.special_kind = RandomInt)?;
        } else if (name, descriptor) == ("size", "()I")
            && at.subject.classes.is_subtype(class, "java/util/Collection")
        {
            self.replace_top(|item| {
                if item.special_kind == NotSpecial {
                    item.special_kind = NonNegative;
                }
            })?;
        } else if let ("java/lang/String", 0, Some(Constant::String(text))) =
            (class, argument_count(descriptor), constant)
        {
            let result = match name {
                "length" => Some(Constant::Int(text.encode_utf16().count() as i32)),
                "trim" => Some(Constant::string(text.trim_matches(|c| c <= ' '))),
                "toString" | "intern" => Some(Constant::String(text)),
                _ => None,
            };
            if result.is_some() {
                self.replace_top(|item| item.constant = result)?;
            }
        } else if matches!(class, "java/lang/Math" | "java/lang/StrictMath") && name == "abs" {
            self.replace_top(|item| item.special_kind = item.special_kind.of_abs())?;
        } else if is_hash {
            self.replace_top(|item| item.special_kind = HashcodeInt)?;
        } else if is_tainted
            && (name.starts_with("encode") && is_servlet_type(class, &["HttpServletResponse"])
                || name == "trim" && class == "java/lang/String")
        {
            self.replace_top(|item| {
                item.special_kind = ServletRequestTainted;
                item.injection = injection;
            })?;
        }
        if !descriptor.ends_with(")V") {
            let source = Source::Method(at.called_method()?);
            self.replace_top(|item| item.source = Some(source))?;
        }
        let returns_argument = matches!(
            (class, name),
            ("java/util/Objects", "requireNonNull")
                | ("com/google/common/base/Preconditions", "checkNotNull")
        );
        if is_static && returns_argument && top.is_some_and(|t| t.borrow().is_initial_parameter) {
            self.item_or_fail(0)?.borrow_mut().is_initial_parameter = true;
        }
        Ok(())
    }

    fn box_or_unbox(&mut self, at: &At, signature: &str) -> Result<()> {
        let mut value = self.pop()?.borrow().cast(signature);
        if value.source.is_none() {
            value.source = Some(Source::Method(at.called_method()?));
        }
        if value.special_kind == NotSpecial {
            value.special_kind = match signature {
                "B" | "Ljava/lang/Boolean;" => SignedByte,
                "C" | "Ljava/lang/Character;" => NonNegative,
                _ => NotSpecial,
            };
        }
        self.push(value);
        Ok(())
    }

    fn opens_for_appending(&self, called: MemberRef) -> Result<bool> {
        Ok(match (called.class, called.descriptor) {
            (
                "java/io/FileOutputStream",
                "(Ljava/io/File;Z)V" | "(Ljava/lang/String;Z)V",
            ) => self.depth() > 3 && self.item(0).borrow().constant == Some(Constant::Int(1)),
            ("java/io/BufferedOutputStream", "(Ljava/io/OutputStream;)V") => {
                self.item_or_fail(0)?.borrow().special_kind == FileOpenedInAppendMode
                    && *self.item_or_fail(2)?.borrow().signature
                        == *"Ljava/io/BufferedOutputStream;"
            }
            _ => false,
        })
    }

    fn mark_opened_for_appending(&mut self, at: &At, called: MemberRef) -> Result<()> {
        self.pop_many(1 + argument_count(called.descriptor))?;
        let stream = self.item_or_fail(0)?;
        let mut stream = stream.borrow_mut();
        if stream.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';')) == Some(called.class)
        {
            stream.special_kind = FileOpenedInAppendMode;
            stream.source = Some(Source::Method(at.called_method()?));
            stream.pc = at.pc();
        }
        Ok(())
    }

    /// `pushByInvoke`
    fn push_result(&mut self, at: &At, called: MemberRef, has_receiver: bool) -> Result<()> {
        self.pop_many(argument_count(called.descriptor))?;
        if !has_receiver {
            self.push_type(return_type(called.descriptor), at.pc());
            return Ok(());
        }
        let receiver = self.pop()?;
        if called.name != "<init>" || !called.descriptor.ends_with(")V") {
            self.push_type(return_type(called.descriptor), at.pc());
        } else if self.depth() > 0 && self.item(0) == receiver {
            let source = Source::Method(at.called_method()?);
            self.replace_top(|item| {
                item.source = Some(source);
                item.pc = at.pc();
            })?;
        }
        Ok(())
    }

    /// `pushBySignature`
    pub(super) fn push_type(&mut self, signature: &str, pc: i32) {
        if signature != "V" {
            self.push(Item::new(signature).at_pc(pc));
        }
    }

    /// Changes a copy of the top item, leaving other slots that share it alone.
    fn replace_top(&mut self, change: impl FnOnce(&mut Item)) -> Result<()> {
        let mut item = self.pop()?.borrow().clone();
        change(&mut item);
        self.push(item);
        Ok(())
    }
}

fn is_boxing(called: MemberRef) -> bool {
    let primitive = match called.class {
        "java/lang/Integer" => "int",
        "java/lang/Long" => "long",
        "java/lang/Double" => "double",
        "java/lang/Short" => "short",
        "java/lang/Float" => "float",
        "java/lang/Boolean" => "boolean",
        "java/lang/Character" => "char",
        "java/lang/Byte" => "byte",
        _ => return false,
    };
    called.name == "valueOf" && !called.descriptor.contains("String")
        || called.name.strip_suffix("Value") == Some(primitive)
}
