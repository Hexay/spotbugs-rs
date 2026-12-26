//! Ports of `ForwardTypeQualifierDataflowAnalysis` and `BackwardTypeQualifierDataflowAnalysis`:
//! which values have a type qualifier, and which ones will need it.

mod ends;
mod facts;
mod validation;
mod values;

use std::rc::Rc;

use super::{
    called_method, method_of, Analysis, Dataflow, Knowledge, MethodAnalyses, Result, ValueNumber,
    ValueNumbering,
};
use crate::analysis::MemberId;
use crate::cfg::{Cfg, Direction, EdgeId, Handle, Location};
use crate::fast_hash::FastSet;
use crate::nullness::{QualifierId, TypeQualifier};
use ends::{Builder, Ends};
pub use facts::QualifierFacts;
pub use values::{FlowEnd, FlowEndKind, FlowValue, QualifiedValues};

pub type QualifierDataflow<'a> = Dataflow<QualifierFlow<'a>>;

/// What the analyses of a method have in common, whatever the qualifier.
pub struct QualifiedMethod<'a> {
    pub cfg: Rc<Cfg>,
    pub knowledge: Knowledge<'a>,
    pub numbers: Rc<Dataflow<ValueNumbering<'a>>>,
    pub id: Rc<MemberId>,
    /// `XMethod.isIdentity`
    pub is_identity: bool,
    /// Calls that box or unbox their argument.
    conversions: FastSet<Handle>,
}

pub struct QualifierFlow<'a> {
    method: Rc<QualifiedMethod<'a>>,
    ends: Ends,
    is_strict: bool,
    /// The analysis goes backward if there is a forward one.
    forward: Option<Rc<QualifierDataflow<'a>>>,
}

impl<'a> QualifiedMethod<'a> {
    pub fn new(analyses: &MethodAnalyses<'a>, is_identity: bool) -> Result<Self> {
        let cfg = analyses.cfg.clone();
        let knowledge = analyses.knowledge();
        let numbers = analyses.value_numbers()?.clone();
        let conversions = cfg.locations().map(|at| at.handle).filter(|handle| {
            let called = called_method(cfg.code.instruction(*handle), knowledge);
            called.is_some_and(|called| is_conversion(&called))
        });
        let conversions = conversions.collect();
        let id = method_of(&cfg.code, knowledge);
        Ok(Self { cfg, knowledge, numbers, id, is_identity, conversions })
    }

    /// Whether unknown values conflict with the qualifier.
    pub fn checks_strictly(&self, qualifier: &TypeQualifier) -> bool {
        qualifier.is_strict && !self.is_identity
    }
}

/// `isIdentifyFunctionForTypeQualifiers`. The name of `charValue` does not match.
fn is_conversion(called: &MemberId) -> bool {
    if !called.class.starts_with("java/lang") || called.class.starts_with('[') {
        return false;
    }
    let parameters = &called.descriptor[1..];
    if called.is_static {
        return called.name == "valueOf" && parameters[1..].starts_with(')');
    }
    let simple = called.class.rsplit(['/', '$']).next().unwrap_or_default();
    let primitive = if simple == "Integer" { "int".to_owned() } else { simple.to_lowercase() };
    called.name.strip_suffix("Value") == Some(&primitive) && parameters.starts_with(')')
}

impl<'a> QualifierFlow<'a> {
    /// `facts` are those found in other methods.
    pub fn forward(
        method: &Rc<QualifiedMethod<'a>>,
        qualifier: QualifierId,
        facts: &QualifierFacts,
    ) -> Result<Self> {
        let ends = Builder::new(method, qualifier, facts).sources()?;
        Ok(Self::new(method, qualifier, ends, None))
    }

    pub fn backward(
        forward: &Rc<QualifierDataflow<'a>>,
        qualifier: QualifierId,
        facts: &QualifierFacts,
    ) -> Result<Self> {
        let method = &forward.analysis.method;
        let ends = Builder::new(method, qualifier, facts).sinks()?;
        Ok(Self::new(method, qualifier, ends, Some(forward.clone())))
    }

    fn new(
        method: &Rc<QualifiedMethod<'a>>,
        qualifier: QualifierId,
        ends: Ends,
        forward: Option<Rc<QualifierDataflow<'a>>>,
    ) -> Self {
        let qualifier = method.knowledge.nullness.qualifiers.get(qualifier);
        let is_strict = method.checks_strictly(&qualifier);
        Self { method: method.clone(), ends, is_strict, forward }
    }

    pub fn ends_at(&self, at: Location) -> &[Rc<FlowEnd>] {
        self.ends.get(&at).map_or(&[], Vec::as_slice)
    }

    /// `pruneConflictingValues`. The forward fact is slow to get and often not needed.
    fn prune(
        &self,
        fact: &mut QualifiedValues,
        forward: impl FnOnce(&QualifierDataflow<'a>) -> Result<QualifiedValues>,
    ) -> Result<()> {
        let Some(dataflow) = self.forward.as_ref().filter(|_| !fact.is_empty()) else {
            return Ok(());
        };
        let forward = forward(dataflow)?;
        let is_conflict = |value: &ValueNumber| {
            forward.get(*value).conflicts(fact.get(*value), self.is_strict)
        };
        let conflicts: Vec<_> = fact.values().filter(is_conflict).collect();
        conflicts.into_iter().for_each(|value| fact.prune(value));
        Ok(())
    }
}

impl<'a> Analysis for QualifierFlow<'a> {
    type Fact = QualifiedValues;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.method.cfg
    }

    fn direction(&self) -> Direction {
        match self.forward {
            None => Direction::Forward,
            Some(_) => Direction::Backward,
        }
    }

    fn top(&self) -> QualifiedValues {
        QualifiedValues::top()
    }

    fn entry_fact(&self) -> Result<QualifiedValues> {
        Ok(QualifiedValues::default())
    }

    fn is_top(&self, fact: &QualifiedValues) -> bool {
        fact.is_top
    }

    fn is_same(&self, a: &QualifiedValues, b: &QualifiedValues) -> bool {
        a.is_same(b)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut QualifiedValues) -> Result<()> {
        if fact.is_top {
            return Ok(());
        }
        self.prune(fact, |forward| forward.after(at))?;
        if self.method.conversions.contains(&at.handle) {
            let numbers = &self.method.numbers;
            let before = *numbers.at(at)?.frame.stack_value(0)?;
            let after = *numbers.after(at)?.frame.stack_value(0)?;
            fact.copy_info(before, after);
            return Ok(());
        }
        self.ends_at(at).iter().for_each(|end| fact.model(end));
        Ok(())
    }

    fn transfer_edge(&self, edge: EdgeId, fact: &mut QualifiedValues) -> Result<()> {
        self.prune(fact, |forward| forward.on_edge(edge))?;
        let numbers = &self.method.numbers;
        let edge = self.method.cfg.edge(edge);
        let target = &numbers.start(edge.target).frame;
        let source = &numbers.result(edge.source).frame;
        if fact.is_top || !target.is_valid() || !source.is_valid() {
            return Ok(());
        }
        for (target, source) in target.slots().iter().zip(source.slots()) {
            if target != source && target.has_flag(ValueNumber::PHI_NODE) {
                match self.forward {
                    None => fact.propagate_across_phi(*source, *target),
                    Some(_) => fact.propagate_across_phi(*target, *source),
                }
            }
        }
        Ok(())
    }

    fn meet(
        &self,
        fact: QualifiedValues,
        _: EdgeId,
        result: &mut QualifiedValues,
        _: bool,
    ) -> Result<()> {
        if result.is_top {
            *result = fact;
        } else if !fact.is_top {
            result.merge(&fact);
        }
        Ok(())
    }

    fn describe(&self, fact: &QualifiedValues) -> String {
        format!("{fact:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::is_conversion;
    use crate::analysis::MemberId;
    use crate::classfile::MemberRef;

    #[test]
    fn recognizes_conversions() {
        let is_conversion = |class, name, descriptor, is_static| {
            is_conversion(&MemberId::declared(MemberRef { class, name, descriptor }, is_static))
        };
        assert!(is_conversion("java/lang/Integer", "valueOf", "(I)Ljava/lang/Integer;", true));
        assert!(!is_conversion("java/lang/Integer", "valueOf", "(II)Ljava/lang/Integer;", true));
        assert!(is_conversion("java/lang/Integer", "intValue", "()I", false));
        assert!(!is_conversion("java/lang/Integer", "longValue", "()J", false));
        assert!(!is_conversion("java/lang/Character", "charValue", "()C", false));
    }
}
