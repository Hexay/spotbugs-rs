//! `StackMap`, which stands for the attribute `StackMapTable`.

use super::attributes::attribute_length;
use super::failure::{class_format, At, Read};
use super::parser::Parser;

const ENTRY: &str = "StackMapEntry";
const TYPE: &str = "StackMapType";

const LAST_TYPE: i8 = 8;
/// Of an object and of one that is not initialized.
const TYPES_WITH_INDEX: [i8; 2] = [7, LAST_TYPE];

impl Parser<'_> {
    pub fn stack_map(&mut self, length: i32) -> Read<()> {
        attribute_length("StackMap", length).init("StackMap", &[79, 62])?;
        self.entries("StackMap", [63, 66], Self::stack_map_entry)
    }

    fn stack_map_entry(&mut self) -> Read<()> {
        let frame_type = self.input.i8().init(ENTRY, &[68])? as u8;
        match frame_type {
            0..=63 => Ok(()),
            64..=127 => self.stack_map_type().init(ENTRY, &[74]),
            247 => {
                self.input.u16().init(ENTRY, &[76])?;
                self.stack_map_type().init(ENTRY, &[77])
            }
            248..=251 => self.input.u16().init(ENTRY, &[79]).map(drop),
            252..=254 => {
                self.input.u16().init(ENTRY, &[81])?;
                (251..frame_type).try_for_each(|_| self.stack_map_type().init(ENTRY, &[85]))
            }
            255 => {
                self.input.u16().init(ENTRY, &[88])?;
                self.entries(ENTRY, [89, 92], Self::stack_map_type)?;
                self.entries(ENTRY, [94, 97], Self::stack_map_type)
            }
            _ => {
                let what = "Invalid frame type found while parsing stack map table";
                class_format(&format!("{what}: {frame_type}")).init(ENTRY, &[101])
            }
        }
    }

    fn stack_map_type(&mut self) -> Read<()> {
        let found = self.input.i8().init(TYPE, &[66])?;
        if !(0..=LAST_TYPE).contains(&found) {
            return class_format(&format!("Illegal type for StackMapType: {found}"))
                .at(TYPE, "checkType", 87)
                .init(TYPE, &[53, 66]);
        }
        if TYPES_WITH_INDEX.contains(&found) {
            self.input.u16().init(TYPE, &[68])?;
        }
        Ok(())
    }
}
