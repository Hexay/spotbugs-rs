//! Port of `LazyInit`: static fields that are initialized when first used, without a lock.

mod pattern;

use std::collections::{BTreeSet, HashSet};

use super::context::{ClassContext, ACC_PRIVATE, ACC_SYNCHRONIZED};
use super::method_context::MethodContext;
use crate::analysis::{uses_concurrency, Classes, FoundField};
use crate::bugs::{BugAnnotation, BugReporter, FieldAnnotation, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::cfg::{BlockId, Location};
use crate::classfile::descriptor::return_type;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{LockSet, MethodAnalyses, Result};
use pattern::{find_matches, Match};

const MAX_LENGTH: usize = 5000;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        // TODO: log the error, which ends the visit in the original as well.
        if may_initialize(&method) && analyze(&method, bugs).is_err() {
            break;
        }
    }
    Ok(())
}

fn may_initialize(method: &MethodContext) -> bool {
    method.method.name != "<clinit>"
        && method.code.bytecode.len() <= MAX_LENGTH
        && method.has_opcode(&[op::GETSTATIC])
        && method.has_opcode(&[op::PUTSTATIC])
        && method.method.access & ACC_SYNCHRONIZED == 0
}

fn analyze(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = method.analyses()?;
    let mut reported = HashSet::new();
    for found in find_matches(&analyses)? {
        let Some(field) = initialized_field(&analyses, &found) else { continue };
        if !reported.contains(&found.test) && report(method, &analyses, &found, &field, bugs)? {
            reported.insert(found.test);
        }
    }
    Ok(())
}

fn initialized_field(analyses: &MethodAnalyses, found: &Match) -> Option<FoundField> {
    let knowledge = analyses.knowledge();
    let field = analyses.cfg.code.instruction(found.load).member()?;
    let field = knowledge.members.field_with_access(knowledge.classes, (**field).as_ref(), true);
    let is_literal = field.id.name.starts_with("class$") || field.id.name.starts_with("array$");
    let is_ignored = !field.id.is_resolved
        || is_literal
        || !field.is_reference()
        || is_gui_type(&field.id.descriptor, knowledge.classes);
    (!is_ignored).then_some(field)
}

/// Only one thread uses the objects of the user interface.
fn is_gui_type(descriptor: &str, classes: &Classes) -> bool {
    let name = descriptor.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
    let mut next = name.and_then(|name| classes.get(name).ok());
    while let Some(class) = next {
        if class.name.starts_with("java/awt") || class.name.starts_with("javax/swing") {
            return true;
        }
        next = classes.superclass(&class).ok().flatten();
    }
    false
}

/// What the instructions between the test and the store do.
struct Creation {
    has_new: bool,
    has_call: bool,
    /// The locks that all of them hold.
    locks: Option<LockSet>,
}

impl Creation {
    fn find(analyses: &MethodAnalyses, found: &Match) -> Result<Self> {
        let cfg = &analyses.cfg;
        let post_dominated: BTreeSet<BlockId> =
            analyses.post_dominators()?.dominated_by(found.store.block).collect();
        let dominated = analyses.dominators()?.dominated_by(found.creation);
        let locks = analyses.locks()?;
        let mut creation = Self { has_new: false, has_call: false, locks: None };
        for block in dominated.filter(|block| post_dominated.contains(block)) {
            let handles = cfg.block(block).handles();
            for handle in handles.take_while(|handle| *handle != found.store.handle) {
                let instruction = cfg.code.instruction(handle);
                if matches!(
                    instruction.opcode,
                    op::NEW | op::NEWARRAY | op::ANEWARRAY | op::MULTIANEWARRAY
                ) {
                    creation.has_new = true;
                }
                let called = instruction.reference().filter(|_| instruction.is_call());
                let called =
                    called.filter(|c| return_type(c.descriptor).starts_with(['L', '[']));
                if let Some(called) = called {
                    creation.has_call = true;
                    creation.has_new |=
                        instruction.opcode == op::INVOKESTATIC && called.name.starts_with("new");
                }
                let held = locks.at(Location { handle, block })?;
                match &mut creation.locks {
                    Some(locks) => locks.keep_common(&held),
                    locks => *locks = Some(held),
                }
            }
        }
        Ok(creation)
    }
}

/// The result tells whether there was a bug.
fn report(
    method: &MethodContext,
    analyses: &MethodAnalyses,
    found: &Match,
    field: &FoundField,
    bugs: &mut BugReporter,
) -> Result<bool> {
    let creation = Creation::find(analyses, found)?;
    let is_locked = creation.locks.is_some_and(|locks| !locks.locks_nothing());
    if !creation.has_new && !creation.has_call || is_locked {
        return Ok(false);
    }
    let is_updated = is_updated_after(analyses, found, field)?;
    if !is_updated && field.is_volatile() {
        return Ok(false);
    }
    let class = method.class;
    let is_private = method.method.access & ACC_PRIVATE != 0;
    let mut priority = if is_private { LOW_PRIORITY } else { NORMAL_PRIORITY };
    let descriptor = &field.id.descriptor;
    priority -= i32::from(descriptor.starts_with('[') || descriptor.starts_with("Ljava/util/"));
    priority += i32::from(!creation.has_new);
    if !is_updated {
        priority = priority.max(LOW_PRIORITY);
    }
    priority -= i32::from(uses_concurrency(class.class));
    let kind = if is_updated { "LI_LAZY_INIT_UPDATE_STATIC" } else { "LI_LAZY_INIT_STATIC" };
    let mut bug = method.method_gen_bug(kind, priority, &analyses.cfg);
    let position = |handle| analyses.cfg.code.position(handle) as usize;
    let lines = method.source_lines_between(position(found.load), position(found.store.handle));
    bug.annotations.extend([
        BugAnnotation::Field(FieldAnnotation {
            role: FieldAnnotation::ON_ROLE,
            ..class.referenced_field((*field.id).as_ref(), true)
        }),
        BugAnnotation::SourceLine(lines),
    ]);
    bugs.report(bug);
    Ok(true)
}

/// Whether the field seems to be used for more after the store, so that others could see an object
/// that is not complete.
fn is_updated_after(
    analyses: &MethodAnalyses,
    found: &Match,
    field: &FoundField,
) -> Result<bool> {
    let cfg = &analyses.cfg;
    let knowledge = analyses.knowledge();
    let mut after = analyses.dominators()?.dominated_by(found.store.block);
    Ok(after.any(|block| {
        cfg.block(block).handles().any(|handle| {
            let next = cfg.code.next(handle).map(|next| cfg.code.instruction(next));
            let instruction = cfg.code.instruction(handle);
            instruction.opcode == op::GETSTATIC
                && !next.is_some_and(|next| next.is_return() || next.is_if())
                && instruction.member().is_some_and(|member| {
                    let loaded = (**member).as_ref();
                    knowledge.members.field(knowledge.classes, loaded, true) == field.id
                })
        })
    }))
}
