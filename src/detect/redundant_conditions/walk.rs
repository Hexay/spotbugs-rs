//! Port of `ValueRangeAnalysisFactory`: walks a method with every range of numbers that a variable
//! can have, and finds the jumps that always go the same way.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use super::conditions::Conditions;
use super::ranges::{intersects, Domain, Range, SplitRanges};
use crate::cfg::{BlockId, Cfg, EdgeId, EdgeKind, Handle, Location, ENTRY};
use crate::classfile::instructions::op;
use crate::dataflow::{MethodAnalyses, Result, ValueNumber};
use crate::detect::finally_duplicates::FinallyDuplicates;
use crate::detect::method_context::MethodContext;
use crate::java::JavaHashMap;

/// A condition that always has the same result.
pub struct Redundant {
    pub at: Location,
    /// What is always true.
    pub condition: String,
    pub signature: &'static str,
    pub number: i64,
    /// The type of the variable is enough to know the result.
    pub is_by_type: bool,
    /// The number is one of those next to the ranges that the walk knows of.
    pub is_border: bool,
    /// Where the jump never goes, if there is an instruction.
    pub dead: Option<Location>,
    pub live: Option<Location>,
    /// Nothing else leads to the dead code.
    pub is_unreachable: bool,
}

struct Branch {
    description: String,
    opposite: String,
    /// For which the jump is taken.
    matching: Vec<Range>,
    number: i64,
    /// Numbers compared with on the way to this branch.
    numbers: BTreeSet<i64>,
    is_taken: bool,
    is_passed: bool,
}

struct Variable {
    splits: SplitRanges,
    branches: BTreeMap<EdgeId, Branch>,
    reached: BTreeSet<BlockId>,
}

pub fn find<'a>(
    method: &MethodContext<'a>,
    analyses: &MethodAnalyses<'a>,
) -> Result<Vec<Redundant>> {
    let cfg = &analyses.cfg;
    let mut variables = variables(method, analyses)?;
    for (_, variable) in variables.iter_mut() {
        for range in variable.splits.ranges.clone() {
            let reached = walk(cfg, range, &mut variable.branches);
            variable.reached.extend(reached);
        }
    }
    let one_sided = |(_, variable): (_, &Variable)| {
        variable.branches.values().any(|branch| branch.is_taken != branch.is_passed)
    };
    if !variables.iter().any(one_sided) {
        return Ok(Vec::new());
    }
    // TODO: log invalid bytecode.
    let Ok(copies) = FinallyDuplicates::find(method.code) else { return Ok(Vec::new()) };
    let mut found = Vec::new();
    for (_, variable) in variables.iter() {
        for (edge, branch) in &variable.branches {
            if branch.is_taken != branch.is_passed
                && !differs_in_copy(cfg, *edge, branch, &copies, &variables)
            {
                found.extend(describe(cfg, *edge, branch, variable));
            }
        }
    }
    let asserts = asserts(cfg);
    let position = |found: &Redundant| cfg.code.position(found.at.handle);
    found.retain(|found| !asserts.iter().any(|range| range.contains(&position(found))));
    found.sort_by_key(position);
    Ok(found)
}

fn variables<'a>(
    method: &MethodContext<'a>,
    analyses: &MethodAnalyses<'a>,
) -> Result<JavaHashMap<ValueNumber, Variable>> {
    let cfg = &analyses.cfg;
    let conditions = Conditions::new(method, analyses)?;
    let mut variables = JavaHashMap::<ValueNumber, Variable>::default();
    for id in cfg.edges() {
        let edge = cfg.edge(id);
        if edge.kind != EdgeKind::IfCmp {
            continue;
        }
        let Some(condition) = conditions.at_end_of(edge.source)? else { continue };
        let value = condition.value;
        if !variables.contains_key(&value.number) {
            let Some(domain) = Domain::of(&value.signature) else { continue };
            let splits = SplitRanges::new(domain);
            let new = Variable { splits, branches: BTreeMap::new(), reached: BTreeSet::new() };
            variables.insert(value.number, new);
        }
        let Some(variable) = variables.get_mut(&value.number) else { continue };
        let Some(comparison) = condition.comparison else { continue };
        let number = condition.number;
        let describe = |comparison: super::ranges::Comparison| {
            format!("{} {}", value.name, comparison.describe(variable.splits.domain, number))
        };
        let branch = Branch {
            description: describe(comparison),
            opposite: describe(comparison.negated()),
            matching: variable.splits.compare(comparison, number),
            number,
            numbers: BTreeSet::new(),
            is_taken: false,
            is_passed: false,
        };
        variable.branches.insert(id, branch);
    }
    Ok(variables)
}

/// Follows the ways that a value in the range can take.
fn walk(cfg: &Cfg, range: Range, branches: &mut BTreeMap<EdgeId, Branch>) -> BTreeSet<BlockId> {
    let mut reached = BTreeSet::from([ENTRY]);
    let mut waiting = VecDeque::from([(ENTRY, Rc::new(BTreeSet::new()))]);
    while let Some((block, mut numbers)) = waiting.pop_front() {
        for id in cfg.outgoing(block) {
            let mut is_taken = false;
            if let Some(branch) = branches.get_mut(id) {
                branch.numbers.extend(numbers.iter());
                Rc::make_mut(&mut numbers).insert(branch.number);
                is_taken = intersects(&branch.matching, range);
                if !is_taken {
                    branch.is_passed = true;
                    continue;
                }
                branch.is_taken = true;
            }
            let target = cfg.edge(*id).target;
            if reached.insert(target) {
                waiting.push_back((target, Rc::clone(&numbers)));
            }
            if is_taken {
                break;
            }
        }
    }
    reached
}

/// Whether the condition goes the other way in a copy of the `finally` block that it is in.
fn differs_in_copy(
    cfg: &Cfg,
    edge: EdgeId,
    branch: &Branch,
    copies: &FinallyDuplicates,
    variables: &JavaHashMap<ValueNumber, Variable>,
) -> bool {
    let end = |edge| {
        let last = cfg.block(cfg.edge(edge).source).last()?;
        usize::try_from(cfg.code.position(last)).ok()
    };
    let Some(pc) = end(edge) else { return false };
    let mut same = copies.copies_of(pc);
    same.remove(&pc);
    let is_copy = |other: &EdgeId| end(*other).is_some_and(|pc| same.contains(&pc));
    let all = variables.iter().flat_map(|(_, variable)| &variable.branches);
    let mut others = all.filter(|(other, _)| is_copy(other));
    others.any(|(_, other)| if branch.is_taken { other.is_passed } else { other.is_taken })
}

fn describe(cfg: &Cfg, id: EdgeId, branch: &Branch, variable: &Variable) -> Option<Redundant> {
    let edge = cfg.edge(id);
    let at = Location { handle: cfg.block(edge.source).last()?, block: edge.source };
    let passed = cfg.successor(edge.source, EdgeKind::FallThrough)?;
    let (condition, dead, live) = if branch.is_taken {
        (&branch.description, passed, edge.target)
    } else {
        (&branch.opposite, edge.target, passed)
    };
    let start = |block| {
        let block_start = cfg.block(block).first().or(cfg.block(block).thrower);
        block_start.map(|handle| Location { handle, block })
    };
    let domain = variable.splits.domain;
    Some(Redundant {
        at,
        condition: condition.clone(),
        signature: domain.signature,
        number: branch.number,
        is_by_type: domain.is_decided_by(&branch.matching),
        is_border: domain.is_border(branch.number) || branch.numbers.contains(&branch.number),
        dead: start(dead),
        live: start(live),
        is_unreachable: !variable.reached.contains(&dead),
    })
}

/// The code of `assert` statements, from the check of the flag to the `athrow`.
fn asserts(cfg: &Cfg) -> Vec<std::ops::Range<i32>> {
    let code = &cfg.code;
    let is_flag = |handle: Handle| {
        let instruction = code.instruction(handle);
        let next = code.next(handle).map(|next| code.instruction(next).opcode);
        instruction.opcode == op::GETSTATIC
            && next == Some(op::IFNE)
            && instruction.member().is_some_and(|field| {
                field.name == "$assertionsDisabled" && field.descriptor == "Z"
            })
    };
    let checks = code.handles().filter(|handle| is_flag(*handle));
    let blocks = checks.map(|check| {
        let mut rest = check + 1..code.handles().end;
        let throws = rest.find(|handle| code.instruction(*handle).opcode == op::ATHROW);
        let end = throws.unwrap_or(code.handles().end - 1);
        code.position(check + 1)..code.position(end)
    });
    blocks.collect()
}
