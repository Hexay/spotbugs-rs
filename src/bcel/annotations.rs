//! `Annotations`, `ParameterAnnotations`, `AnnotationDefault` and `ElementValue`.

use super::attributes::attribute_length;
use super::failure::{class_format, At, Read};
use super::parser::Parser;

const MAX_NESTING: u32 = 255;

const READ_ENTRY: (&str, &str) = ("AnnotationEntry", "read");
const READ_VALUE: (&str, &str) = ("ElementValue", "readElementValue");

impl Parser<'_> {
    /// The class has the name of the attribute.
    pub fn annotations(&mut self, class: &str, length: i32) -> Read<()> {
        const PARENT: &str = "Annotations";
        attribute_length(class, length)
            .init(PARENT, &[52, 70])
            .and_then(|()| self.entries(PARENT, [71, 74], Self::outer_annotation))
            .init(class, &[44])
    }

    /// The class has the name of the attribute.
    pub fn parameter_annotations(&mut self, class: &str, length: i32) -> Read<()> {
        self.annotations_per_parameter(class, length).init(class, &[44])
    }

    fn annotations_per_parameter(&mut self, class: &str, length: i32) -> Read<()> {
        const PARENT: &str = "ParameterAnnotations";
        attribute_length(class, length).init(PARENT, &[72, 53])?;
        for _ in 0..self.input.u8().init(PARENT, &[54])? {
            self.entries("ParameterAnnotationEntry", [74, 77], Self::outer_annotation)
                .init(PARENT, &[57])?;
        }
        Ok(())
    }

    pub fn annotation_default(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "AnnotationDefault";
        attribute_length(CLASS, length).init(CLASS, &[57, 44])?;
        self.element_value(0)
            .at(READ_VALUE.0, READ_VALUE.1, 171)
            .at(READ_VALUE.0, READ_VALUE.1, 107)
            .init(CLASS, &[45])
    }

    fn outer_annotation(&mut self) -> Read<()> {
        self.annotation(0).at(READ_ENTRY.0, READ_ENTRY.1, 65)
    }

    fn annotation(&mut self, nesting: u32) -> Read<()> {
        self.input.u16().at(READ_ENTRY.0, READ_ENTRY.1, 81)?;
        for _ in 0..self.input.u16().at(READ_ENTRY.0, READ_ENTRY.1, 82)? {
            let name = self.input.u16();
            name.and_then(|_| self.element_value(nesting)).at(READ_ENTRY.0, READ_ENTRY.1, 85)?;
        }
        Ok(())
    }

    fn element_value(&mut self, nesting: u32) -> Read<()> {
        let tag = self.input.i8().at(READ_VALUE.0, READ_VALUE.1, 112)?;
        let (read, line) = match tag as u8 {
            b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' => (self.input.u16s(1), 123),
            b'e' => (self.input.u16s(2), 126),
            b'c' => (self.input.u16s(1), 129),
            b'@' if nesting == MAX_NESTING => (too_deep("Annotation element values", "nest", "levels"), 138),
            b'@' => (self.annotation(nesting + 1), 140),
            b'[' if nesting == MAX_NESTING => (too_deep("Arrays", "represent", "dimensions"), 146),
            b'[' => return self.array(nesting + 1),
            _ => (class_format(&format!("Unexpected element value tag in annotation: {tag}")), 156),
        };
        read.at(READ_VALUE.0, READ_VALUE.1, line)
    }

    fn array(&mut self, nesting: u32) -> Read<()> {
        for _ in 0..self.input.u16().at(READ_VALUE.0, READ_VALUE.1, 148)? {
            self.element_value(nesting).at(READ_VALUE.0, READ_VALUE.1, 151)?;
        }
        Ok(())
    }
}

fn too_deep(what: &str, verb: &str, unit: &str) -> Read<()> {
    class_format(&format!("{what} are only valid if they {verb} {MAX_NESTING} or fewer {unit}."))
}
