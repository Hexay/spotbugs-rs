//! Port of `UselessSubclassMethod`: methods that only pass on to the superclass or repeat an
//! interface.

use std::collections::HashSet;

use super::context::{
    is_synthetic, ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE,
    ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
};
use super::method_context::MethodContext;
use crate::analysis::MissingClass;
use crate::bugs::{BugInstance, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Member};
use crate::stack::{argument_types, return_type};

const ILOAD: u8 = 0x15;
const LLOAD: u8 = 0x16;
const FLOAD: u8 = 0x17;
const DLOAD: u8 = 0x18;
const LRETURN: u8 = 0xAD;
const FRETURN: u8 = 0xAE;
const DRETURN: u8 = 0xAF;

type Lookup<T> = std::result::Result<T, MissingClass>;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_abstract = |access: u16| access & ACC_ABSTRACT != 0;
    if is_abstract(class.class.access) && class.class.access & ACC_INTERFACE == 0 {
        let interfaces = class.shared.classes.all_interfaces(&class.class.name);
        let interfaces = bugs.check_class(interfaces).unwrap_or_default();
        let repeated = interfaces.iter().flat_map(|interface| &interface.methods);
        let repeated: HashSet<_> = repeated.map(|m| (&m.name, &m.descriptor)).collect();
        for method in class.class.methods.iter().filter(|m| is_abstract(m.access)) {
            if repeated.contains(&(&method.name, &method.descriptor)) {
                let mut bug = BugInstance::new("USM_USELESS_ABSTRACT_METHOD", LOW_PRIORITY);
                class.add_class_and_method(method, &mut bug);
                bugs.report(bug);
            }
        }
    }
    for method in class.methods_with_code() {
        let member = method.method;
        if matches!(&*member.name, "<init>" | "clone")
            || member.access & ACC_STATIC != 0
            || is_synthetic(member)
        {
            continue;
        }
        let Some(pc) = forwarding_call(&method)? else { continue };
        let overridden = bugs.check_class(overridden_method(class, member)).flatten();
        if let Some((superclass, overridden)) = overridden {
            let widens_access = member.access & ACC_PROTECTED != 0
                && package(&class.class.name) != package(&superclass);
            if has_same_attributes(member, &overridden) && !widens_access {
                bugs.report(method.bug_at("USM_USELESS_SUBCLASS_METHOD", LOW_PRIORITY, pc));
            }
        }
    }
    Ok(())
}

/// Where a method that does nothing else calls its super method with its own arguments.
fn forwarding_call(method: &MethodContext) -> Result<Option<usize>> {
    let instructions: Vec<_> = method.instructions().collect::<Result<_>>()?;
    let mut rest = instructions.iter();
    if !rest.next().is_some_and(|first| first.opcode == op::ALOAD_0) {
        return Ok(None);
    }
    let descriptor = &method.method.descriptor;
    let mut register = 1;
    for argument in argument_types(descriptor) {
        let (load, size) = match argument.as_bytes()[0] {
            b'L' | b'[' => (op::ALOAD, 1),
            b'D' => (DLOAD, 2),
            b'F' => (FLOAD, 1),
            b'I' | b'Z' | b'S' | b'C' => (ILOAD, 1),
            b'J' => (LLOAD, 2),
            // The original forgets about bytes.
            _ => return Ok(None),
        };
        // The short forms come in groups of four after the last long form.
        let short_load = op::ALOAD + 1 + 4 * (load - ILOAD) + register.min(3) as u8;
        let expected = if register <= 3 { short_load } else { load };
        let is_expected = rest
            .next()
            .is_some_and(|i| i.opcode == expected && i.register() == Some(register));
        if !is_expected {
            return Ok(None);
        }
        register += size;
    }
    let Some(call) = rest.next().filter(|i| i.opcode == op::INVOKESPECIAL) else {
        return Ok(None);
    };
    let called = method.member(call)?;
    let expected_return = match return_type(descriptor).as_bytes()[0] {
        b'V' => op::RETURN,
        b'L' | b'[' => op::ARETURN,
        b'D' => DRETURN,
        b'F' => FRETURN,
        b'J' => LRETURN,
        _ => op::IRETURN,
    };
    let is_forwarding = called.name == method.method.name
        && called.descriptor == descriptor
        && rest.next().is_some_and(|last| last.opcode == expected_return)
        && rest.next().is_none();
    Ok(is_forwarding.then_some(call.pc))
}

/// The first method with the same name and arguments in the superclasses, with the name of the
/// direct superclass.
fn overridden_method(class: &ClassContext, method: &Member) -> Lookup<Option<(String, Member)>> {
    let classes = &class.shared.classes;
    let Some(direct) = classes.superclass(class.class)? else { return Ok(None) };
    let name = direct.name.clone();
    let mut next = Some(direct);
    while let Some(class) = next {
        let is_same = |m: &&Member| {
            m.name == method.name
                && argument_types(&m.descriptor).eq(argument_types(&method.descriptor))
        };
        if let Some(found) = class.methods.iter().find(is_same) {
            return Ok(Some((name, found.clone())));
        }
        next = classes.superclass(&class)?;
    }
    Ok(None)
}

/// Annotated methods always are different.
fn has_same_attributes(method: &Member, overridden: &Member) -> bool {
    const ACCESS: u16 = ACC_PRIVATE | ACC_PROTECTED | ACC_PUBLIC | ACC_FINAL;
    !has_annotations(method)
        && !has_annotations(overridden)
        && method.access & ACCESS == overridden.access & ACCESS
}

fn has_annotations(method: &Member) -> bool {
    method.attributes.iter().any(|attribute| match attribute {
        Attribute::Other { name, data } => {
            matches!(&**name, "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations")
                && !data.starts_with(&[0, 0])
        }
        _ => false,
    })
}

fn package(class: &str) -> &str {
    class.rsplit_once('/').map_or("", |(package, _)| package)
}
