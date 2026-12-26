//! The state of `OpcodeStack`, and how it is merged where jumps meet.

use super::item::{Item, ItemRef, Items};
use super::jumps::{JumpEntry, JumpInfo};
use super::kind::SpecialKind::NonNegative;
use super::merge::merge_lists;
use super::operands::{argument_types, At, Result, StackError, Subject};
use super::{stack_maps, trace};

const ACC_STATIC: u16 = 0x0008;

#[derive(Default)]
pub struct OpcodeStack {
    pub(super) stack: Items,
    pub(super) locals: Items,
    last_update: Vec<i32>,
    /// Nothing is known: the instruction looks unreachable or the simulation failed.
    pub(super) is_top: bool,
    pub(super) reach_only_by_branch: bool,
    pub(super) encountered_top: bool,
    pub(super) backwards_branch: bool,
    pub(super) jumps: JumpInfo,
    pub(super) changed_by_backwards_branch: bool,
    pub(super) changed_by_new_target: bool,
    /// Progress in recognising `cond ? 1 : 0` and `cond ? 0 : 1`; 3 is a match.
    pub(super) one_zero_state: u8,
    pub(super) zero_one_state: u8,
    pub(super) register_tested_non_negative: i32,
    /// Where the value of `x == null ? 1 : 0` arrives, and whether 1 means null.
    pub(super) null_test_result: Option<(i32, bool)>,
    is_merged: bool,
    /// Asking for a missing stack item fails here; detectors get a placeholder.
    is_computing_jumps: bool,
}

impl OpcodeStack {
    pub(super) fn for_jump_info() -> Self {
        Self { register_tested_non_negative: -1, is_computing_jumps: true, ..Self::default() }
    }

    pub(super) fn for_detector(subject: &Subject) -> Self {
        let mut stack = Self { register_tested_non_negative: -1, ..Self::default() };
        stack.enter(subject);
        if let Some(jumps) = subject.known.jump_info(subject) {
            stack.jumps = jumps.as_ref().clone();
        }
        stack
    }

    /// For detectors with `@CustomUserValue`, which cannot use what the others know about jumps.
    pub(super) fn with_user_values(subject: &Subject) -> Self {
        let mut stack = Self { register_tested_non_negative: -1, ..Self::default() };
        stack.enter(subject);
        if subject.code.has_back_branch() {
            stack.jumps = stack_maps::jump_targets(subject).unwrap_or_default();
        }
        stack
    }

    /// `resetForMethodEntry0`, which keeps the jump targets found so far.
    pub(super) fn enter(&mut self, subject: &Subject) {
        trace::method(subject);
        self.clear();
        self.is_top = false;
        self.reach_only_by_branch = false;
        self.encountered_top = false;
        self.backwards_branch = false;
        self.changed_by_backwards_branch = false;
        self.changed_by_new_target = false;
        let receiver = format!("L{};", subject.class.name);
        let receiver = Some(&*receiver).filter(|_| subject.method.access & ACC_STATIC == 0);
        let mut register = 0;
        for signature in receiver.into_iter().chain(argument_types(&subject.method.descriptor)) {
            let argument = Item::initial_argument(signature, register);
            let size = argument.size();
            self.set_local(register, argument.into_ref());
            register += size;
        }
    }

    pub fn is_top(&self) -> bool {
        self.is_top
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// The item at a distance from the top of the stack.
    // TODO: the original logs an error if there is none.
    pub fn item(&self, offset: usize) -> ItemRef {
        let item = self.known_item(offset);
        item.unwrap_or_else(|| Item::new("Lfindbugs/OpcodeStackError;").into_ref())
    }

    pub(super) fn item_or_fail(&self, offset: usize) -> Result<ItemRef> {
        match self.known_item(offset) {
            None if self.is_computing_jumps => Err(StackError),
            _ => Ok(self.item(offset)),
        }
    }

    fn known_item(&self, offset: usize) -> Option<ItemRef> {
        self.stack.iter().rev().nth(offset)?.clone()
    }

    /// The value of a local variable; null if it was never set.
    pub fn local(&self, register: i32) -> ItemRef {
        let known = usize::try_from(register).ok().and_then(|r| self.locals.get(r)?.clone());
        known.unwrap_or_else(|| Item::null().into_ref())
    }

    /// `getNumLocalValues`
    pub fn local_count(&self) -> i32 {
        self.locals.len() as i32
    }

    /// `getNumLastUpdates`
    pub fn last_update_count(&self) -> i32 {
        self.last_update.len() as i32
    }

    /// Where a local variable was last written, or 0.
    pub fn last_update(&self, register: i32) -> i32 {
        usize::try_from(register).ok().and_then(|r| self.last_update.get(r)).copied().unwrap_or(0)
    }

    pub fn is_jump_target(&self, pc: i32) -> bool {
        self.jumps.contains_key(&pc)
    }

    pub(super) fn set_last_update(&mut self, register: i32, pc: i32) {
        let register = register as usize;
        if self.last_update.len() <= register {
            self.last_update.resize(register + 1, 0);
        }
        self.last_update[register] = pc;
    }

    /// `replaceTop`, for detectors that know more about the topmost value.
    pub fn set_top(&mut self, item: ItemRef) {
        self.stack.pop();
        self.push_shared(item);
    }

    pub(super) fn pop(&mut self) -> Result<ItemRef> {
        self.stack.pop().flatten().ok_or(StackError)
    }

    pub(super) fn pop_many(&mut self, count: usize) -> Result<()> {
        (0..count).try_for_each(|_| self.pop().map(drop))
    }

    pub(super) fn push(&mut self, item: Item) {
        self.push_shared(item.into_ref());
    }

    pub(super) fn push_shared(&mut self, item: ItemRef) {
        self.stack.push(Some(item));
    }

    pub(super) fn set_local(&mut self, register: i32, value: ItemRef) {
        let register = register as usize;
        if self.locals.len() <= register {
            self.locals.resize(register + 1, None);
        }
        self.locals[register] = Some(value);
    }

    pub(super) fn clear(&mut self) {
        self.stack.clear();
        self.locals.clear();
    }

    pub(super) fn all_items(&self) -> impl Iterator<Item = &ItemRef> {
        self.stack.iter().chain(&self.locals).flatten()
    }

    pub(super) fn end_block(&mut self) {
        self.reach_only_by_branch = true;
        self.is_top = true;
    }

    /// `addJumpValue`
    pub(super) fn add_jump(&mut self, from: i32, target: i32) {
        let is_backwards = from >= target;
        self.backwards_branch |= is_backwards;
        let changed = match self.jumps.get(&target) {
            None => {
                let entry = JumpEntry::new(&self.locals, &self.stack);
                self.jumps.insert(target, entry);
                self.changed_by_new_target = true;
                true
            }
            Some(entry) => {
                let locals = merge_lists(&mut entry.locals.borrow_mut(), &self.locals);
                let stack = entry.stack.as_ref();
                let stack =
                    stack.is_some_and(|known| merge_lists(&mut known.borrow_mut(), &self.stack));
                locals || stack
            }
        };
        self.changed_by_backwards_branch |= changed && is_backwards;
    }

    /// `precomputation`: what happens between two instructions. Doing it twice is harmless.
    pub(super) fn prepare(&mut self, at: &At) {
        let tested = std::mem::replace(&mut self.register_tested_non_negative, -1);
        if tested >= 0 {
            for slot in self.stack.iter_mut().chain(&mut self.locals) {
                if let Some(item) = slot.as_mut().filter(|item| item.borrow().register == tested) {
                    let copy = item.borrow().clone().of_kind(NonNegative);
                    *item = copy.into_ref();
                }
            }
        }
        if std::mem::replace(&mut self.is_merged, true) {
            return;
        }
        // TODO: the original gives up on the class here instead of only on the method.
        if self.merge_jumps(at).is_err() {
            self.fail();
        }
    }

    pub(super) fn needs_merge(&mut self) {
        self.is_merged = false;
    }

    pub(super) fn fail(&mut self) {
        self.clear();
        self.is_top = true;
    }

    pub(super) fn into_jump_info(self) -> JumpInfo {
        self.jumps
    }
}
