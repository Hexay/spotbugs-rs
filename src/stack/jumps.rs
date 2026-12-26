//! Port of `OpcodeStack.JumpInfoFactory`: what is known at the jump targets of methods with loops.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::field_summary::FieldSummary;
use super::item::Items;
use super::machine::OpcodeStack;
use super::operands::Subject;
use super::scan::Walk;
use crate::analysis::{MemberId, Members};

const MAX_ITERATIONS: u32 = 40;

type SharedItems = Rc<RefCell<Items>>;

/// Clones share their lists: a merge at a known target is seen by every later detector.
#[derive(Clone)]
pub struct JumpEntry {
    pub locals: SharedItems,
    /// Set if the stack was not empty when the target was found.
    pub stack: Option<SharedItems>,
}

impl JumpEntry {
    pub fn new(locals: &Items, stack: &Items) -> Self {
        let share = |items: &Items| Rc::new(RefCell::new(items.clone()));
        Self { locals: share(locals), stack: (!stack.is_empty()).then(|| share(stack)) }
    }
}

/// By program counter.
pub type JumpInfo = BTreeMap<i32, JumpEntry>;

/// Class, name and descriptor.
type MethodKey = (String, String, String);

/// What the simulation knows beyond the method it runs.
#[derive(Default)]
pub struct StackKnowledge {
    pub members: Members,
    pub fields: FieldSummary,
    jumps: RefCell<HashMap<MethodKey, Option<Rc<JumpInfo>>>>,
}

impl StackKnowledge {
    pub fn new(members: Members) -> Self {
        Self { members, ..Self::default() }
    }

    /// `AnalysisCache.purgeAllMethodAnalysis`, at the start of each pass.
    pub fn forget_jumps(&mut self) {
        self.jumps.get_mut().clear();
    }

    pub(super) fn jump_info(&self, subject: &Subject) -> Option<Rc<JumpInfo>> {
        if subject.code.has_back_branch() { self.jump_targets(subject) } else { None }
    }

    /// Also for methods without loops, whose stack simulation does not start from it.
    pub fn jump_targets(&self, subject: &Subject) -> Option<Rc<JumpInfo>> {
        let method = subject.method;
        let key = (subject.class.name.clone(), method.name.clone(), method.descriptor.clone());
        if let Some(known) = self.jumps.borrow().get(&key) {
            return known.clone();
        }
        let jumps = compute(subject).map(Rc::new);
        self.jumps.borrow_mut().insert(key, jumps.clone());
        jumps
    }
}

/// Simulates the method until the values at backwards jumps no longer change.
fn compute(subject: &Subject) -> Option<JumpInfo> {
    let problems = &subject.classes.problems;
    let id = MemberId::of_member(&subject.class.name, subject.method);
    let has_back_branch = subject.code.has_back_branch();
    let mut stack = OpcodeStack::for_jump_info();
    let mut iteration = 1;
    loop {
        stack.enter(subject);
        for at in Walk::new(*subject) {
            let at = at.ok()?;
            stack.prepare(&at);
            stack.execute(&at);
        }
        if has_back_branch != stack.backwards_branch && !stack.encountered_top {
            problems.log(format!(
                "For {id}, mismatch on existence of backedge: {has_back_branch} for \
                 precomputation, {} for bytecode analysis",
                stack.backwards_branch
            ));
        }
        if stack.changed_by_new_target {
            iteration = 1;
        }
        iteration += 1;
        let is_endless = iteration > MAX_ITERATIONS + 1;
        if is_endless {
            let size = subject.code.attribute_length;
            problems.log(format!(
                "Iterative jump info didn't converge after {iteration} iterations in {id}, \
                 size {size}"
            ));
        }
        if is_endless || !(stack.changed_by_backwards_branch && stack.backwards_branch) {
            return Some(stack.into_jump_info());
        }
    }
}
