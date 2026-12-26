//! Ports of `PruneInfeasibleExceptionEdges` and `PruneUnconditionalExceptionThrowerEdges`.

use std::collections::HashSet;

use super::{Dataflow,Knowledge, Result, TypeFrame, TypeFrames};
use crate::analysis::{Classes, MemberId, MethodFacts, MissingClass};
use crate::cfg::{Cfg, EdgeId, EdgeKind, Instruction, Location};
use crate::classfile::instructions::op;
use crate::classfile::ClassFile;
use crate::classfile::Member;
use crate::types::ExceptionSet;

const ACC_PRIVATE_STATIC_OR_FINAL: u16 = 0x0002 | 0x0008 | 0x0010;
const ACC_ABSTRACT: u16 = 0x0400;
const ACC_SYNTHETIC: u16 = 0x1000;

/// Removes edges from `cfg`, for which `types` were computed. True if there were any.
pub(super) fn prune(
    cfg: &mut Cfg,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Result<bool> {
    let mut has_changed = prune_exceptions(cfg, types, knowledge.classes).unwrap_or(false);
    has_changed |= prune_calls_that_never_return(cfg, types, knowledge)?;
    Ok(has_changed)
}

/// Exception edges on which nothing is thrown.
fn prune_exceptions(
    cfg: &mut Cfg,
    types: &Dataflow<TypeFrames>,
    classes: &Classes,
) -> std::result::Result<bool, MissingClass> {
    let is_cloneable =
        &*cfg.code.name == "clone" && cfg.code.descriptor.starts_with("()")
            && classes.is_subtype(&cfg.code.class, "java/lang/Cloneable");
    let mut impossible = Vec::new();
    let mut flags = Vec::new();
    let mut seen = HashSet::new();
    for edge in cfg.edges().filter(|edge| cfg.edge(*edge).kind.is_exception()) {
        let thrown = types.analysis.thrown_on(edge);
        if thrown.is_empty() || is_cloneable && is_only_clone_not_supported(&thrown) {
            // Of several equal edges the original only removes one.
            if seen.insert(cfg.edge(edge).key()) {
                impossible.push(edge);
            }
        } else {
            flags.push((edge, contains_checked(&thrown, classes)?, thrown.contains_explicit()));
        }
    }
    for edge in &impossible {
        cfg.remove_edge(*edge);
    }
    for (edge, is_checked, is_explicit) in flags {
        let edge = cfg.edge_mut(edge);
        edge.has_checked_exceptions = is_checked;
        edge.has_explicit_exceptions = is_explicit;
    }
    Ok(!impossible.is_empty())
}

fn is_only_clone_not_supported(thrown: &ExceptionSet) -> bool {
    thrown.len() == 1
        && thrown.iter().all(|(t, _)| t.to_string() == "java.lang.CloneNotSupportedException")
}

fn contains_checked(
    thrown: &ExceptionSet,
    classes: &Classes,
) -> std::result::Result<bool, MissingClass> {
    for (exception, _) in thrown.iter() {
        let name = exception.class_name().map_or(String::new(), |name| name.replace('.', "/"));
        if !classes.is_unchecked_exception(&name)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn prune_calls_that_never_return(
    cfg: &mut Cfg,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Result<bool> {
    let mut never_taken: Vec<EdgeId> = Vec::new();
    let mut found_inexact = false;
    for block in cfg.blocks() {
        let Some(thrower) = cfg.block(block).thrower else { continue };
        let call = cfg.code.instruction(thrower);
        if !call.is_call() {
            continue;
        }
        let frame = types.at(Location { handle: thrower, block })?;
        let Some(exactness) = never_returns(call, &frame, types, knowledge) else { continue };
        found_inexact |= exactness == Exactness::MayBeOverridden;
        never_taken.extend(cfg.outgoing_of_kind(block, EdgeKind::FallThrough));
    }
    if never_taken.is_empty() {
        return Ok(false);
    }
    cfg.found_inexact_throwers |= found_inexact;
    for edge in never_taken {
        cfg.remove_edge(edge);
    }
    Ok(true)
}

#[derive(PartialEq, Eq)]
enum Exactness {
    Exact,
    MayBeOverridden,
}

/// `None` if the call might return.
fn never_returns(
    call: &Instruction,
    frame: &TypeFrame,
    types: &Dataflow<TypeFrames>,
    knowledge: Knowledge,
) -> Option<Exactness> {
    let Knowledge { classes, members, .. } = knowledge;
    let called = call.member()?;
    match call.opcode {
        op::INVOKEINTERFACE => return None,
        op::INVOKESTATIC => {
            let called = members.method(classes, MemberId::as_ref(called), true);
            let class = classes.get(&called.class).ok().filter(|_| called.is_resolved)?;
            let is_thrower = is_unconditional_thrower(&class, called.find_in(&class.methods)?);
            return is_thrower.then_some(Exactness::Exact);
        }
        _ => {}
    }
    let endings = ["V", "Exception;", "Error;", ")Ljava/lang/Object;"];
    if called.class.starts_with('[') || !endings.iter().any(|e| called.descriptor.ends_with(e)) {
        return None;
    }
    let mut found_thrower = false;
    let mut exactness = Exactness::Exact;
    for target in types.analysis.call_targets(call, frame) {
        let method = target.member();
        if !is_unconditional_thrower(&target.class, method) {
            return None;
        }
        if method.access & ACC_PRIVATE_STATIC_OR_FINAL == 0 {
            exactness = Exactness::MayBeOverridden;
            if target.class.access & ACC_ABSTRACT != 0 {
                continue;
            }
        }
        found_thrower = true;
    }
    found_thrower.then_some(exactness)
}

fn is_unconditional_thrower(class: &ClassFile, method: &Member) -> bool {
    let facts = MethodFacts::of(class, method);
    facts.is_unconditional_thrower && !facts.is_stub && method.access & ACC_SYNTHETIC == 0
}
