//! The methods of `ClassReader` that read annotations.

use super::code::Labels;
use super::failure::{illegal_argument, too_deep, At, Read};
use super::reader::ClassReader;
use super::References;

const MAX_DEPTH: u32 = 256;
const METHOD_RETURN: u8 = 0x14;
const METHOD_FORMAL_PARAMETER: u8 = 0x16;

/// Someone who listens to an annotation. Without one, its values are only skipped.
pub type Listener<'a> = Option<&'a mut dyn References>;

/// The lines at which a method reads one kind of annotation.
#[derive(Clone, Copy)]
pub struct Lines {
    pub count: u32,
    /// Of `readTypeAnnotationTarget`, if they are about types.
    pub target: Option<u32>,
    pub descriptor: u32,
    pub values: u32,
}

/// The offsets of the annotations that a member has, in the order in which they are read.
#[derive(Default)]
pub struct Found {
    /// Visible, invisible, visible about types, invisible about types.
    offsets: [Option<i32>; 4],
}

impl Found {
    /// Whether the attribute is one of those.
    pub fn note(&mut self, attribute: &str, offset: i32) -> bool {
        const NAMES: [&str; 4] = [
            "RuntimeVisibleAnnotations",
            "RuntimeInvisibleAnnotations",
            "RuntimeVisibleTypeAnnotations",
            "RuntimeInvisibleTypeAnnotations",
        ];
        let index = NAMES.iter().position(|&name| name == attribute);
        index.map(|index| self.offsets[index] = Some(offset)).is_some()
    }

    /// `hears_types`: whether annotations of parameter and return types have a listener too.
    pub fn read(
        &self,
        reader: &ClassReader,
        method: &str,
        lines: [Lines; 4],
        hears_types: bool,
        found: &mut dyn References,
    ) -> Read<()> {
        for (offset, lines) in self.offsets.iter().zip(lines) {
            let Some(mut offset) = *offset else { continue };
            let count = reader.u16(offset).at(method, lines.count)?;
            offset += 2;
            for _ in 0..count {
                let mut is_heard = true;
                if let Some(line) = lines.target {
                    let target = reader.annotation_target(offset, None).at(method, line)?;
                    is_heard = hears_types && target.is_whole_method_type();
                    offset = target.end;
                }
                let descriptor = reader.utf8(offset).at(method, lines.descriptor)?;
                if let Some(descriptor) = descriptor.filter(|_| is_heard) {
                    found.signature(&descriptor);
                }
                let listener: Listener = if is_heard { Some(&mut *found) } else { None };
                let values = reader.annotation_values(listener, offset + 2, true, 0);
                offset = values.at(method, lines.values)?;
            }
        }
        Ok(())
    }
}

pub struct Target {
    sort: u8,
    has_path: bool,
    pub end: i32,
}

impl Target {
    fn is_whole_method_type(&self) -> bool {
        !self.has_path && matches!(self.sort, METHOD_RETURN | METHOD_FORMAL_PARAMETER)
    }
}

impl ClassReader<'_> {
    /// `labels` are those of the current method.
    pub(super) fn annotation_target(&self, start: i32, labels: Option<&Labels>) -> Read<Target> {
        const NAME: &str = "readTypeAnnotationTarget";
        let sort = (self.i32(start).at(NAME, 2898)? >> 24) as u8;
        let mut offset = start;
        match sort {
            0x00 | 0x01 | METHOD_FORMAL_PARAMETER => offset += 2,
            0x13..=0x15 => offset += 1,
            0x40 | 0x41 => {
                let count = self.u16(offset + 1).at(NAME, 2915)?;
                offset += 3;
                for _ in 0..count {
                    let first = i32::from(self.u16(offset).at(NAME, 2921)?);
                    let length = i32::from(self.u16(offset + 2).at(NAME, 2922)?);
                    self.u16(offset + 4).at(NAME, 2923)?;
                    offset += 6;
                    // TODO: outside of code, the labels of the method before are used.
                    if let Some(labels) = labels {
                        labels.create(first).at(NAME, 2926)?;
                        labels.create(first + length).at(NAME, 2928)?;
                    }
                }
            }
            0x47..=0x4B => offset += 4,
            0x10..=0x12 | 0x17 | 0x42..=0x46 => offset += 3,
            _ => return Err(illegal_argument("")).at(NAME, 2956),
        }
        let path_length = self.u8(offset).at(NAME, 2960)?;
        let end = offset + 1 + 2 * i32::from(path_length);
        Ok(Target { sort, has_path: path_length != 0, end })
    }

    /// `readParameterAnnotations`
    pub(super) fn parameter_annotations(
        &self,
        start: i32,
        found: &mut dyn References,
    ) -> Read<()> {
        const NAME: &str = "readParameterAnnotations";
        let count = self.byte(start).at(NAME, 2984)?;
        let mut offset = start + 1;
        for _ in 0..count {
            let annotations = self.u16(offset).at(NAME, 2988)?;
            offset += 2;
            for _ in 0..annotations {
                if let Some(descriptor) = self.utf8(offset).at(NAME, 2992)? {
                    found.signature(&descriptor);
                }
                offset = self
                    .annotation_values(Some(found), offset + 2, true, 0)
                    .at(NAME, 2996)?;
            }
        }
        Ok(())
    }

    /// `readElementValues`, which returns where they end.
    pub(super) fn annotation_values(
        &self,
        mut listener: Listener,
        start: i32,
        is_named: bool,
        depth: u32,
    ) -> Read<i32> {
        const NAME: &str = "readElementValues";
        if depth >= MAX_DEPTH {
            return Err(too_deep("Too many nested annotations")).at(NAME, 3028);
        }
        let count = self.u16(start).at(NAME, 3032)?;
        let mut offset = start + 2;
        for _ in 0..count {
            let line = if is_named {
                self.utf8(offset).at(NAME, 3037)?;
                offset += 2;
                3039
            } else {
                3045
            };
            let inner: Listener = match &mut listener {
                Some(listener) => Some(&mut **listener),
                None => None,
            };
            offset = self.annotation_value(inner, offset, depth).at(NAME, line)?;
        }
        Ok(offset)
    }

    /// `readElementValue`
    pub(super) fn annotation_value(
        &self,
        listener: Listener,
        start: i32,
        depth: u32,
    ) -> Read<i32> {
        const NAME: &str = "readElementValue";
        let Some(listener) = listener else {
            return match self.byte(start).at(NAME, 3074)? {
                b'e' => Ok(start + 5),
                b'@' => self.annotation_values(None, start + 3, true, depth + 1).at(NAME, 3078),
                b'[' => self.annotation_values(None, start + 1, false, depth + 1).at(NAME, 3081),
                _ => Ok(start + 3),
            };
        };
        let offset = start + 1;
        let tag = self.byte(start).at(NAME, 3087)?;
        match tag {
            b'B' | b'C' | b'S' | b'Z' => {
                let line = match tag {
                    b'B' => 3090,
                    b'C' => 3095,
                    b'S' => 3108,
                    _ => 3115,
                };
                self.number(offset, false).at(NAME, line)?;
            }
            b'D' | b'F' | b'I' | b'J' => {
                let index = self.u16(offset).at(NAME, 3103)?;
                self.constant(index).at(NAME, 3103)?;
            }
            b's' => drop(self.utf8(offset).at(NAME, 3121)?),
            b'e' => {
                let descriptor = self.utf8(offset).at(NAME, 3127)?;
                self.utf8(offset + 2).at(NAME, 3128)?;
                if let Some(descriptor) = descriptor {
                    listener.signature(&descriptor);
                }
                return Ok(offset + 4);
            }
            b'c' => drop(self.utf8(offset).at(NAME, 3132)?),
            b'@' => {
                if let Some(descriptor) = self.utf8(offset).at(NAME, 3138)? {
                    listener.signature(&descriptor);
                }
                let values = self.annotation_values(Some(listener), offset + 2, true, depth + 1);
                return values.at(NAME, 3137);
            }
            b'[' => return self.annotation_array(listener, offset, depth),
            _ => return Err(illegal_argument("")).at(NAME, 3236),
        }
        Ok(offset + 2)
    }

    fn annotation_array(
        &self,
        listener: &mut dyn References,
        start: i32,
        depth: u32,
    ) -> Read<i32> {
        const NAME: &str = "readElementValue";
        let count = self.u16(start).at(NAME, 3145)?;
        if count == 0 {
            let values = self.annotation_values(Some(listener), start, false, depth + 1);
            return values.at(NAME, 3148);
        }
        let line = match self.byte(start + 2).at(NAME, 3155)? {
            b'B' => 3159,
            b'Z' => 3167,
            b'S' => 3175,
            b'C' => 3183,
            b'I' => 3191,
            b'J' => 3199,
            b'F' => 3209,
            b'D' => 3219,
            _ => {
                let values = self.annotation_values(Some(listener), start, false, depth + 1);
                return values.at(NAME, 3226);
            }
        };
        let mut offset = start + 2;
        for _ in 0..count {
            self.number(offset + 1, matches!(line, 3199 | 3219)).at(NAME, line)?;
            offset += 3;
        }
        Ok(offset)
    }

    /// The number constant whose index is at the offset.
    fn number(&self, offset: i32, is_wide: bool) -> Read<()> {
        let item = self.item(self.u16(offset)?)?;
        if is_wide { self.i64(item) } else { self.i32(item).map(drop) }
    }
}
