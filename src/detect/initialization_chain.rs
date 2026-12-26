//! Port of `InitializationChain`: static initializers that use fields or classes too early.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use super::context::{ClassContext, Shared};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, FieldAnnotation, MethodAnnotation, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

type Fields = HashSet<Rc<MemberId>>;

/// The classes that each static initializer uses, all names dotted.
type Requirements = BTreeMap<String, BTreeSet<String>>;

/// A constructor call in the static initializer, for a constructor that reads static fields.
struct Construction<'a> {
    constructor: MemberRef<'a>,
    pc: usize,
    stored_in: Option<Rc<MemberId>>,
}

pub fn visit(
    class_requires: &mut Requirements,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    let mut read_by: HashMap<&str, Fields> = HashMap::new();
    for method in class.methods_with_code().filter(|m| m.method.name == "<init>") {
        read_by.insert(&method.method.descriptor, own_static_reads(&method)?);
    }
    for method in class.methods_with_code().filter(|m| m.method.name == "<clinit>") {
        report_early_instances(&method, &read_by, bugs)?;
        let requires = required_classes(&method)?;
        if !requires.is_empty() {
            class_requires.insert(class.class_name.clone(), requires);
        }
    }
    Ok(())
}

fn is_own(method: &MethodContext, member: &MemberRef) -> bool {
    member.class == method.class.class.name
}

fn own_static_reads(method: &MethodContext) -> Result<Fields> {
    let mut read = Fields::new();
    for instruction in method.instructions() {
        let instruction = instruction?;
        if instruction.opcode == op::GETSTATIC && is_own(method, &method.member(&instruction)?) {
            read.extend(method.found_field(&instruction)?.map(|field| field.id));
        }
    }
    Ok(read)
}

fn report_early_instances(
    method: &MethodContext,
    read_by: &HashMap<&str, Fields>,
    bugs: &mut BugReporter,
) -> Result<()> {
    let mut constructions: Vec<Construction> = Vec::new();
    let mut constructors = HashSet::new();
    let mut warned = Fields::new();
    let mut is_just_constructed = false;
    for instruction in method.instructions() {
        let instruction = instruction?;
        let was_constructed = std::mem::take(&mut is_just_constructed);
        match instruction.opcode {
            op::INVOKESPECIAL => {
                let constructor = method.member(&instruction)?;
                if constructor.name == "<init>"
                    && is_own(method, &constructor)
                    && constructors.insert(constructor.descriptor)
                    && read_by.get(constructor.descriptor).is_some_and(|read| !read.is_empty())
                {
                    let pc = instruction.pc;
                    constructions.push(Construction { constructor, pc, stored_in: None });
                    is_just_constructed = true;
                }
            }
            op::PUTSTATIC if is_own(method, &method.member(&instruction)?) => {
                let Some(field) = method.found_field(&instruction)? else { continue };
                if let Some(last) = constructions.last_mut().filter(|_| was_constructed) {
                    last.stored_in = Some(field.id.clone());
                }
                let reads = |c: &&Construction| {
                    read_by.get(c.constructor.descriptor).is_some_and(|r| r.contains(&field.id))
                };
                let Some(early) = constructions.iter().find(reads) else { continue };
                if warned.insert(field.id.clone()) {
                    bugs.report(describe(method, early, &instruction)?);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn describe(
    method: &MethodContext,
    early: &Construction,
    assignment: &Instruction,
) -> Result<BugInstance> {
    let class = method.class;
    let field = |field: MemberRef, role| {
        BugAnnotation::Field(FieldAnnotation { role, ..class.referenced_field(field, true) })
    };
    let mut bug = method.bug("SI_INSTANCE_BEFORE_FINALS_ASSIGNED", NORMAL_PRIORITY);
    let stored_in = early.stored_in.as_ref();
    bug.annotations.extend(stored_in.map(|id| field(id.as_ref().as_ref(), FieldAnnotation::STORED_ROLE)));
    bug.annotations.push(BugAnnotation::Method(MethodAnnotation {
        role: MethodAnnotation::CONSTRUCTOR_ROLE,
        ..class.called_method(early.constructor, false)
    }));
    let assigned = method.member(assignment)?;
    bug.annotations.push(field(assigned, FieldAnnotation::LOADED_FROM_ROLE));
    method.add_line(early.pc, &mut bug);
    Ok(bug)
}

fn required_classes(method: &MethodContext) -> Result<BTreeSet<String>> {
    let constants = &method.class.class.constants;
    let mut requires = BTreeSet::new();
    for instruction in method.instructions() {
        let instruction = instruction?;
        let used = match instruction.opcode {
            op::PUTSTATIC | op::GETSTATIC | op::INVOKESTATIC => method.member(&instruction)?.class,
            op::NEW => constants.class_name(instruction.index())?,
            _ => continue,
        };
        // Uses at the very end of the initializer are ignored.
        if instruction.pc + 6 < method.code.bytecode.len() {
            requires.insert(used.replace('/', "."));
        }
    }
    requires.remove(&method.class.class_name);
    Ok(requires)
}

pub fn report(class_requires: &mut Requirements, shared: &Shared, bugs: &mut BugReporter) {
    for _ in 0..8 {
        extend_requirements(class_requires);
    }
    for (class, required) in &*class_requires {
        for other in required.iter().filter(|other| *other > class) {
            if class_requires.get(other).is_some_and(|required| required.contains(class)) {
                let mut bug = BugInstance::new("IC_INIT_CIRCULARITY", NORMAL_PRIORITY);
                let names = [class, other].into_iter();
                bug.annotations.extend(names.filter_map(|name| shared.class_annotation(name)));
                bugs.report(bug);
            }
        }
    }
}

/// Adds the requirements of required classes and drops classes that require nothing.
fn extend_requirements(class_requires: &mut Requirements) {
    let classes: Vec<String> = class_requires.keys().cloned().collect();
    for class in &classes {
        let direct = class_requires[class].iter().filter(|name| class_requires.contains_key(*name));
        let all: BTreeSet<String> = direct
            .flat_map(|name| std::iter::once(name).chain(&class_requires[name]))
            .filter(|name| class_requires.contains_key(*name))
            .cloned()
            .collect();
        class_requires.insert(class.clone(), all);
    }
    class_requires.retain(|_, required| !required.is_empty());
}
