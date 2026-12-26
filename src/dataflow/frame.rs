//! Port of `Frame`: a value for each local variable and each word of the operand stack.

use super::{AnalysisError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameState {
    Valid,
    Top,
    Bottom,
}

#[derive(Debug, Clone)]
pub struct Frame<V> {
    pub state: FrameState,
    locals: usize,
    slots: Vec<V>,
}

fn error<T>(message: impl Into<String>) -> Result<T> {
    Err(AnalysisError::Failed(message.into()))
}

impl<V: Clone> Frame<V> {
    pub fn top(locals: usize) -> Self {
        Self { state: FrameState::Top, locals, slots: Vec::new() }
    }

    /// A valid frame with an empty stack.
    pub fn with_locals(values: Vec<V>) -> Self {
        Self { state: FrameState::Valid, locals: values.len(), slots: values }
    }

    pub fn is_valid(&self) -> bool {
        self.state == FrameState::Valid
    }

    pub fn is_top(&self) -> bool {
        self.state == FrameState::Top
    }

    pub fn is_bottom(&self) -> bool {
        self.state == FrameState::Bottom
    }

    pub fn set_top(&mut self) {
        self.state = FrameState::Top;
    }

    pub fn set_bottom(&mut self) {
        self.state = FrameState::Bottom;
    }

    pub fn locals(&self) -> usize {
        self.locals
    }

    /// Local variables and stack.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn stack_depth(&self) -> usize {
        self.slots.len().saturating_sub(self.locals)
    }

    pub fn slots(&self) -> &[V] {
        &self.slots
    }

    pub fn slots_mut(&mut self) -> &mut [V] {
        &mut self.slots
    }

    pub fn get(&self, slot: usize) -> &V {
        &self.slots[slot]
    }

    pub fn set(&mut self, slot: usize, value: V) {
        self.slots[slot] = value;
    }

    pub fn push(&mut self, value: V) {
        self.slots.push(value);
    }

    pub fn pop(&mut self) -> Result<V> {
        if !self.is_valid() {
            return error("accessing top or bottom frame");
        }
        if self.slots.len() <= self.locals {
            return error("operand stack empty");
        }
        self.slots.pop().map_or_else(|| error("operand stack empty"), Ok)
    }

    pub fn peek(&self) -> Result<&V> {
        if !self.is_valid() {
            return error("accessing top or bottom frame");
        }
        if self.slots.len() <= self.locals {
            return error("operand stack is empty");
        }
        Ok(&self.slots[self.slots.len() - 1])
    }

    /// 0 is the top of the stack.
    pub fn stack_value(&self, depth: usize) -> Result<&V> {
        if !self.is_valid() {
            return error("Accessing TOP or BOTTOM frame!");
        }
        self.stack_slot(depth).map(|slot| &self.slots[slot])
    }

    pub fn stack_slot(&self, depth: usize) -> Result<usize> {
        let available = self.stack_depth();
        if depth >= available {
            return error(format!(
                "not enough values on stack: access={depth}, avail={available}"
            ));
        }
        Ok(self.slots.len() - (depth + 1))
    }

    /// The topmost words of the stack, lowest first.
    pub fn top_words(&self, count: usize) -> Result<&[V]> {
        if count > self.stack_depth() {
            return error("not enough values on stack");
        }
        Ok(&self.slots[self.slots.len() - count..])
    }

    pub(super) fn drop_words(&mut self, count: usize) {
        self.slots.truncate(self.slots.len() - count);
    }

    pub fn clear_stack(&mut self) {
        self.slots.truncate(self.locals);
    }

    pub fn is_same(&self, other: &Self, mut equals: impl FnMut(&V, &V) -> bool) -> bool {
        self.state == other.state
            && (!self.is_valid()
                || self.slots.len() == other.slots.len()
                    && self.slots.iter().zip(&other.slots).all(|(a, b)| equals(a, b)))
    }

    /// `FrameDataflowAnalysis.mergeInto` as far as it is the same for all values. The result is
    /// true if the slots remain to be merged one by one.
    pub fn starts_merge(&mut self, other: &Self) -> bool {
        match (self.state, other.state) {
            (FrameState::Top, _) => *self = other.clone(),
            (_, FrameState::Top) | (FrameState::Bottom, _) => {}
            (_, FrameState::Bottom) => self.set_bottom(),
            _ if self.slots.len() != other.slots.len() => self.set_bottom(),
            _ => return true,
        }
        false
    }

    /// `Frame.toString`. `show` ends each value with a comma, if at all.
    pub fn describe(&self, separator: &str, mut show: impl FnMut(usize, &V) -> String) -> String {
        match self.state {
            FrameState::Top => return "[TOP]".to_owned(),
            FrameState::Bottom => return "[BOTTOM]".to_owned(),
            FrameState::Valid => {}
        }
        let mut text = "[".to_owned();
        for (i, value) in self.slots.iter().enumerate() {
            if i == self.locals {
                if text.ends_with(',') {
                    text.pop();
                }
                text.push_str(separator);
            }
            text.push_str(&show(i, value));
        }
        if !self.slots.is_empty() && text.ends_with(',') {
            text.pop();
        }
        text.push(']');
        text
    }
}
