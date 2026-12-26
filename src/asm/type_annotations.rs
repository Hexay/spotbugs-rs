//! The annotations of types inside of code, to which nobody listens.

use super::code::{Labels, NAME};
use super::failure::{illegal_argument, At, Read};
use super::reader::ClassReader;

/// `TypeReference.INSTANCEOF`, the first kind that is about an instruction.
const FIRST_INSTRUCTION_TARGET: u8 = 0x43;
const EXCEPTION_PARAMETER: u8 = 0x42;

impl ClassReader<'_> {
    /// `readTypeAnnotations`, which returns where each of them starts.
    pub(super) fn type_annotations(&self, start: i32, labels: &Labels) -> Read<Vec<i32>> {
        const NAME: &str = "readTypeAnnotations";
        let count = self.u16(start).at(NAME, 2779)?;
        let mut offset = start + 2;
        let mut offsets = Vec::with_capacity(count.into());
        for _ in 0..count {
            offsets.push(offset);
            let sort = (self.i32(offset).at(NAME, 2786)? >> 24) as u8;
            match sort {
                0x40 | 0x41 => {
                    let ranges = self.u16(offset + 1).at(NAME, 2792)?;
                    offset += 3;
                    for _ in 0..ranges {
                        let first = i32::from(self.u16(offset).at(NAME, 2795)?);
                        let length = i32::from(self.u16(offset + 2).at(NAME, 2796)?);
                        offset += 6;
                        labels.create(first).at(NAME, 2799)?;
                        labels.create(first + length).at(NAME, 2800)?;
                    }
                }
                0x47..=0x4B => offset += 4,
                0x10..=0x12 | 0x17 | EXCEPTION_PARAMETER..=0x46 => offset += 3,
                _ => return Err(illegal_argument("")).at(NAME, 2829),
            }
            let path_length = i32::from(self.u8(offset).at(NAME, 2833)?);
            offset += 1 + 2 * path_length;
            let mut line = 2858;
            if sort == EXCEPTION_PARAMETER {
                self.utf8(offset).at(NAME, 2839)?;
                line = 2843;
            }
            offset = self.annotation_values(None, offset + 2, true, 0).at(NAME, line)?;
        }
        Ok(offsets)
    }

    /// `lines`: of the kind, and those of `skip_type_annotation`.
    pub(super) fn variable_annotations(
        &self,
        offsets: &[i32],
        labels: &Labels,
        [kind, target, descriptor, values]: [u32; 4],
    ) -> Read<()> {
        for &offset in offsets {
            if matches!(self.u8(offset).at(NAME, kind)?, 0x40 | 0x41) {
                self.skip_type_annotation(offset, labels, [target, descriptor, values])?;
            }
        }
        Ok(())
    }

    /// `lines`: of the target, the descriptor and the values.
    fn skip_type_annotation(&self, start: i32, labels: &Labels, lines: [u32; 3]) -> Read<()> {
        let target = self.annotation_target(start, Some(labels)).at(NAME, lines[0])?;
        self.utf8(target.end).at(NAME, lines[1])?;
        self.annotation_values(None, target.end + 2, true, 0).at(NAME, lines[2]).map(drop)
    }

    /// `getTypeAnnotationBytecodeOffset`
    fn annotated_place(&self, offset: Option<&i32>) -> Read<i32> {
        const NAME: &str = "getTypeAnnotationBytecodeOffset";
        let Some(&offset) = offset else { return Ok(-1) };
        if self.u8(offset).at(NAME, 2879)? < FIRST_INSTRUCTION_TARGET {
            return Ok(-1);
        }
        self.u16(offset + 1).at(NAME, 2882).map(i32::from)
    }
}

/// The type annotations of a method while its instructions are passed.
pub(super) struct InstructionAnnotations<'a> {
    offsets: &'a [i32],
    /// The instruction that the first of them is about.
    place: i32,
    /// Of the first place, the target, the descriptor, the values and the next place.
    lines: [u32; 5],
}

impl<'a> InstructionAnnotations<'a> {
    pub fn start(reader: &ClassReader, offsets: &'a [i32], lines: [u32; 5]) -> Read<Self> {
        let place = reader.annotated_place(offsets.first()).at(NAME, lines[0])?;
        Ok(Self { offsets, place, lines })
    }

    pub fn pass(&mut self, reader: &ClassReader, place: i32, labels: &Labels) -> Read<()> {
        let [_, target, descriptor, values, next] = self.lines;
        while let Some((&offset, rest)) = self.offsets.split_first() {
            if self.place > place {
                break;
            }
            if self.place == place {
                reader.skip_type_annotation(offset, labels, [target, descriptor, values])?;
            }
            self.offsets = rest;
            self.place = reader.annotated_place(rest.first()).at(NAME, next)?;
        }
        Ok(())
    }
}
