//! Attributes that `ClassReader` reads although the visitor does not ask for them.

use super::annotations::Found;
use super::failure::{illegal_argument, negative_size, At, Read};
use super::reader::ClassReader;

impl ClassReader<'_> {
    /// `readAttribute`
    pub(super) fn unknown_attribute(&self, offset: i32, length: i32) -> Read<()> {
        if self.exceeds(length, offset) {
            return Err(illegal_argument("")).at("readAttribute", 3587);
        }
        if length < 0 {
            let frame = "org.objectweb.asm.Attribute.read(Attribute.java:133)";
            let e = negative_size(length).called_by(&[
                "org.objectweb.asm.ClassReader.readBytes(ClassReader.java:3656)",
                frame,
            ]);
            return Err(Box::new(e)).at("readAttribute", 3595);
        }
        Ok(())
    }

    /// `readModuleAttributes`, as far as it goes without a listener.
    pub(super) fn module(&self, offset: i32) -> Read<()> {
        const NAME: &str = "readModuleAttributes";
        self.class(offset).at(NAME, 788)?;
        self.u16(offset + 2).at(NAME, 789)?;
        self.utf8(offset + 4).at(NAME, 790).map(drop)
    }

    /// `readRecordComponent`, as far as it goes without a listener.
    pub(super) fn record_component(&self, start: i32) -> Read<i32> {
        const NAME: &str = "readRecordComponent";
        self.utf8(start).at(NAME, 906)?;
        self.utf8(start.wrapping_add(2)).at(NAME, 907)?;
        let mut offset = start.wrapping_add(6);
        for _ in 0..self.u16(start.wrapping_add(4)).at(NAME, 928)? {
            let name = self.utf8(offset).at(NAME, 932)?;
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 933)?;
            offset = offset.wrapping_add(6);
            match name.as_deref().unwrap_or_default() {
                "Signature" => drop(self.utf8(offset).at(NAME, 938)?),
                name if Found::default().note(name, offset) => {}
                _ => self.unknown_attribute(offset, length).at(NAME, 949)?,
            }
            offset = offset.wrapping_add(length);
        }
        Ok(offset)
    }
}
