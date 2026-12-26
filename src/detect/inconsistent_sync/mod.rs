//! Port of `FindInconsistentSync2`: fields that are used with a lock in some places and without in
//! others.

mod field_stats;
mod locked_methods;
mod report;

use std::rc::Rc;

use super::context::{ClassContext, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC};
use super::method_context::{MethodContext, MethodKey};
use crate::analysis::{FoundField, MemberId};
use crate::bugs::BugReporter;
use crate::cfg::{Cfg, Location};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::classfile::{Member, MemberRef};
use crate::dataflow::{field_use, AnalysisError, LockChecker, MethodAnalyses, Result};
use crate::java::JavaHashMap;
use crate::nullness::is_anonymous;
use crate::types::Type;
use field_stats::FieldStats;
use locked_methods::find_locked_methods;
pub use report::report;

#[derive(Default)]
pub struct Fields(JavaHashMap<Rc<MemberId>, FieldStats>);

/// A method with code, unless it is too long.
struct Analyzed<'a> {
    method: MethodContext<'a>,
    analyses: Rc<MethodAnalyses<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccessKind {
    Read,
    Write,
    NullCheck,
}

struct Access {
    field: FoundField,
    kind: AccessKind,
    /// Whether the instruction names the class it is in.
    is_local: bool,
}

pub fn visit(
    fields: &mut Fields,
    class: &ClassContext,
    _: &mut BugReporter,
) -> reader::Result<()> {
    // TODO: log the errors.
    let Ok(methods) = analyze_methods(class) else { return Ok(()) };
    let Ok(locked) = find_locked_methods(class, &methods) else { return Ok(()) };
    let mut order = JavaHashMap::for_set_copy(class.class.methods.len());
    for (method, analyzed) in class.class.methods.iter().zip(&methods) {
        order.insert(MethodKey::from(method), analyzed);
    }
    let analyzed = order.iter().filter_map(|(_, analyzed)| analyzed.as_ref());
    for Analyzed { method, analyses } in analyzed.filter(|a| !is_ignored(&a.method.method.name)) {
        let is_locked = locked.iter().any(|locked| std::ptr::eq(*locked, method.method));
        let _ = fields.note_accesses(method, analyses, is_locked);
    }
    fields.forget_unlocked(class);
    Ok(())
}

/// `None` for methods without code and for those that the original does not analyze.
fn analyze_methods<'a>(class: &'a ClassContext<'a>) -> Result<Vec<Option<Analyzed<'a>>>> {
    let analyze = |method: &'a Member| {
        let Some(method) = class.method_with_code(method) else { return Ok(None) };
        match method.analyses() {
            Ok(analyses) => Ok(Some(Analyzed { method, analyses })),
            Err(AnalysisError::Skipped) => Ok(None),
            Err(error) => Err(error),
        }
    };
    class.class.methods.iter().map(analyze).collect()
}

impl Fields {
    fn note_accesses(
        &mut self,
        method: &MethodContext,
        analyses: &MethodAnalyses,
        is_locked_method: bool,
    ) -> Result<()> {
        let cfg = &analyses.cfg;
        let locks = LockChecker::new(analyses)?;
        let numbers = analyses.value_numbers()?;
        let this = (!cfg.is_static()).then(|| numbers.analysis.entry_value(0));
        let is_in_constructor = is_like_constructor(&method.method.name);
        let is_getter = is_getter(cfg);
        for at in cfg.locations() {
            let Some(access) = find_access(method.class, analyses, at) else { continue };
            let frame = numbers.at(at)?;
            if !frame.frame.is_valid() {
                continue;
            }
            let locked = locks.at(at)?;
            let receiver = cfg.code.instruction(at.handle).consumed().wrapping_sub(1);
            let instance = *frame.frame.stack_value(receiver)?;
            let is_explicitly_locked = locked.is_locked(instance);
            let is_locked = is_explicitly_locked
                || (is_in_constructor || is_locked_method) && this == Some(instance)
                || locked.locks_returned_value(&numbers.analysis);
            let types = analyses.types()?.at(at)?;
            if !types.is_valid() {
                continue;
            }
            let instance_type = &types.stack_value(receiver)?.kind;
            if matches!(instance_type, Type::Top) {
                continue;
            }
            let field = field_of_type(method.class, &access.field.id, instance_type)?;
            if !is_locked && is_anonymous(&method.class.class.name) {
                continue;
            }
            if !self.0.contains_key(&field) {
                self.0.insert(field.clone(), FieldStats::new(method.class, &field));
            }
            let Some(stats) = self.0.get_mut(&field) else { continue };
            if !(is_locked && is_in_constructor) {
                stats.count(access.kind, is_locked);
            }
            stats.has_local_lock |= is_explicitly_locked && access.is_local;
            stats.getter_accesses += i32::from(is_getter && !is_locked);
            let pc = cfg.code.position(at.handle) as usize;
            stats.add_line(method.source_line_at(pc), is_locked);
        }
        Ok(())
    }

    /// Private fields are not used by later classes, except for nested ones.
    fn forget_unlocked(&mut self, class: &ClassContext) {
        for field in class.class.fields.iter().filter(|field| field.access & ACC_PRIVATE != 0) {
            let Member { name, descriptor, access, .. } = field;
            let field = MemberRef { class: &class.class.name, name, descriptor };
            let field = exact_field(class, field, access & ACC_STATIC != 0);
            if self.0.get(&field).is_some_and(|stats| !stats.is_servlet && !stats.has_locked_line())
            {
                self.0.remove(&field);
            }
        }
    }
}

/// The use of an instance field that can change and is not public.
fn find_access(class: &ClassContext, analyses: &MethodAnalyses, at: Location) -> Option<Access> {
    let code = &analyses.cfg.code;
    let instruction = code.instruction(at.handle);
    let found = field_use(instruction, analyses.knowledge());
    let found = class.shared.classes.problems.check_anywhere(found).flatten()?;
    let is_call = instruction.opcode == op::INVOKESTATIC;
    let next = code.next(at.handle).map(|next| code.instruction(next).opcode);
    let kind = if !found.is_load {
        AccessKind::Write
    } else if !is_call && matches!(next, Some(op::IFNULL | op::IFNONNULL)) {
        AccessKind::NullCheck
    } else {
        AccessKind::Read
    };
    let named_class = instruction.reference()?.class;
    let field = FoundField::clone(&found.field);
    let is_ignored = field.id.is_static
        || field.access & ACC_PUBLIC != 0
        || field.is_volatile()
        || field.is_final();
    let is_local = !is_call && named_class == class.class.name;
    (!is_ignored).then_some(Access { field, kind, is_local })
}

/// The field as one of the class that the object is known to have.
fn field_of_type(class: &ClassContext, field: &Rc<MemberId>, kind: &Type) -> Result<Rc<MemberId>> {
    if matches!(kind, Type::Null | Type::Bottom) {
        return Ok(field.clone());
    }
    let missing = || {
        AnalysisError::Failed(format!("Field accessed through non-object reference {kind:?}"))
    };
    let name = kind.class_name().ok_or_else(missing)?.replace('.', "/");
    if name == field.class {
        return Ok(field.clone());
    }
    Ok(exact_field(class, MemberRef { class: &name, ..MemberId::as_ref(field) }, field.is_static))
}

fn exact_field(class: &ClassContext, field: MemberRef, is_static: bool) -> Rc<MemberId> {
    class.shared.stack.members.exact_field(&class.shared.classes, field, is_static)
}

fn is_ignored(method: &str) -> bool {
    method.starts_with("access$")
        || matches!(method, "<init>" | "<clinit>" | "readObject" | "clone" | "close" | "finalize")
}

/// `isConstructor`
fn is_like_constructor(method: &str) -> bool {
    matches!(
        method,
        "<init>" | "<clinit>" | "readObject" | "clone" | "close" | "writeObject" | "toString"
            | "init" | "initialize" | "dispose" | "finalize" | "this" | "_jspInit" | "_jspDestroy"
    )
}

/// Whether a short method reads at most one instance field and stores nothing.
fn is_getter(cfg: &Cfg) -> bool {
    let opcodes = || cfg.code.handles().map(|handle| cfg.code.instruction(handle).opcode);
    let stores = |opcode| {
        matches!(
            opcode,
            op::PUTFIELD | op::PUTSTATIC | op::IALOAD..=op::SALOAD | op::IASTORE..=op::SASTORE
        )
    };
    opcodes().count() <= 60
        && opcodes().filter(|opcode| *opcode == op::GETFIELD).count() <= 1
        && !opcodes().any(stores)
}
