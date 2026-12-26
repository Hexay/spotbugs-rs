//! Port of `CheckCalls`, which prints what each call may run.

use super::context::ClassContext;
use super::method_context::MethodContext;
use super::method_text::describe_method;
use crate::analysis::{Classes, FoundMethod, MissingClass};
use crate::bugs::{method_source_form, BugReporter};
use crate::cfg::{Instruction, Operand};
use crate::classfile::instructions::op;
use crate::classfile::{reader, ClassFile, ConstantPool, Member, MemberRef};
use crate::dataflow::{AnalysisError, Result};
use crate::java::LINE_END;

const OBJECT: &str = "java/lang/Object";

macro_rules! print_line {
    ($($argument:tt)*) => {
        print!("{}{LINE_END}", format_args!($($argument)*))
    };
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let mut constants = class.class.constants.clone();
    for method in class.methods_with_code() {
        let member = method.method;
        let name = method_source_form(&class.class_name, &member.name, &member.descriptor);
        print_line!("Analyzing {name}");
        // TODO: log errors other than missing classes.
        let _ = list_calls(&method, &mut constants, bugs);
    }
    Ok(())
}

fn list_calls(
    method: &MethodContext,
    constants: &mut ConstantPool,
    bugs: &BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    let code = analyses.cfg.code.with_added_constants(constants);
    let classes = analyses.knowledge().classes;
    let missing = |class| {
        bugs.report_missing_class(class);
        AnalysisError::Skipped
    };
    for at in analyses.cfg.locations() {
        let call = code.instruction(at.handle);
        if !call.is_call() {
            continue;
        }
        print_line!("\n{}\n", "*".repeat(55));
        print_line!("Method invocation: {}", code.describe(at.handle));
        let called = called_method(call);
        let form = method_source_form(called.class, called.name, called.descriptor);
        print_line!("\tInvoking: {form}");
        let class = if called.class.starts_with('[') { OBJECT } else { called.class };
        match find_prototype(call, MemberRef { class, ..called }, classes).map_err(missing)? {
            None => print_line!("\tUnknown prototype method"),
            Some(found) => {
                let class = found.id.class.replace('/', ".");
                let text = describe_method(&found.class, found.member());
                print_line!("\tPrototype method: class={class}, method={text}");
            }
        }
        let types = analyses.types()?;
        let targets = types.analysis.concrete_call_targets(call, &types.at(at)?);
        let form = |target: &FoundMethod| {
            let Member { name, descriptor, .. } = target.member();
            method_source_form(&target.id.class, name, descriptor)
        };
        let targets: Vec<String> = targets.map_err(missing)?.iter().map(form).collect();
        print_line!("\tTarget method set: [{}]", targets.join(", "));
    }
    Ok(())
}

/// The class of a dynamic call is its name.
fn called_method(call: &Instruction) -> MemberRef<'_> {
    match &call.operand {
        Operand::Dynamic { name, descriptor, .. } => MemberRef { class: name, name, descriptor },
        _ => call.reference().expect("a call has a method"),
    }
}

/// `Hierarchy.findInvocationLeastUpperBound`. A method that an interface inherits is not found.
fn find_prototype(
    call: &Instruction,
    called: MemberRef,
    classes: &Classes,
) -> std::result::Result<Option<FoundMethod>, MissingClass> {
    if call.opcode == op::INVOKEDYNAMIC {
        return Ok(None);
    }
    let mut class = classes.java_class(called.class)?;
    loop {
        let found = FoundMethod::by_name(&class, called.name, called.descriptor);
        if found.is_some() || call.opcode == op::INVOKESPECIAL {
            return Ok(found);
        }
        if call.opcode == op::INVOKEINTERFACE {
            load_interfaces(&class, called, classes)?;
            return Ok(None);
        }
        match classes.superclass(&class)? {
            Some(superclass) => class = superclass,
            None => return Ok(None),
        }
    }
}

/// The search of the original stops at the method, but does not return it.
fn load_interfaces(
    class: &ClassFile,
    called: MemberRef,
    classes: &Classes,
) -> std::result::Result<(), MissingClass> {
    for interface in classes.interfaces(class)? {
        if FoundMethod::by_name(&interface, called.name, called.descriptor).is_some() {
            return Ok(());
        }
        load_interfaces(&interface, called, classes)?;
    }
    Ok(())
}
