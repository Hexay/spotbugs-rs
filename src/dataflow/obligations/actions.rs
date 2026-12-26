//! Port of `InstructionActionCache`: which obligations an instruction creates or meets.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::analysis::{Action, MemberId, Obligations, RESULT_SET, STATEMENT};
use crate::cfg::{Handle, Instruction, Location};
use crate::classfile::instructions::op;
use crate::classfile::ClassFile;
use crate::dataflow::{arguments, Dataflow, Knowledge, TypeFrames};
use crate::nullness::annotated::{of_method, of_parameter};
use crate::types::Type;

const WILL_CLOSE: &str = "javax/annotation/WillClose";

pub struct Actions<'a> {
    pub obligations: &'a Obligations,
    pub knowledge: Knowledge<'a>,
    pub types: Rc<Dataflow<TypeFrames<'a>>>,
    /// By instruction, as in the original, although there can be several blocks with it.
    known: RefCell<HashMap<Handle, Rc<[Action]>>>,
}

impl<'a> Actions<'a> {
    pub fn new(
        obligations: &'a Obligations,
        knowledge: Knowledge<'a>,
        types: Rc<Dataflow<TypeFrames<'a>>>,
    ) -> Self {
        Self { obligations, knowledge, types, known: RefCell::default() }
    }

    pub fn at(&self, at: Location, instruction: &Instruction) -> Rc<[Action]> {
        if let Some(known) = self.known.borrow().get(&at.handle) {
            return known.clone();
        }
        let actions: Rc<[Action]> = match instruction.opcode {
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => self.of_call(at, instruction),
            // TODO: log errors.
            op::PUTFIELD | op::PUTSTATIC | op::ARETURN => self.of_escape(at).unwrap_or_default(),
            _ => Vec::new(),
        }
        .into();
        self.known.borrow_mut().insert(at.handle, actions.clone());
        actions
    }

    fn of_call(&self, at: Location, call: &Instruction) -> Vec<Action> {
        let Some(called) = call.member() else { return Vec::new() };
        let Knowledge { classes, members, .. } = self.knowledge;
        let resolved = members.method(classes, MemberId::as_ref(called), called.is_static);
        self.obligations.catch_up(classes, members);
        let class = classes.get(&resolved.class).ok().filter(|_| resolved.is_resolved);
        let declared = class.as_ref().and_then(|class| {
            let method = resolved.find_in(&class.methods)?;
            Some((&**class as &ClassFile, method))
        });
        let closes = called.name.starts_with("close");
        let is_annotated = |(class, method)| of_method(class, method).contains_key(&will_close());
        if closes && called.descriptor.ends_with(")V") && declared.is_some_and(is_annotated) {
            return vec![Action::Clear];
        }
        let mut actions = self.obligations.actions(classes, called);
        if !actions.is_empty() {
            return actions;
        }
        for (index, (kind, depth)) in arguments(&called.descriptor).into_iter().enumerate() {
            let is_annotated = |(class, method)| {
                of_parameter(class, method, index).contains_key(&will_close())
            };
            let is_closed = closes
                || kind == "Ljava/io/Closeable;"
                || declared.is_some_and(is_annotated);
            if !is_closed {
                continue;
            }
            // TODO: log errors.
            let Ok(frame) = self.types.at(at) else { break };
            let Ok(argument) = frame.stack_value(depth) else { break };
            let Ok(found) = self.obligations.of_type(classes, &argument.kind) else { break };
            actions.extend(found.map(Action::Delete));
        }
        actions
    }

    /// For an object that is stored or returned.
    fn of_escape(&self, at: Location) -> Option<Vec<Action>> {
        let frame = self.types.at(at).ok()?;
        let found = self.obligations.of_type(self.knowledge.classes, &frame.peek().ok()?.kind);
        let obligation = found.ok()??;
        let mut actions = vec![Action::Delete(obligation)];
        if self.obligations.name(obligation) == RESULT_SET {
            let statement = Type::of_class(STATEMENT);
            let statement = self.obligations.of_type(self.knowledge.classes, &statement).ok()?;
            actions.extend(statement.map(Action::Delete));
        }
        Some(actions)
    }
}

fn will_close() -> String {
    WILL_CLOSE.to_owned()
}
