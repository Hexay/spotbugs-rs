//! Port of `CovariantArrayAssignment`.

use super::context::{ClassContext, ACC_ABSTRACT, ACC_INTERFACE, ACC_PROTECTED, ACC_PUBLIC};
use super::method_context::MethodContext;
use crate::analysis::bridged_method;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{return_type, At, Item, StackScan};

const IGNORE_PRIORITY: i32 = 5;

/// Where an array goes, with the type that is declared there.
struct Target {
    kind: &'static str,
    descriptor: String,
    priority: i32,
    field: Option<BugAnnotation>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let bug = match at.opcode() {
                op::PUTFIELD | op::PUTSTATIC | op::ARETURN | op::ISTORE..=op::ASTORE_3 => {
                    assignment(&method, &at, &scan.stack.item(0).borrow())?
                }
                op::AASTORE => element_store(&method, &at, &scan),
                _ => None,
            };
            if let Some(bug) = bug {
                found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn assignment(method: &MethodContext, at: &At, value: &Item) -> Result<Option<BugInstance>> {
    let element = value.signature.strip_prefix("[L").and_then(|s| s.strip_suffix(';'));
    let Some(element) = element else { return Ok(None) };
    if value.is_null || !value.is_newly_allocated() || value.is_zero() {
        return Ok(None);
    }
    let Some(target) = target(method, at)? else { return Ok(None) };
    let Some(expected) = target.descriptor.strip_prefix("[L").and_then(|s| s.strip_suffix(';'))
    else {
        return Ok(None);
    };
    if element == expected {
        return Ok(None);
    }
    let is_harmless = target.priority == NORMAL_PRIORITY
        && all_implementations_extend(method.class, expected, element);
    let priority = if is_harmless { LOW_PRIORITY } else { target.priority };
    let mut bug = method.bug(target.kind, priority);
    bug.annotations.extend(method.class.found_and_expected(&value.signature, &target.descriptor));
    bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(at.instruction.pc)));
    bug.annotations.extend(method.value_source(value, at.instruction.pc));
    bug.annotations.extend(target.field);
    Ok(Some(bug))
}

fn target(method: &MethodContext, at: &At) -> Result<Option<Target>> {
    const VISIBLE: u16 = ACC_PUBLIC | ACC_PROTECTED;
    let class = method.class;
    let priority = |is_visible| if is_visible { NORMAL_PRIORITY } else { LOW_PRIORITY };
    Ok(Some(match at.opcode() {
        op::PUTFIELD | op::PUTSTATIC => {
            let field = method.member(&at.instruction)?;
            let is_static = at.opcode() == op::PUTSTATIC;
            let shared = class.shared;
            let known = shared.stack.members.field_with_access(&shared.classes, field, is_static);
            // The original only knows the modifiers if the field is not inherited.
            let is_visible = known.id.is_resolved
                && known.id.class == field.class
                && known.access & VISIBLE != 0
                && has_source_access(class, field.class, ACC_PUBLIC);
            Target {
                kind: "CAA_COVARIANT_ARRAY_FIELD",
                descriptor: field.descriptor.to_owned(),
                priority: priority(is_visible),
                field: Some(BugAnnotation::Field(class.referenced_field(field, is_static))),
            }
        }
        op::ARETURN => {
            let mut bridges = class.class.methods.iter();
            let is_target = |bridge| {
                bridged_method(class.class, bridge)
                    .is_some_and(|to| std::ptr::eq(to, method.method))
            };
            if bridges.any(is_target) {
                return Ok(None);
            }
            let descriptor = return_type(&method.method.descriptor);
            let is_visible = descriptor != "[Ljava/lang/Object;"
                && method.method.access & VISIBLE != 0
                && class.class.source_access() & ACC_PUBLIC != 0;
            Target {
                kind: "CAA_COVARIANT_ARRAY_RETURN",
                descriptor: descriptor.to_owned(),
                priority: priority(is_visible),
                field: None,
            }
        }
        _ => {
            let register = at.instruction.register();
            let variables = method.code.local_variables().unwrap_or_default();
            let next_pc = at.instruction.next_pc();
            let variable = variables.iter().find(|variable| {
                let start = usize::from(variable.start_pc);
                Some(variable.index) == register
                    && (start..start + usize::from(variable.length)).contains(&next_pc)
            });
            let Some(variable) = variable else { return Ok(None) };
            Target {
                kind: "CAA_COVARIANT_ARRAY_LOCAL",
                descriptor: variable.descriptor.clone(),
                priority: LOW_PRIORITY,
                field: None,
            }
        }
    }))
}

fn element_store(method: &MethodContext, at: &At, scan: &StackScan) -> Option<BugInstance> {
    let (value, array) = (scan.stack.item(0), scan.stack.item(2));
    let (value, array) = (value.borrow(), array.borrow());
    if value.is_null || &*value.signature == "Ljava/lang/Object;" {
        return None;
    }
    let element = array.signature.strip_prefix("[L")?.strip_suffix(';')?;
    let stored = value.signature.strip_prefix('L')?.strip_suffix(';')?;
    let class = method.class;
    let classes = &class.shared.classes;
    if classes.is_known_subtype(stored, element).ok()? {
        return None;
    }
    let priority = if !classes.is_known_subtype(element, stored).ok()? {
        HIGH_PRIORITY
    } else if all_implementations_extend(class, stored, element) {
        IGNORE_PRIORITY
    } else {
        NORMAL_PRIORITY
    };
    let mut bug = method.bug("CAA_COVARIANT_ARRAY_ELEMENT_STORE", priority);
    bug.annotations.extend(class.found_and_expected(&value.signature, &format!("L{element};")));
    let pc = at.instruction.pc;
    bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(pc)));
    bug.annotations.extend(method.value_source(&value, pc));
    bug.annotations.extend(method.value_source(&array, pc));
    Some(bug)
}

/// Whether every known class that can be instantiated and extends `superclass` is a `subclass`.
fn all_implementations_extend(class: &ClassContext, superclass: &str, subclass: &str) -> bool {
    const ABSTRACT: u16 = ACC_ABSTRACT | ACC_INTERFACE;
    let shared = class.shared;
    has_source_access(class, superclass, ABSTRACT)
        && shared.subtypes.all_in_order(&shared.classes, superclass).iter().all(|subtype| {
            subtype == superclass
                || subtype == subclass
                || has_source_access(class, subtype, ABSTRACT)
                || shared.classes.get(subtype).is_ok()
                    && shared.classes.is_known_subtype(subtype, subclass) == Ok(true)
        })
}

/// Whether `XClass` knows any of the modifiers for the class.
fn has_source_access(class: &ClassContext, name: &str, access: u16) -> bool {
    class.shared.classes.get(name).is_ok_and(|class| class.source_access() & access != 0)
}
