//! Port of `OverridingMethodsMustInvokeSuperDetector`.

use super::context::{ClassContext, ACC_ABSTRACT, ACC_PRIVATE, ACC_STATIC, ACC_SYNTHETIC};
use crate::bugs::{BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member};
use crate::stack::argument_types;

const ANNOTATION: &str = "Ljavax/annotation/OverridingMethodsMustInvokeSuper;";
const ACC_BRIDGE: u16 = 0x0040;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let overriding = method.method;
        if overriding.access & (ACC_STATIC | ACC_PRIVATE | ACC_SYNTHETIC) != 0 {
            continue;
        }
        let signature = overridden_signature(class.class, overriding)?;
        if !must_invoke_super(class, &overriding.name, signature, bugs) {
            continue;
        }
        let mut invokes_super = false;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::INVOKESPECIAL {
                let called = class.class.constants.member(at.instruction.index())?;
                invokes_super |= class.class.superclass.as_deref() == Some(called.class)
                    && called.name == overriding.name
                    && called.descriptor == signature;
            }
        }
        if !invokes_super {
            let mut bug = method.bug("OVERRIDING_METHODS_MUST_INVOKE_SUPER", NORMAL_PRIORITY);
            let message = "Method must invoke override method in superclass";
            bug.annotations.push(BugAnnotation::string(message));
            bugs.report(bug);
        }
    }
    Ok(())
}

/// Whether the nearest implementation in a superclass has the annotation.
fn must_invoke_super(
    class: &ClassContext,
    name: &str,
    signature: &str,
    bugs: &BugReporter,
) -> bool {
    let classes = &class.shared.classes;
    let mut next = classes.superclass(class.class);
    while let Some(superclass) = bugs.check_class(next).flatten() {
        let implementation = superclass.methods.iter().find(|m| {
            m.name == name
                && m.descriptor == signature
                && m.access & (ACC_STATIC | ACC_PRIVATE) == 0
        });
        if let Some(method) = implementation.filter(|m| m.access & ACC_ABSTRACT == 0) {
            let superclass = ClassContext::new(&superclass, class.shared);
            let annotations = superclass.java_annotations(&method.attributes);
            return annotations.iter().any(|a| a.descriptor == ANNOTATION);
        }
        next = classes.superclass(&superclass);
    }
    false
}

/// The signature of the bridge method that calls this one, else its own.
fn overridden_signature<'a>(class: &'a ClassFile, method: &'a Member) -> Result<&'a str> {
    let bridges = class.methods.iter().filter(|m| m.name == method.name);
    let mut signature = method.descriptor.as_str();
    for bridge in bridges.filter(|m| m.access & ACC_BRIDGE != 0) {
        if bridged_signature(class, bridge)? == Some(&method.descriptor) {
            signature = &bridge.descriptor;
        }
    }
    Ok(signature)
}

fn bridged_signature<'a>(class: &'a ClassFile, bridge: &Member) -> Result<Option<&'a str>> {
    if let Some(code) = bridge.code().filter(|_| bridge.access & ACC_SYNTHETIC != 0) {
        for instruction in Instructions::new(&code.bytecode) {
            let instruction = instruction?;
            if !matches!(instruction.opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                continue;
            }
            let called = class.constants.member(instruction.index())?;
            if called.name == bridge.name {
                if called.descriptor != bridge.descriptor {
                    return Ok(Some(called.descriptor));
                }
                break;
            }
        }
    }
    let same_arguments = class.methods.iter().rfind(|m| {
        m.name == bridge.name
            && m.access & ACC_BRIDGE == 0
            && argument_types(&m.descriptor).eq(argument_types(&bridge.descriptor))
    });
    Ok(same_arguments.map(|m| m.descriptor.as_str()))
}
