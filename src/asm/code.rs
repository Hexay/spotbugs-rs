//! `ClassReader.readCode` with the method visitor of `ClassParserUsingASM`.

use super::class::Method;
use super::failure::{illegal_argument, negative_size, out_of_bounds, At, Read};
use super::reader::ClassReader;
use super::type_annotations::InstructionAnnotations;
use super::References;

pub(super) const NAME: &str = "readCode";

/// The array of labels, of which only the length matters: `FBClassReader` labels every offset.
pub(super) struct Labels(usize);

impl Labels {
    /// `createLabel`
    pub fn create(&self, offset: i32) -> Read<()> {
        let checked = self.check(offset).map_err(|e| {
            let frame = "edu.umd.cs.findbugs.asm.FBClassReader.readLabel(FBClassReader.java:50)";
            Box::new(e.called_by(&[frame]))
        });
        checked.at("createLabel", 2734)
    }

    fn create_for_debugging(&self, offset: i32) -> Read<()> {
        self.check(offset).at("createDebugLabel", 2748)
    }

    fn check(&self, offset: i32) -> Read<()> {
        let is_known = usize::try_from(offset).is_ok_and(|offset| offset < self.0);
        if is_known { Ok(()) } else { Err(out_of_bounds(offset.into(), self.0)) }
    }
}

/// Where the attributes are that are read after all of them were seen.
#[derive(Default)]
struct Attributes {
    variables: Option<i32>,
    variable_types: Option<i32>,
    visible_types: Vec<i32>,
    invisible_types: Vec<i32>,
}

impl ClassReader<'_> {
    pub(super) fn code(&self, method: &Method, found: &mut dyn References) -> Read<()> {
        let mut offset = method.code;
        self.u16(offset).at(NAME, 1561)?;
        self.u16(offset + 2).at(NAME, 1562)?;
        let length = self.i32(offset + 4).at(NAME, 1563)?;
        offset += 8;
        if length > 65535 || self.exceeds(length, offset) {
            return Err(illegal_argument("")).at(NAME, 1566);
        }
        let label_count = length.wrapping_add(1);
        let labels = usize::try_from(label_count).map_err(|_| negative_size(label_count));
        let labels = Labels(labels.at(NAME, 1572)?);
        let (start, end) = (offset, offset.wrapping_add(length));
        while offset < end {
            offset = self.label_targets(offset, start, &labels)?;
        }
        let handlers = self.u16(offset).at(NAME, 1869)?;
        offset += 2;
        for _ in 0..handlers {
            for (index, line) in [(0, 1872), (2, 1873), (4, 1874)] {
                let place = self.u16(offset + index).at(NAME, line)?;
                labels.create(place.into()).at(NAME, line)?;
            }
            let caught = self.u16(offset + 6).and_then(|index| self.item(index)).at(NAME, 1875)?;
            self.utf8(caught).at(NAME, 1875)?;
            offset += 8;
        }
        let attributes = self.code_attributes(offset, &labels)?;

        let lines = [2053, 2528, 2531, 2534, 2546];
        let mut visible = InstructionAnnotations::start(self, &attributes.visible_types, lines)?;
        let lines = [2059, 2557, 2560, 2563, 2575];
        let mut invisible =
            InstructionAnnotations::start(self, &attributes.invisible_types, lines)?;
        offset = start;
        while offset < end {
            let place = offset - start;
            offset = self.instruction(offset, start, method, found)?;
            visible.pass(self, place, &labels)?;
            invisible.pass(self, place, &labels)?;
        }
        self.variables(&attributes, &labels)?;
        self.variable_annotations(&attributes.visible_types, &labels, [2625, 2629, 2631, 2634])?;
        self.variable_annotations(&attributes.invisible_types, &labels, [2654, 2658, 2660, 2663])
    }

    /// The first look at an instruction, which returns where the next one starts.
    fn label_targets(&self, start: i32, code: i32, labels: &Labels) -> Read<i32> {
        let place = start - code;
        let mut offset = start;
        let jump = |target: Read<i32>, line| {
            let target = target.at(NAME, line)?;
            labels.create(place.wrapping_add(target)).at(NAME, line)
        };
        match self.byte(offset).at(NAME, 1575)? {
            0..=15 | 26..=53 | 59..=131 | 133..=152 | 172..=177 | 190 | 191 | 194 | 195 => {
                offset += 1;
            }
            153..=168 | 198 | 199 => {
                jump(self.i16(offset + 1).map(i32::from), 1744)?;
                offset += 3;
            }
            202..=219 => {
                jump(self.u16(offset + 1).map(i32::from), 1765)?;
                offset += 3;
            }
            200 | 201 | 220 => {
                jump(self.i32(offset + 1), 1771)?;
                offset += 5;
            }
            196 => match self.byte(offset + 1).at(NAME, 1775)? {
                21..=25 | 54..=58 | 169 => offset += 4,
                132 => offset += 6,
                _ => return Err(illegal_argument("")).at(NAME, 1793),
            },
            170 => {
                offset += 4 - (place & 3);
                jump(self.i32(offset), 1800)?;
                let high = self.i32(offset + 8).at(NAME, 1801)?;
                let low = self.i32(offset + 4).at(NAME, 1801)?;
                offset += 12;
                for _ in 0..high.wrapping_sub(low).wrapping_add(1) {
                    jump(self.i32(offset), 1805)?;
                    offset += 4;
                }
            }
            171 => {
                offset += 4 - (place & 3);
                jump(self.i32(offset), 1813)?;
                let count = self.i32(offset + 4).at(NAME, 1814)?;
                offset += 8;
                for _ in 0..count {
                    jump(self.i32(offset + 4), 1818)?;
                    offset += 8;
                }
            }
            16 | 18 | 21..=25 | 54..=58 | 169 | 188 => offset += 2,
            17 | 19 | 20 | 132 | 178..=184 | 187 | 189 | 192 | 193 => offset += 3,
            185 | 186 => offset += 5,
            197 => offset += 4,
            _ => return Err(illegal_argument("")).at(NAME, 1863),
        }
        Ok(offset)
    }

    fn code_attributes(&self, start: i32, labels: &Labels) -> Read<Attributes> {
        let mut found = Attributes::default();
        let mut offset = start.wrapping_add(2);
        for _ in 0..self.u16(start).at(NAME, 1905)? {
            let name = self.utf8(offset).at(NAME, 1909)?;
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 1910)?;
            offset = offset.wrapping_add(6);
            match name.as_deref().unwrap_or_default() {
                "LocalVariableTable" => {
                    found.variables = Some(offset);
                    for index in 0..i32::from(self.u16(offset).at(NAME, 1917)?) {
                        let entry = offset + 2 + 10 * index;
                        let first = i32::from(self.u16(entry).at(NAME, 1920)?);
                        labels.create_for_debugging(first).at(NAME, 1921)?;
                        let length = i32::from(self.u16(entry + 2).at(NAME, 1922)?);
                        labels.create_for_debugging(first + length).at(NAME, 1923)?;
                    }
                }
                "LocalVariableTypeTable" => found.variable_types = Some(offset),
                "LineNumberTable" => {
                    for index in 0..i32::from(self.u16(offset).at(NAME, 1936)?) {
                        let entry = offset + 2 + 4 * index;
                        let first = self.u16(entry).at(NAME, 1939)?;
                        self.u16(entry + 2).at(NAME, 1940)?;
                        labels.create_for_debugging(first.into()).at(NAME, 1942)?;
                    }
                }
                "RuntimeVisibleTypeAnnotations" => {
                    found.visible_types = self.type_annotations(offset, labels).at(NAME, 1948)?;
                }
                "RuntimeInvisibleTypeAnnotations" => {
                    found.invisible_types = self.type_annotations(offset, labels).at(NAME, 1957)?;
                }
                "StackMapTable" | "StackMap" => {}
                _ => self.unknown_attribute(offset, length).at(NAME, 1985)?,
            }
            offset = offset.wrapping_add(length);
        }
        Ok(found)
    }

    fn variables(&self, attributes: &Attributes, labels: &Labels) -> Read<()> {
        let Some(table) = attributes.variables else { return Ok(()) };
        let mut types = Vec::new();
        if let Some(offset) = attributes.variable_types {
            for index in 0..i32::from(self.u16(offset).at(NAME, 2588)?) {
                let entry = offset + 2 + 10 * index;
                let variable = self.u16(entry + 8).at(NAME, 2594)?;
                let first = self.u16(entry).at(NAME, 2595)?;
                types.push((first, variable, entry + 6));
            }
            // The original fills its table from the end.
            types.reverse();
        }
        for index in 0..i32::from(self.u16(table).at(NAME, 2599)?) {
            let entry = table + 2 + 10 * index;
            let first = self.u16(entry).at(NAME, 2602)?;
            let length = self.u16(entry + 2).at(NAME, 2603)?;
            self.utf8(entry + 4).at(NAME, 2604)?;
            self.utf8(entry + 6).at(NAME, 2605)?;
            let variable = self.u16(entry + 8).at(NAME, 2606)?;
            let signature = types.iter().find(|known| (known.0, known.1) == (first, variable));
            if let Some(&(.., signature)) = signature {
                self.utf8(signature).at(NAME, 2612)?;
            }
            labels.check(i32::from(first) + i32::from(length)).at(NAME, 2617)?;
        }
        Ok(())
    }
}
