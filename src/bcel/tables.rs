//! The subclasses of `Attribute` that are mostly a table.

use super::args::require_u4;
use super::attributes::attribute_length;
use super::failure::{At, Read};
use super::parser::Parser;

const MAX_CODE_SIZE: i32 = 65536;

impl Parser<'_> {
    /// Reads a count and that many entries, in the constructor of the class.
    pub fn entries(
        &mut self,
        class: &str,
        [count_line, entry_line]: [u32; 2],
        entry: impl Fn(&mut Self) -> Read<()>,
    ) -> Read<()> {
        let count = self.input.u16().init(class, &[count_line])?;
        (0..count).try_for_each(|_| entry(self).init(class, &[entry_line]))
    }

    /// `ClassParser.readU2U2Table`
    pub fn u16_table(&mut self) -> Read<Vec<u16>> {
        const THIS: (&str, &str) = ("ClassParser", "readU2U2Table");
        let count = self.input.u16().at(THIS.0, THIS.1, 47)?;
        (0..count).map(|_| self.input.u16().at(THIS.0, THIS.1, 50)).collect()
    }

    /// The attributes that consist of such a table.
    pub fn indexes(&mut self, class: &str, length: i32, lines: [u32; 2], line: u32) -> Read<()> {
        attribute_length(class, length).init(class, &lines)?;
        self.u16_table().init(class, &[line]).map(drop)
    }

    pub fn code(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "Code";
        self.input.u16s(2).init(CLASS, &[94])?;
        attribute_length(CLASS, length).init(CLASS, &[137, 94])?;
        let size = self.input.i32().init(CLASS, &[96])?;
        require_u4(size, MAX_CODE_SIZE, || "Code length attribute".to_owned()).init(CLASS, &[96])?;
        self.input.skip(size as usize).init(CLASS, &[98])?;
        self.entries(CLASS, [102, 105], |p| p.input.u16s(4).init("CodeException", &[94]))?;
        self.entries(CLASS, [110, 113], |p| p.attribute().map(drop))
    }

    pub fn line_numbers(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "LineNumberTable";
        attribute_length(CLASS, length).init(CLASS, &[71, 54])?;
        self.entries(CLASS, [55, 58], |p| p.input.u16s(2).init("LineNumber", &[50]))
    }

    /// The lines are those of the constructors, of the count and of the entries.
    pub fn local_variables(
        &mut self,
        class: &str,
        length: i32,
        lines: [u32; 2],
        count_line: u32,
        entry_line: u32,
    ) -> Read<()> {
        attribute_length(class, length).init(class, &lines)?;
        let lines = [count_line, entry_line];
        self.entries(class, lines, |p| p.input.u16s(5).init("LocalVariable", &[73]))
    }

    pub fn inner_classes(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "InnerClasses";
        attribute_length(CLASS, length).init(CLASS, &[83, 66])?;
        self.entries(CLASS, [67, 70], |p| p.input.u16s(4).init("InnerClass", &[47]))
    }

    pub fn bootstrap_methods(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "BootstrapMethods";
        attribute_length(CLASS, length).init(CLASS, &[61, 75])?;
        self.entries(CLASS, [77, 80], |p| {
            p.input.u16().init("BootstrapMethod", &[65])?;
            let arguments = p.input.u16().init("BootstrapMethod", &[65])?;
            p.input.u16s(arguments.into()).init("BootstrapMethod", &[68])
        })
    }

    pub fn method_parameters(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "MethodParameters";
        attribute_length(CLASS, length).init(CLASS, &[49])?;
        for _ in 0..self.input.u8().init(CLASS, &[50])? {
            self.u16_fields("MethodParameter", &[60, 61]).init(CLASS, &[53])?;
        }
        Ok(())
    }

    pub fn record(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "Record";
        self.record_components().init(CLASS, &[65])?;
        attribute_length(CLASS, length).init(CLASS, &[78, 65])
    }

    fn record_components(&mut self) -> Read<()> {
        const THIS: (&str, &str) = ("Record", "readComponents");
        for _ in 0..self.input.u16().at(THIS.0, THIS.1, 44)? {
            self.record_component().at(THIS.0, THIS.1, 47)?;
        }
        Ok(())
    }

    fn record_component(&mut self) -> Read<()> {
        const CLASS: &str = "RecordComponentInfo";
        self.u16_fields(CLASS, &[51, 52])?;
        self.entries(CLASS, [53, 56], |p| p.attribute().map(drop))
    }

    /// Reads a number on each of the lines of a constructor.
    pub fn u16_fields(&mut self, class: &str, lines: &[u32]) -> Read<()> {
        lines.iter().try_for_each(|&line| self.input.u16().init(class, &[line]).map(drop))
    }
}
