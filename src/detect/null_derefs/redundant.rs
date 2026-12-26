//! Needless tests for null.

use super::finder::RedundantBranch;
use super::properties::{CHECKED_VALUE, CREATED_DEAD_CODE, WOULD_HAVE_BEEN_A_KABOOM};
use super::{unknown_variable, MethodSearch};
use crate::bugs::{
    BugAnnotation, SourceLine, WarningProperties, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{BlockId, EdgeId, Location};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{NullValue, Result, ValueNumber};

const NULL_TEST: &str = "RCN_REDUNDANT_NULLCHECK_OF_NULL_VALUE";

/// Where the two upper values on the stack come from, and whether the first is from a field.
#[derive(Default)]
struct Sources {
    first: Option<BugAnnotation>,
    second: Option<BugAnnotation>,
    is_field: bool,
}

impl MethodSearch<'_, '_> {
    /// `foundRedundantNullCheck`
    pub(super) fn report_redundant(&mut self, branch: &RedundantBranch) {
        let RedundantBranch { at, first, second, infeasible } = *branch;
        if first.has_flags(NullValue::PARAMETER) && !first.was_used() {
            return;
        }
        let pc = self.position(at);
        let sources = self.sources(pc).unwrap_or_default();
        let (makes_dead_code, throws) = infeasible.map_or((false, false), |e| self.skipped(e));
        let is_checked = first.is_checked() || second.is_some_and(NullValue::is_checked);
        let (mut kind, mut priority) = match second {
            None => {
                if self.method.is_generated_for_resources(pc).unwrap_or(false) {
                    return;
                }
                let is_minor = throws && (first.is_null() || !sources.is_field);
                let (kind, priority) = if first.is_null() {
                    (NULL_TEST, NORMAL_PRIORITY)
                } else {
                    let priority = if is_checked { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                    ("RCN_REDUNDANT_NULLCHECK_OF_NONNULL_VALUE", priority)
                };
                (kind, priority + i32::from(is_minor))
            }
            Some(second) if first.is_null() && second.is_null() => {
                ("RCN_REDUNDANT_COMPARISON_TWO_NULL_VALUES", NORMAL_PRIORITY)
            }
            Some(_) => {
                let priority = if is_checked { NORMAL_PRIORITY } else { LOW_PRIORITY };
                ("RCN_REDUNDANT_COMPARISON_OF_NULL_AND_NONNULL_VALUE", priority)
            }
        };
        let used_at = second.and_then(NullValue::use_location).or(first.use_location());
        if used_at.is_some() {
            priority = HIGH_PRIORITY;
            kind = "RCN_REDUNDANT_NULLCHECK_WOULD_HAVE_BEEN_A_NPE";
        }
        let is_known_non_null = second.is_none() && !first.is_null();
        priority += i32::from(!makes_dead_code || throws && is_known_non_null);
        if priority > LOW_PRIORITY {
            return;
        }
        let Ok(variable) = self.tested_variable(at) else { return };
        if matches!(&variable, Some(local @ BugAnnotation::LocalVariable(_)) if !local.is_significant())
        {
            if kind == NULL_TEST {
                return;
            }
            priority += 1;
        }

        let mut bug = self.method.plain_bug(kind, priority);
        let before = bug.annotations.len();
        let second_source = sources.second.filter(|_| second.is_some());
        for source in [variable, sources.first, second_source].into_iter().flatten() {
            if !bug.annotations[before..].iter().any(|known| known.is_equal(&source)) {
                bug.annotations.push(source);
            }
        }
        if bug.annotations.len() == before {
            if kind == NULL_TEST {
                return;
            }
            // The original forgets here that it lowered the priority in generated methods.
            bug.priority = priority + 1;
            bug.annotations.push(unknown_variable());
        }
        if let Some(used_at) = used_at {
            let line = self.line(used_at, SourceLine::DEFAULT_ROLE);
            bug.annotations.push(BugAnnotation::SourceLine(line));
        }
        if self.method.class.shared.is_relaxed {
            let mut properties = WarningProperties::default();
            for (is_set, property) in [
                (is_checked, CHECKED_VALUE),
                (used_at.is_some(), WOULD_HAVE_BEEN_A_KABOOM),
                (makes_dead_code, CREATED_DEAD_CODE),
            ] {
                if is_set {
                    properties.add(property);
                }
            }
            self.decorate(&mut bug, properties, at);
        }
        self.accumulate(bug, self.line(at, "SOURCE_REDUNDANT_NULL_CHECK"));
    }

    /// Whether only the test makes the code after an edge unreachable, and whether that code just
    /// throws an exception.
    fn skipped(&self, edge: EdgeId) -> (bool, bool) {
        let target = self.cfg.edge(edge).target;
        let block = self.cfg.block(target);
        let first = block.first().map(|handle| self.cfg.code.instruction(handle));
        let is_goto = |first: Option<&crate::cfg::Instruction>| first.is_none_or(|i| i.is_goto());
        let is_empty = block.thrower.is_none() && is_goto(first)
            || self.cfg.incoming(target).len() > 1;
        if is_empty {
            return (false, false);
        }
        let is_dead = !self.was_dead(target) && self.nulls.start(target).frame.is_top();
        (is_dead, self.is_thrower(target))
    }

    fn is_thrower(&self, block: BlockId) -> bool {
        let Some(first) = self.cfg.block(block).first() else { return false };
        let code = &self.cfg.code;
        for handle in (first..code.handles().end).take(7) {
            let instruction = code.instruction(handle);
            if instruction.opcode == op::ATHROW {
                return true;
            }
            if instruction.is_branch() || instruction.is_return() {
                return false;
            }
        }
        false
    }

    /// From the operand stack, without dataflow analysis. `None` for unreachable code.
    fn sources(&self, pc: i32) -> Option<Sources> {
        let mut scan = self.method.stack_scan();
        let read = |known: reader::Result<_>| known.ok().flatten();
        while read(scan.next())?.instruction.pc as i32 != pc {}
        let first = scan.stack.item(0);
        let second = scan.stack.item(1);
        let (first, second) = (first.borrow(), second.borrow());
        Some(Sources {
            first: self.method.member_source(&first),
            second: self.method.member_source(&second),
            is_field: first.field().is_some(),
        })
    }

    /// An error if it is a class, which is not worth reporting.
    fn tested_variable(&self, at: Location) -> std::result::Result<Option<BugAnnotation>, ()> {
        let known = || -> Result<Option<_>> {
            let numbers = self.numbers.at(at)?;
            if !numbers.frame.is_valid() {
                return Ok(None);
            }
            let depth = self.cfg.code.instruction(at.handle).consumed() - 1;
            let value = *numbers.frame.stack_value(depth)?;
            Ok(Some((value, numbers)))
        };
        let Ok(Some((value, numbers))) = known() else { return Ok(None) };
        if value.has_flag(ValueNumber::CLASS_OBJECT) {
            return Err(());
        }
        Ok(self.variable(at, value, &numbers))
    }
}
