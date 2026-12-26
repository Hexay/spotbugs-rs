//! Port of `TypeQualifierDatabase`: what the analysis of a method tells about calls of it.

use std::collections::HashMap;

use super::{FlowValue, QualifiedMethod, QualifierDataflow};
use crate::analysis::MemberId;
use crate::cfg::ENTRY;
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::dataflow::Result;
use crate::nullness::{Element, QualifierId, When};

#[derive(Default)]
pub struct QualifierFacts {
    returned: HashMap<(MemberId, QualifierId), When>,
    parameters: HashMap<(MemberId, usize, QualifierId), When>,
}

impl QualifierFacts {
    pub(super) fn returned(&self, method: &MemberId, id: QualifierId) -> Option<When> {
        self.returned.get(&(method.clone(), id)).copied()
    }

    pub(super) fn parameter(
        &self,
        method: &MemberId,
        index: usize,
        id: QualifierId,
    ) -> Option<When> {
        self.parameters.get(&(method.clone(), index, id)).copied()
    }

    /// `ForwardTypeQualifierDataflowFactory.populateDatabase`
    pub fn note_returned(
        &mut self,
        method: &QualifiedMethod,
        id: QualifierId,
        flow: &QualifierDataflow,
    ) -> Result<()> {
        let own = Element::Method((*method.id).clone());
        if method.id.descriptor.ends_with(")V")
            || method.knowledge.nullness().effective_for(id, &own).is_some()
        {
            return Ok(());
        }
        let mut returned = FlowValue::Top;
        for at in method.cfg.locations() {
            let opcode = method.cfg.code.instruction(at.handle).opcode;
            if (op::IRETURN..=op::ARETURN).contains(&opcode) {
                let value = *method.numbers.at(at)?.frame.peek()?;
                returned = returned.meet(flow.at(at)?.get(value));
            }
        }
        if let Some(when) = returned.certain() {
            self.returned.insert(((*method.id).clone(), id), when);
        }
        Ok(())
    }

    /// `BackwardTypeQualifierDataflowFactory.populateDatabase`
    pub fn note_parameters(
        &mut self,
        method: &QualifiedMethod,
        id: QualifierId,
        flow: &QualifierDataflow,
    ) {
        if method.is_identity {
            return;
        }
        let mut local = usize::from(!method.id.is_static);
        for (index, kind) in argument_types(&method.id.descriptor).enumerate() {
            let value = method.numbers.analysis.entry_value(local);
            local += size_of(kind);
            let needed = flow.result(ENTRY).get(value).certain();
            let parameter = Element::Parameter((*method.id).clone(), index);
            let is_known = method.knowledge.nullness().effective_for(id, &parameter).is_some();
            if let Some(when) = needed.filter(|_| !is_known) {
                self.parameters.insert(((*method.id).clone(), index, id), when);
            }
        }
    }
}
