//! Port of `FindSqlInjection`: SQL statements that are put together from strings.

use super::analyzed_method::argument;
use super::context::{ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use super::sql_text::{is_safe_value, Failure, StringAppends};
use super::string_passthru::LinkedMethods;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::cfg::{Cfg, Loadable, Location};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::classfile::{reader, MemberRef};
use crate::dataflow::{AnalysisError, Dataflow, Result, ValueNumber, ValueNumbering};

const PREPARE_PARAMETERS: [&str; 6] = ["", "I", "II", "III", "[I", "[Ljava/lang/String;"];

const EXECUTE_METHODS: [(&str, &str); 14] = [
    ("executeQuery", "(Ljava/lang/String;)Ljava/sql/ResultSet;"),
    ("executeUpdate", "(Ljava/lang/String;)I"),
    ("executeUpdate", "(Ljava/lang/String;I)I"),
    ("executeUpdate", "(Ljava/lang/String;[I)I"),
    ("executeUpdate", "(Ljava/lang/String;[Ljava/lang/String;)I"),
    ("executeLargeUpdate", "(Ljava/lang/String;)J"),
    ("executeLargeUpdate", "(Ljava/lang/String;I)J"),
    ("executeLargeUpdate", "(Ljava/lang/String;[I)J"),
    ("executeLargeUpdate", "(Ljava/lang/String;[Ljava/lang/String;)J"),
    ("execute", "(Ljava/lang/String;)Z"),
    ("execute", "(Ljava/lang/String;I)Z"),
    ("execute", "(Ljava/lang/String;[I)Z"),
    ("execute", "(Ljava/lang/String;[Ljava/lang/String;)Z"),
    ("addBatch", "(Ljava/lang/String;)V"),
];

#[derive(Default)]
pub struct SqlInjection(Option<Methods>);

struct Methods {
    prepare: LinkedMethods,
    execute: LinkedMethods,
}

impl From<Failure> for AnalysisError {
    fn from(_: Failure) -> Self {
        Self::Failed("RuntimeException".to_owned())
    }
}

pub fn visit(
    this: &mut SqlInjection,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> reader::Result<()> {
    let methods = this.0.get_or_insert_with(|| Methods::new(class));
    if !methods.are_mentioned(class) {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        // TODO: log the errors.
        if methods.analyze(&method, &mut found, bugs).is_ok() {
            std::mem::take(&mut found).report(bugs);
        }
    }
    found.report(bugs);
    Ok(())
}

impl Methods {
    fn new(class: &ClassContext) -> Self {
        let passthru = &class.shared.string_passthru;
        let method = |class, name, descriptor: &str| {
            (MemberId::unresolved(MemberRef { class, name, descriptor }, false), 0)
        };
        let prepare = PREPARE_PARAMETERS.map(|others| {
            let descriptor = format!("(Ljava/lang/String;{others})Ljava/sql/PreparedStatement;");
            method("java/sql/Connection", "prepareStatement", &descriptor)
        });
        let execute = EXECUTE_METHODS
            .map(|(name, descriptor)| method("java/sql/Statement", name, descriptor));
        Self {
            prepare: passthru.linked_methods(prepare),
            execute: passthru.linked_methods(execute),
        }
    }

    fn are_mentioned(&self, class: &ClassContext) -> bool {
        class.class.constants.members().any(|member| {
            [false, true].iter().any(|is_static| {
                let id = MemberId::unresolved(member, *is_static);
                self.prepare.contains_key(&id) || self.execute.contains_key(&id)
            })
        })
    }

    fn analyze(
        &self,
        method: &MethodContext,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let analyses = method.analyses()?;
        let cfg = &analyses.cfg;
        let numbers = analyses.value_numbers()?;
        let passed_on = self.passed_parameters(method, &numbers.analysis);
        let appends = StringAppends::of_method(method, &analyses)?;
        let constants = analyses.constants()?;
        for at in cfg.locations() {
            let instruction = cfg.code.instruction(at.handle);
            let Some(called) = instruction.reference().filter(|_| instruction.is_call()) else {
                continue;
            };
            let id = MemberId::unresolved(called, instruction.opcode == op::INVOKESTATIC);
            let (kind, parameters) = match (self.prepare.get(&id), self.execute.get(&id)) {
                (Some(prepare), _) => {
                    ("SQL_PREPARED_STATEMENT_GENERATED_FROM_NONCONSTANT_STRING", prepare)
                }
                (_, Some(execute)) => ("SQL_NONCONSTANT_STRING_PASSED_TO_EXECUTE", execute),
                _ => continue,
            };
            let constant = argument(&constants.at(at)?, called, parameters[0])?.clone();
            let value = *argument(&numbers.at(at)?.frame, called, parameters[0])?;
            if matches!(constant, Some(Loadable::String(_)))
                || passed_on.contains(&value)
                || origin(cfg, numbers, value).is_some_and(|origin| is_safe_value(cfg, origin))
            {
                continue;
            }
            let position = cfg.code.position(at.handle);
            let bug = describe(method, cfg, kind, &appends, position);
            found.add(bug, method.source_line_of(cfg, at), bugs);
        }
        Ok(())
    }

    /// The values of those parameters of a method for which its callers are responsible.
    fn passed_parameters(
        &self,
        method: &MethodContext,
        numbers: &ValueNumbering,
    ) -> Vec<ValueNumber> {
        let member = method.method;
        let is_static = member.access & ACC_STATIC != 0;
        let class = &method.class.class.name;
        let id = MemberRef { class, name: &member.name, descriptor: &member.descriptor };
        let id = MemberId::unresolved(id, is_static);
        let indexes = [&self.prepare, &self.execute].into_iter().filter_map(|all| all.get(&id));
        let first = usize::from(!is_static);
        let slot_of = |index: &usize| {
            let before = argument_types(&member.descriptor).take(*index);
            first + before.map(size_of).sum::<usize>()
        };
        indexes.flatten().map(|index| numbers.entry_value(slot_of(index))).collect()
    }
}

/// `getValueNumberCreationLocation`
fn origin(
    cfg: &Cfg,
    numbers: &Dataflow<ValueNumbering>,
    value: ValueNumber,
) -> Option<Location> {
    cfg.locations().find(|at| {
        cfg.code.instruction(at.handle).produced() == 1
            && numbers.after(*at).is_ok_and(|fact| fact.frame.peek().is_ok_and(|top| *top == value))
    })
}

fn describe(
    method: &MethodContext,
    cfg: &Cfg,
    kind: &str,
    appends: &StringAppends,
    position: i32,
) -> BugInstance {
    let mut priority = LOW_PRIORITY;
    let mut is_serious = false;
    if appends.append.is_seen(position) {
        if appends.open_quote.is_seen(position) && appends.close_quote.is_seen(position) {
            priority = HIGH_PRIORITY;
        } else if appends.comma.is_seen(position) {
            priority = NORMAL_PRIORITY;
        }
        if !appends.unsafe_append.is_seen(position) {
            priority += 2;
        } else if appends.serious_taint.is_seen(position) {
            priority -= 1;
            is_serious = true;
        } else if !appends.taint.is_seen(position) {
            priority += 1;
        }
    }
    let mut bug = method.method_gen_bug(kind, priority, cfg);
    if is_serious {
        let text = "non-constant SQL string involving HTTP taint";
        bug.annotations.push(BugAnnotation::string(text));
    }
    bug
}
