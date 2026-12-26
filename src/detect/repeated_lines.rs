//! Port of `ClassContext.linesMentionedMultipleTimes`: lines that the compiler probably copied.

use std::collections::HashSet;

use super::method_context::MethodContext;
use crate::classfile::ExceptionHandler;
use crate::java::JavaException;

const FRAMES: [&str; 2] = [
    "java.base/java.util.BitSet.set(BitSet.java:445)",
    "edu.umd.cs.findbugs.ba.ClassContext.linesMentionedMultipleTimes(ClassContext.java:821)",
];

impl MethodContext<'_> {
    /// The original fails if a `finally` block comes before all line numbers.
    pub fn repeated_lines(&self) -> Result<HashSet<i32>, JavaException> {
        let finally_blocks: Vec<&ExceptionHandler> =
            self.code.handlers.iter().filter(|handler| handler.catch_type == 0).collect();
        let first = finally_blocks.iter().map(|handler| handler.handler_pc).min();
        let (Some(first), Some(lines)) = (first, self.line_numbers()) else {
            return Ok(HashSet::new());
        };
        let ranges = self.finally_ranges(&finally_blocks);
        let next_in_finally = |pc: i32| {
            let starts = ranges.iter().filter(|(_, end)| *end > pc).map(|(start, _)| pc.max(*start));
            starts.min()
        };

        let mut repeated = HashSet::new();
        let mut seen = HashSet::new();
        let mut after_handler = HashSet::new();
        let mut current = -1;
        let mut current_start = -1;
        for &(start, line) in lines {
            let line = i32::from(line);
            if line == current {
                continue;
            }
            if current_start >= 0 {
                let next = next_in_finally(current_start);
                if next.is_some_and(|pc| current_start < pc && pc < start.into()) {
                    repeated.insert(current);
                }
            }
            if start >= first {
                if current < 0 {
                    let class = "java.lang.IndexOutOfBoundsException";
                    return Err(JavaException::new(class, "bitIndex < 0: -1", &FRAMES));
                }
                after_handler.extend([current, line]);
            }
            current = line;
            if !seen.insert(line) {
                repeated.insert(line);
            }
            current_start = start.into();
        }
        Ok(repeated.intersection(&after_handler).copied().collect())
    }

    /// Each handler until the next jump target.
    fn finally_ranges(&self, finally_blocks: &[&ExceptionHandler]) -> Vec<(i32, i32)> {
        let known = &self.class.shared.stack;
        let Some(targets) = known.jump_targets(&self.stack_subject()) else { return Vec::new() };
        let range = |handler: &&ExceptionHandler| {
            let start = i32::from(handler.handler_pc);
            targets.range(start + 1..).next().map(|(end, _)| (start, *end))
        };
        finally_blocks.iter().filter_map(range).collect()
    }
}
