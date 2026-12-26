//! `Module` and what it consists of.

use super::attributes::attribute_length;
use super::failure::{At, Read};
use super::parser::Parser;

impl Parser<'_> {
    pub fn module(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "Module";
        attribute_length(CLASS, length).init(CLASS, &[75])?;
        self.u16_fields(CLASS, &[77, 78, 79])?;
        self.entries(CLASS, [81, 84], |p| p.u16_fields("ModuleRequires", &[48, 49, 50]))?;
        self.entries(CLASS, [87, 90], |p| p.fields_and_table("ModuleExports", &[53, 54], 55))?;
        self.entries(CLASS, [93, 96], |p| p.fields_and_table("ModuleOpens", &[53, 54], 55))?;
        self.u16_table().init(CLASS, &[99])?;
        self.entries(CLASS, [102, 105], |p| p.fields_and_table("ModuleProvides", &[56], 57))
    }

    fn fields_and_table(&mut self, class: &str, lines: &[u32], table_line: u32) -> Read<()> {
        self.u16_fields(class, lines)?;
        self.u16_table().init(class, &[table_line]).map(drop)
    }
}
