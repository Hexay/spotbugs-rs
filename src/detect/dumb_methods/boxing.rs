use super::{Found, Spot};
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, MethodAnnotation, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::descriptor::{return_type, unboxed};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const JAVA_1_4: u16 = 48;
const JAVA_7: u16 = 51;
const TO_STRING: &str = "DM_BOXED_PRIMITIVE_TOSTRING";

/// Looks for values that are boxed only to call one method of the box.
#[derive(Default)]
pub struct Boxing<'a> {
    /// If that was the last instruction.
    last_call: Option<(MemberRef<'a>, bool)>,
    /// The box that the last instruction created.
    constructed: Option<&'a str>,
}

impl<'a> Boxing<'a> {
    pub fn check_last_call(&mut self, spot: &Spot<'_, 'a>,found: &mut Found) -> Result<()> {
        let call = spot.called.map(|called| (called, spot.at.instruction.is_static_call()));
        let last = std::mem::replace(&mut self.last_call, call);
        let (Some(last), Some(called)) = (last, spot.called) else { return Ok(()) };
        if spot.stack.is_jump_target(spot.at.pc()) {
            return Ok(());
        }
        let bug = match direct_call(last.0, called) {
            Some((kind, preferred)) => {
                Some(describe(spot, kind, HIGH_PRIORITY, without_lines(spot, preferred))?)
            }
            None if called.name == "compareTo" => check_comparison(spot, last, called)?,            None => None,
        };
        bug.into_iter().for_each(|bug| found.accumulate(spot, bug));
        Ok(())
    }

    pub fn check_constructed(&mut self, spot: &Spot<'_, 'a>,found: &mut Found) -> Result<()> {
        let constructed = self.constructed.take();
        let Some(called) = spot.called else { return Ok(()) };
        if spot.at.opcode() == op::INVOKESPECIAL && called.name == "<init>" {
            let takes = |primitive: &&str| called.descriptor[1..].starts_with(*primitive);
            self.constructed = unboxed(called.class).filter(takes).map(|_| called.class);
        } else if spot.calls(op::INVOKEVIRTUAL, constructed.unwrap_or_default(), "toString")
            && called.descriptor == "()Ljava/lang/String;"
        {
            let primitive = unboxed(called.class).unwrap_or_default();
            let descriptor = format!("({primitive})Ljava/lang/String;");
            let preferred = MemberRef { descriptor: &descriptor, ..called };
            let preferred = without_lines(spot, preferred);
            found.accumulate(spot, describe(spot, TO_STRING, NORMAL_PRIORITY, preferred)?);
        }
        Ok(())
    }
}

/// What should be called instead of these two methods.
fn direct_call(
    last: MemberRef,
    called: MemberRef,
) -> Option<(&'static str, MemberRef<'static>)> {
    let preferred = |class, name, descriptor| MemberRef { class, name, descriptor };
    let integer = "java/lang/Integer";
    if (called.class, called.name) == (integer, "toString")
        && (last.name, last.descriptor) == ("valueOf", "(I)Ljava/lang/Integer;")
    {
        return Some((TO_STRING, preferred(integer, "toString", "(I)Ljava/lang/String;")));
    }
    let is_parsed = match last.name {
        "<init>" => last.descriptor == "(Ljava/lang/String;)V",
        "valueOf" => {
            let returned = last.descriptor.strip_prefix("(Ljava/lang/String;)L");
            returned.and_then(|name| name.strip_suffix(';')) == Some(last.class)
        }
        _ => false,
    };
    if !is_parsed || called.class != last.class {
        return None;
    }
    // The original gives the wrong return type for floating point numbers.
    let parser = match (called.class, called.name) {
        ("java/lang/Integer", "intValue") => {
            preferred(integer, "parseInt", "(Ljava/lang/String;)I")
        }
        ("java/lang/Long", "longValue") => {
            preferred("java/lang/Long", "parseLong", "(Ljava/lang/String;)J")
        }
        ("java/lang/Double", "doubleValue") => {
            preferred("java/lang/Double", "parseDouble", "(Ljava/lang/String;)J")
        }
        ("java/lang/Float", "floatValue") => {
            preferred("java/lang/Float", "parseFloat", "(Ljava/lang/String;)J")
        }
        _ => return None,
    };
    Some(("DM_BOXED_PRIMITIVE_FOR_PARSING", parser))
}

/// `Integer.valueOf(a).compareTo(Integer.valueOf(b))`
fn check_comparison(
    spot: &Spot,
    (last, is_static): (MemberRef, bool),
    called: MemberRef,
) -> Result<Option<BugInstance>> {
    if last.name != "valueOf"
        || called.class != last.class
        || last.descriptor.starts_with("(Ljava/lang/String;")
    {
        return Ok(None);
    }
    let Some(primitive) = unboxed(called.class) else { return Ok(None) };
    let item = spot.stack.item(1);
    let item = item.borrow();
    let major = spot.method.class.class.major;
    let is_boxed_before = item.returned_by().is_some_and(|method: &MemberId| {
        (method.as_ref(), method.is_static) == (last, is_static)
            || return_type(&method.descriptor) == primitive
    });
    let is_primitive_field = item.field().is_some_and(|field| *field.descriptor == *primitive);
    if !is_boxed_before && !is_primitive_field
        || major < JAVA_7 && (major < JAVA_1_4 || !matches!(primitive, "D" | "F"))
    {
        return Ok(None);
    }
    let priority = match primitive {
        "Z" => LOW_PRIORITY,
        "B" => NORMAL_PRIORITY,
        _ => HIGH_PRIORITY,
    };
    let descriptor = format!("({primitive}{primitive})I");
    let preferred = MemberRef { class: called.class, name: "compare", descriptor: &descriptor };
    let preferred = spot.method.class.called_method(preferred, true);
    describe(spot, "DM_BOXED_PRIMITIVE_FOR_COMPARE", priority, preferred).map(Some)
}

/// The constructor of the original's `MethodAnnotation`, which does not look for lines.
fn without_lines(spot: &Spot, method: MemberRef) -> MethodAnnotation {
    MethodAnnotation { source_lines: None, ..spot.method.class.called_method(method, true) }
}

fn describe(
    spot: &Spot,
    kind: &str,
    priority: i32,
    preferred: MethodAnnotation,
) -> Result<BugInstance> {
    let mut bug = spot.bug(kind, priority);
    let role = MethodAnnotation::SHOULD_CALL_ROLE;
    bug.annotations.push(spot.called_method()?);
    bug.annotations.push(BugAnnotation::Method(MethodAnnotation { role, ..preferred }));
    Ok(bug)
}
