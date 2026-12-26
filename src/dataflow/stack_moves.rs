//! What `AbstractFrameModelingVisitor` does the same way for values of every kind.

use super::{AnalysisError, Frame, Result};
use crate::cfg::Instruction;
use crate::classfile::instructions::op;

/// Models instructions that only move values. The result is false for all others.
pub fn model_move<V: Clone>(frame: &mut Frame<V>, instruction: &Instruction) -> Result<bool> {
    if let Some(local) = instruction.local() {
        let local = usize::from(local);
        if instruction.is_store() {
            for slot in local..local + instruction.consumed() {
                let value = frame.pop()?;
                frame.set(slot, value);
            }
            return Ok(true);
        }
        if instruction.is_load() {
            for slot in (local..local + instruction.produced()).rev() {
                frame.push(frame.get(slot).clone());
            }
            return Ok(true);
        }
        return Ok(false);
    }
    // Depths of the words that take the place of the topmost ones, lowest first.
    let (popped, pushed): (usize, &[usize]) = match instruction.opcode {
        op::DUP => (1, &[0, 0]),
        op::DUP_X1 => (2, &[0, 1, 0]),
        op::DUP_X2 => (3, &[0, 2, 1, 0]),
        op::DUP2 => (2, &[1, 0, 1, 0]),
        op::DUP2_X1 => (3, &[1, 0, 2, 1, 0]),
        op::DUP2_X2 => (4, &[1, 0, 3, 2, 1, 0]),
        op::SWAP => (2, &[0, 1]),
        _ => return Ok(false),
    };
    let words = pop_words(frame, popped)?;
    for depth in pushed {
        frame.push(words[popped - 1 - depth].clone());
    }
    Ok(true)
}

/// Lowest first.
pub fn pop_words<V: Clone>(frame: &mut Frame<V>, count: usize) -> Result<Vec<V>> {
    let words = frame.top_words(count)?.to_vec();
    frame.drop_words(count);
    Ok(words)
}

/// `modelInstruction`: pops what the instruction consumes and pushes `value` for each new word.
pub fn model_plainly<V: Clone>(
    frame: &mut Frame<V>,
    instruction: &Instruction,
    value: &V,
) -> Result<()> {
    let consumed = instruction.consumed();
    if frame.stack_depth() < consumed {
        return Err(AnalysisError::Failed(format!(
            " asked to pop {consumed} stack elements but only {} elements remain",
            frame.stack_depth()
        )));
    }
    frame.drop_words(consumed);
    for _ in 0..instruction.produced() {
        frame.push(value.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(opcode: u8, stack: &str) -> String {
        let mut frame = Frame::with_locals(Vec::new());
        stack.chars().for_each(|c| frame.push(c));
        assert!(model_move(&mut frame, &Instruction::simple(opcode)).unwrap());
        frame.slots().iter().collect()
    }

    #[test]
    fn copies_words() {
        assert_eq!(after(op::DUP_X1, "ab"), "bab");
        assert_eq!(after(op::DUP_X2, "abc"), "cabc");
        assert_eq!(after(op::DUP2, "ab"), "abab");
        assert_eq!(after(op::DUP2_X1, "abc"), "bcabc");
        assert_eq!(after(op::DUP2_X2, "abcd"), "cdabcd");
        assert_eq!(after(op::SWAP, "ab"), "ba");
    }
}
