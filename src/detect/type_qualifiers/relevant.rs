//! Ports of `NoteDirectlyRelevantTypeQualifiers` and `jsr305.Analysis`: which type qualifiers
//! matter to a method.

use std::collections::HashMap;

use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::dataflow::{called_method, method_of, Knowledge, MethodAnalyses};
use crate::detect::annotation_retention::JAVA_5;
use crate::detect::context::{ClassContext, ACC_STATIC};
use crate::java::JavaHashMap;
use crate::nullness::{Element, QualifierId, QualifierKey, When};

/// `DirectlyRelevantTypeQualifiersDatabase`
pub type RelevantQualifiers = HashMap<MemberId, Vec<QualifierId>>;

type QualifierSet = JavaHashMap<QualifierKey, ()>;

pub fn note(
    found: &mut RelevantQualifiers,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    if class.class.major < JAVA_5 {
        return Ok(());
    }
    let knowledge = class.shared.knowledge();
    for method in class.methods_with_code() {
        let id = MemberRef {
            class: &class.class.name,
            name: &method.method.name,
            descriptor: &method.method.descriptor,
        };
        let id = MemberId::declared(id, method.method.access & ACC_STATIC != 0);
        let mut relevant = QualifierSet::new();
        elements_of(&id).for_each(|element| add_applications(knowledge, &element, &mut relevant));
        for instruction in method.instructions() {
            let instruction = instruction?;
            if !(op::GETSTATIC..=op::PUTFIELD).contains(&instruction.opcode) {
                continue;
            }
            let is_static = matches!(instruction.opcode, op::GETSTATIC | op::PUTSTATIC);
            let field = method.member(&instruction)?;
            let field = knowledge.members.field(knowledge.classes, field, is_static);
            add_applications(knowledge, &Element::Field((*field).clone()), &mut relevant);
        }
        if !relevant.is_empty() {
            found.insert(id, relevant.keys().map(|key| key.id).collect());
        }
    }
    Ok(())
}

/// A method and its parameters.
fn elements_of(method: &MemberId) -> impl Iterator<Item = Element> + '_ {
    let parameters = 0..argument_count(&method.descriptor);
    let parameters = parameters.map(|index| Element::Parameter(method.clone(), index));
    std::iter::once_with(|| Element::Method(method.clone())).chain(parameters)
}

/// `addKnownTypeQualifiers`
fn add_applications(knowledge: Knowledge, element: &Element, relevant: &mut QualifierSet) {
    for (id, when) in knowledge.nullness().applications(element) {
        if when != When::Unknown {
            relevant.insert(knowledge.nullness.qualifiers.key(id), ());
        }
    }
}

/// `getRelevantTypeQualifiers`, without `@Nonnull`.
pub fn relevant_to(analyses: &MethodAnalyses, noted: &RelevantQualifiers) -> Vec<QualifierId> {
    let knowledge = analyses.knowledge();
    let code = &analyses.cfg.code;
    let method = method_of(code, knowledge);
    let mut relevant = QualifierSet::new();
    let add_noted = |method: &MemberId, relevant: &mut QualifierSet| {
        for id in noted.get(method).into_iter().flatten() {
            relevant.insert(knowledge.nullness.qualifiers.key(*id), ());
        }
    };
    add_noted(&method, &mut relevant);
    add_effective(knowledge, &method, &mut relevant);
    for at in analyses.cfg.locations() {
        if let Some(called) = called_method(code.instruction(at.handle), knowledge) {
            add_effective(knowledge, &called, &mut relevant);
        }
    }
    if !method.is_static {
        let visited = knowledge.nullness().visit_overridden(&method, &mut |overridden| {
            add_noted(&overridden, &mut relevant);
            true
        });
        if knowledge.classes.problems.check_anywhere(visited).is_none() {
            return Vec::new();
        }
    }
    relevant.keys().map(|key| key.id).filter(|id| *id != QualifierId::NONNULL).collect()
}

/// `addEffectiveRelevantQualifiers`
fn add_effective(knowledge: Knowledge, method: &MemberId, relevant: &mut QualifierSet) {
    for key in knowledge.nullness.qualifiers.known() {
        let applies =
            |element| knowledge.nullness().effective_for(key.id, &element).is_some();
        if elements_of(method).any(applies) {
            relevant.insert(key, ());
        }
    }
}
