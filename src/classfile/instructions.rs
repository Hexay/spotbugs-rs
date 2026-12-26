use super::reader::{ParseError, Result};

pub use super::op;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instruction<'a> {
    pub pc: usize,
    /// The modified opcode if there is a `wide` prefix.
    pub opcode: u8,
    pub is_wide: bool,
    /// Everything after the opcode, including switch padding.
    pub operands: &'a [u8],
}

impl Instruction<'_> {
    /// The constant pool index of a field, method, class or wide-ldc instruction.
    pub fn index(&self) -> u16 {
        u16::from_be_bytes([self.operands[0], self.operands[1]])
    }

    pub fn next_pc(&self) -> usize {
        self.pc + usize::from(self.is_wide) + 1 + self.operands.len()
    }

    /// The local variable that a load, store, `iinc` or `ret` uses.
    pub fn register(&self) -> Option<u16> {
        match self.opcode {
            0x15..=0x19 | 0x36..=0x3A | op::IINC | 0xA9 if self.is_wide => Some(self.index()),
            0x15..=0x19 | 0x36..=0x3A | op::IINC | 0xA9 => Some(self.operands[0].into()),
            0x1A..=0x2D => Some(u16::from(self.opcode - 0x1A) % 4),
            0x3B..=0x4E => Some(u16::from(self.opcode - 0x3B) % 4),
            _ => None,
        }
    }

    /// Reads a local variable; `iinc` both reads and writes.
    pub fn is_load(&self) -> bool {
        matches!(self.opcode, 0x15..=0x2D | op::IINC)
    }

    pub fn is_store(&self) -> bool {
        matches!(self.opcode, 0x36..=0x4E | op::IINC)
    }

    /// Where a jump or `jsr` goes; `None` for switches.
    pub fn branch_target(&self) -> Option<i64> {
        let offset = match self.opcode {
            0x99..=0xA8 | 0xC6 | 0xC7 => i64::from(self.index() as i16),
            0xC8 | 0xC9 => i64::from(i32::from_be_bytes(self.operands.try_into().ok()?)),
            _ => return None,
        };
        Some(self.pc as i64 + offset)
    }

    /// The default target of a switch, and the targets of its cases in ascending order.
    pub fn switch_targets(&self) -> Option<(i64, Vec<i64>)> {
        let (default, cases) = self.switch_table()?;
        let target = |offset: i32| self.pc as i64 + i64::from(offset);
        let mut cases: Vec<i64> = cases.into_iter().map(|(_, offset)| target(offset)).collect();
        cases.sort_unstable();
        Some((target(default), cases))
    }

    /// The offset of the default target of a switch, and the keys and offsets of its cases.
    pub fn switch_table(&self) -> Option<(i32, Vec<(i32, i32)>)> {
        let padding = 3 - self.pc % 4;
        let words = self.operands.get(padding..)?.chunks_exact(4);
        let words: Vec<i32> =
            words.map(|w| i32::from_be_bytes([w[0], w[1], w[2], w[3]])).collect();
        let cases = match self.opcode {
            op::TABLESWITCH => (*words.get(1)?..).zip(words.get(3..)?.iter().copied()).collect(),
            op::LOOKUPSWITCH => words.get(2..)?.chunks_exact(2).map(|c| (c[0], c[1])).collect(),
            _ => return None,
        };
        Some((*words.first()?, cases))
    }

    /// Conditional jumps.
    pub fn is_if(&self) -> bool {
        matches!(self.opcode, 0x99..=0xA6 | 0xC6 | 0xC7)
    }

    /// Jumps and `jsr`.
    pub fn is_jump(&self) -> bool {
        matches!(self.opcode, 0x99..=0xA8 | 0xC6..=0xC9)
    }

    /// Every target of a jump or switch, the default last.
    pub fn targets(&self) -> Vec<i64> {
        match self.switch_targets() {
            Some((default, cases)) => cases.into_iter().chain([default]).collect(),
            None => self.branch_target().into_iter().collect(),
        }
    }

    /// The constant pool index of any `ldc`; `None` for other instructions.
    pub fn loaded_index(&self) -> Option<u16> {
        match self.opcode {
            op::LDC => Some(self.operands[0].into()),
            op::LDC_W | op::LDC2_W => Some(self.index()),
            _ => None,
        }
    }

    pub fn is_static_call(&self) -> bool {
        self.opcode == op::INVOKESTATIC
    }

    /// Calls other than `invokedynamic`.
    pub fn is_call(&self) -> bool {
        matches!(self.opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE)
    }

    /// Jumps, `jsr` and switches.
    pub fn is_branch(&self) -> bool {
        self.is_jump() || matches!(self.opcode, op::TABLESWITCH | op::LOOKUPSWITCH)
    }

    /// BCEL's `InstructionComparator`. It never finds jumps equal and ignores the operands of some
    /// instructions, such as the amount of `iinc`.
    pub fn does_same(&self, other: &Self) -> bool {
        if self.opcode != other.opcode || self.is_branch() {
            return false;
        }
        if self.register().is_some() {
            return self.register() == other.register();
        }
        let compared = match self.opcode {
            op::INVOKEINTERFACE | op::INVOKEDYNAMIC | op::MULTIANEWARRAY => 2,
            _ => self.operands.len(),
        };
        self.operands[..compared] == other.operands[..compared]
    }
}

pub struct Instructions<'a> {
    code: &'a [u8],
    pc: usize,
}

impl<'a> Instructions<'a> {
    pub fn new(code: &'a [u8]) -> Self {
        Self::starting_at(code, 0)
    }

    pub fn starting_at(code: &'a [u8], pc: usize) -> Self {
        Self { code, pc }
    }
}

impl<'a> Iterator for Instructions<'a> {
    type Item = Result<Instruction<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let pc = self.pc;
        let is_wide = *self.code.get(pc)? == op::WIDE;
        let item = instruction_length(self.code, pc)
            .and_then(|len| self.code.get(pc + usize::from(is_wide)..pc + len))
            .and_then(<[u8]>::split_first)
            .map(|(&opcode, operands)| Instruction { pc, opcode, is_wide, operands });
        match item {
            Some(instruction) => {
                self.pc = instruction.next_pc();
                Some(Ok(instruction))
            }
            None => {
                self.pc = self.code.len();
                Some(Err(ParseError::UnexpectedEof { offset: pc }))
            }
        }
    }
}

fn instruction_length(code: &[u8], pc: usize) -> Option<usize> {
    let int_at = |at: usize| {
        let bytes = code.get(at..at + 4)?;
        Some(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64)
    };
    Some(match code[pc] {
        op::TABLESWITCH | op::LOOKUPSWITCH => {
            let aligned = (pc + 4) & !3;
            let table = if code[pc] == op::TABLESWITCH {
                12 + (int_at(aligned + 8)? - int_at(aligned + 4)? + 1) * 4
            } else {
                8 + int_at(aligned + 4)? * 8
            };
            aligned - pc + usize::try_from(table).ok()?
        }
        op::WIDE => if *code.get(pc + 1)? == op::IINC { 6 } else { 4 },
        opcode => 1 + operand_count(opcode)?,
    })
}

/// How many bytes follow an opcode; `None` for switches and `wide`, where that varies.
pub fn operand_count(opcode: u8) -> Option<usize> {
    Some(match opcode {
        op::TABLESWITCH | op::LOOKUPSWITCH | op::WIDE => return None,
        // bipush, ldc, loads, stores, ret, newarray
        0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3A | 0xA9 | 0xBC => 1,
        // sipush, ldc_w, ldc2_w, iinc, branches, field and method access, new, anewarray, casts
        0x11 | 0x13 | 0x14 | 0x84 | 0x99..=0xA8 | 0xB2..=0xB8 | 0xBB | 0xBD | 0xC0 | 0xC1
        | 0xC6 | 0xC7 => 2,
        0xC5 => 3,
        // invokeinterface, invokedynamic, goto_w, jsr_w
        0xB9 | 0xBA | 0xC8 | 0xC9 => 4,
        _ => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcs(code: &[u8]) -> Vec<usize> {
        Instructions::new(code).map(|i| i.unwrap().pc).collect()
    }

    #[test]
    fn walks_switches_and_wide() {
        let mut code = vec![0x1A, op::TABLESWITCH, 0, 0];
        code.extend([0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2]);
        code.extend([op::WIDE, op::IINC, 0, 1, 0, 1, 0xB1]);
        assert_eq!(pcs(&code), [0, 1, 24, 30]);
        let wide = Instructions::new(&code).nth(2).unwrap().unwrap();
        assert_eq!((wide.opcode, wide.register()), (op::IINC, Some(1)));
    }

    #[test]
    fn reports_truncated_code() {
        assert!(Instructions::new(&[op::INVOKESTATIC, 0]).next().unwrap().is_err());
    }
}
