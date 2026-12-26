//! Port of `RuntimeExceptionCapture`: handlers for `Exception` where nothing throws it.

use std::collections::HashSet;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, LOW_PRIORITY};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::dataflow;

struct Caught {
    /// Slashed.
    class: String,
    start: usize,
    end: usize,
    handler: usize,
    /// The exception is not used.
    is_dead: bool,
}

/// The slashed name of an exception, or an array descriptor, and where it is thrown.
type Thrown = (String, usize);

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let thrown = thrown_exceptions(&method)?;
        let caught = caught_exceptions(&method)?;
        for exception in &caught {
            if let Some(priority) = priority(exception, &caught, &thrown) {
                let bug = method.bug("REC_CATCH_EXCEPTION", priority);
                found.add(bug, method.source_line_at(exception.handler), bugs);
            }
        }
    }
    found.report(bugs);
    Ok(())
}

fn priority(exception: &Caught, caught: &[Caught], thrown: &[Thrown]) -> Option<i32> {
    if exception.class != "java/lang/Exception" {
        return None;
    }
    let range = exception.start..exception.end;
    let thrown = thrown.iter().filter(|(_, pc)| range.contains(pc)).map(|(class, _)| class);
    let thrown: HashSet<&String> = thrown.collect();
    let clauses = || caught.iter().filter(|c| (c.start, c.end) == (exception.start, exception.end));
    if thrown.contains(&exception.class) || clauses().any(|c| c.class == "java/lang/RuntimeException")
    {
        return None;
    }
    let length = exception.end as i64 - exception.start as i64;
    Some(
        LOW_PRIORITY + 1 - i32::from(length > 300)
            + i32::from(length < 30)
            + i32::from(clauses().count() > 1)
            - i32::from(thrown.len() > 1)
            - i32::from(exception.is_dead),
    )
}

fn thrown_exceptions(method: &MethodContext) -> Result<Vec<Thrown>> {
    let mut thrown = Vec::new();
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let pc = at.instruction.pc;
        match at.opcode() {
            op::ATHROW if scan.stack.depth() > 0 => {
                let signature = scan.stack.item(0).borrow().signature.to_string();
                let class = signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
                let class = class.unwrap_or(&signature);
                if !class.is_empty() {
                    thrown.push((class.to_owned(), pc));
                }
            }
            op::INVOKEVIRTUAL..=op::INVOKESTATIC => {
                let called = method.class.class.constants.member(at.instruction.index())?;
                if called.class.starts_with('[') {
                    continue;
                }
                let is_static = at.opcode() == op::INVOKESTATIC;
                let classes = &method.class.shared.classes;
                classes.problems.check_anywhere(classes.get(called.class));
                if let Some(called) = classes.find_invoked_method(called, is_static) {
                    let declared = called.member().exceptions().iter();
                    thrown.extend(declared.map(|class| (class.clone(), pc)));
                }
            }
            _ => {}
        }
    }
    Ok(thrown)
}

fn caught_exceptions(method: &MethodContext) -> Result<Vec<Caught>> {
    let handlers = method.code.handlers.iter().filter(|handler| handler.catch_type != 0);
    let dead = dead_handlers(method);
    handlers
        .map(|handler| {
            let class = method.class.class.constants.class_name(handler.catch_type)?.to_owned();
            let [start, end, pc] =
                [handler.start_pc, handler.end_pc, handler.handler_pc].map(usize::from);
            // TODO: log errors of the analysis.
            let is_dead = dead.as_ref().is_ok_and(|dead| dead.contains(&pc));
            Ok(Caught { class, start, end, handler: pc, is_dead })
        })
        .collect()
}

/// The positions of handlers that start with storing an exception that nobody reads.
fn dead_handlers(method: &MethodContext) -> dataflow::Result<HashSet<usize>> {
    let mut dead = HashSet::new();
    if method.code.handlers.iter().all(|handler| handler.catch_type == 0) {
        return Ok(dead);
    }
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let live_stores = analyses.live_stores()?;
    for block in cfg.blocks() {
        let Some(handle) = cfg.block(block).first() else { continue };
        let instruction = cfg.code.instruction(handle);
        if !matches!(instruction.opcode, op::ASTORE | op::ASTORE_0..=op::ASTORE_3) {
            continue;
        }
        let live = live_stores.at(Location { handle, block })?;
        let is_live = live.zip(instruction.local()).is_some_and(|(live, local)| live.alive.contains(&local));
        if !is_live {
            dead.insert(cfg.code.position(handle) as usize);
        }
    }
    Ok(dead)
}
