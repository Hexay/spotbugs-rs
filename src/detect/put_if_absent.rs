//! Port of `DontIgnoreResultOfPutIfAbsent`: a value that is used although the map may have kept
//! another one.

use super::context::{
    ClassContext, ACC_ABSTRACT, ACC_BRIDGE, ACC_FINAL, ACC_INTERFACE, ACC_STATIC,
};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, TypeAnnotation, HIGH_PRIORITY, IGNORE_PRIORITY,
    LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::classfile::{is_synthetic, reader, Constant, Member, MemberRef};
use crate::dataflow::{MethodAnalyses, Result};
use crate::types::Type;

const CONCURRENT_MAP: &str = "java/util/concurrent/ConcurrentMap";
const PUT: (&str, &str) =
    ("putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;");

/// `found` keeps the bugs of a method whose analysis fails until those of a later one are reported.
pub fn visit(
    found: &mut BugAccumulator,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> reader::Result<()> {
    let constants = &class.class.constants;
    let mut names = constants.iter().filter_map(|constant| match constant {
        Constant::NameAndType { name, .. } => constants.utf8(*name).ok(),
        _ => None,
    });
    if !names.any(|name| name == PUT.0) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        if !is_synthetic(method.method) && method.method.access & ACC_BRIDGE == 0 {
            // TODO: log the errors.
            if analyze(&method, found, bugs).is_ok() {
                std::mem::take(found).report(bugs);
            }
        }
    }
    Ok(())
}

fn analyze(
    method: &MethodContext,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    for at in cfg.locations() {
        let instruction = cfg.code.instruction(at.handle);
        let Some(called) = instruction.reference() else { continue };
        if (called.name, called.descriptor) != PUT || instruction.opcode == op::INVOKESTATIC {
            continue;
        }
        let types = analyses.types()?.at(at)?;
        let is_map = is_concurrent_map(method.class, &types.stack_value(2)?.kind);
        let next = cfg.code.next(at.handle).map(|next| cfg.code.instruction(next).opcode);
        if !is_map || next != Some(op::POP) {
            continue;
        }
        let Some(source) = find_used_value(method, &analyses, at)? else { continue };
        let kind = &types.peek()?.kind;
        let priority = priority_of(method.class, kind);
        let mut bug =
            method.method_gen_bug("RV_RETURN_VALUE_OF_PUTIFABSENT_IGNORED", priority, cfg);
        bug.annotations.extend([
            BugAnnotation::Method(method.class.called_method(called, false)),
            method.class.described_type(kind, TypeAnnotation::DEFAULT_ROLE),
            source,
        ]);
        found.add(bug, method.source_line_of(cfg, at), bugs);
    }
    Ok(())
}

fn is_concurrent_map(class: &ClassContext, kind: &Type) -> bool {
    kind.class_name().is_some_and(|name| {
        name.as_ref() == "java.util.concurrent.ConcurrentHashMap"
            || class.shared.classes.is_subtype(&name.replace('.', "/"), CONCURRENT_MAP)
    })
}

/// The value given to the map if a variable that is still needed has it, too.
fn find_used_value(
    method: &MethodContext,
    analyses: &MethodAnalyses,
    at: Location,
) -> Result<Option<BugAnnotation>> {
    let live = analyses.live_stores()?.at(at)?;
    let values = analyses.value_numbers()?.at(at)?;
    let value = *values.frame.peek()?;
    let is_alive = |local| live.as_ref().is_some_and(|live| live.alive.contains(&local));
    let locals = values.frame.slots().iter().take(analyses.cfg.code.max_locals);
    let is_used = (0..).zip(locals).any(|(local, known)| *known == value && is_alive(local));
    let source = || method.annotation_of_value(&analyses.cfg, at, value, &values);
    Ok(is_used.then(source).flatten())
}

fn is_container(descriptor: &str) -> bool {
    ["Ljava/util/concurrent", "Ljava/lang/StringB", "["]
        .iter()
        .any(|start| descriptor.starts_with(start))
        || ["Map", "List", "Set"].iter().any(|part| descriptor.contains(part))
}

/// `getPriorityForBeingMutable`
fn priority_of(class: &ClassContext, kind: &Type) -> i32 {
    if matches!(kind, Type::Array(..)) {
        return HIGH_PRIORITY;
    }
    let Some(name) = kind.class_name().map(|name| name.replace('.', "/")) else {
        return IGNORE_PRIORITY;
    };
    const IMMUTABLE: [&str; 4] =
        ["java/lang/Integer", "java/lang/Long", "java/lang/String", "java/util/Comparator"];
    if IMMUTABLE.contains(&name.as_str()) {
        return LOW_PRIORITY;
    }
    let Ok(stored) = class.shared.classes.get(&name) else { return IGNORE_PRIORITY };
    if stored.superclass.as_deref() == Some("java/lang/Enum") {
        return LOW_PRIORITY;
    }
    let fields = || stored.fields.iter().filter(|field| field.access & ACC_STATIC == 0);
    let mut mutable = fields().filter(|field| {
        field.access & ACC_FINAL == 0
            && !field.name.starts_with("this$")
            && !is_synthetic(field)
    });
    let has_container = fields().any(|field| is_container(&field.descriptor));
    let can_change = has_container || mutable.clone().next().is_some();
    let uses = class.shared.field_uses.borrow();
    let is_updated = has_container
        || mutable.any(|field| {
            let Member { name: field, descriptor, .. } = field;
            let field = MemberRef { class: &name, name: field, descriptor };
            uses.written_outside_initialization.contains(&MemberId::declared(field, false))
        });
    if !can_change && stored.access & (ACC_INTERFACE | ACC_ABSTRACT) == 0 {
        LOW_PRIORITY
    } else if is_updated
        || name.starts_with("java/util")
        || ["Map", "List"].iter().any(|part| name.contains(part))
    {
        HIGH_PRIORITY
    } else {
        NORMAL_PRIORITY
    }
}
