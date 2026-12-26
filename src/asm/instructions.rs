//! The second look of `ClassReader.readCode` at the instructions, which tells the visitor.

use super::class::Method;
use super::code::NAME;
use super::constants::Kind;
use super::failure::{negative_size, null_pointer, At, Read};
use super::reader::ClassReader;
use super::References;

const INVOKEVIRTUAL: u8 = 182;
const INVOKEINTERFACE: u8 = 185;

impl ClassReader<'_> {
    /// Returns where the next one starts. Its jumps are known to be fine by now.
    pub(super) fn instruction(
        &self,
        start: i32,
        code: i32,
        method: &Method,
        found: &mut dyn References,
    ) -> Read<i32> {
        let opcode = self.byte(start).at(NAME, 2125)?;
        let aligned = start + 4 - ((start - code) & 3);
        Ok(match opcode {
            196 => {
                let is_increment = self.byte(start + 1).at(NAME, 2373)? == 132;
                let line = if is_increment { 2376 } else { 2379 };
                self.u16(start + 2).at(NAME, line)?;
                if is_increment {
                    self.i16(start + 4).at(NAME, line)?;
                }
                start + if is_increment { 6 } else { 4 }
            }
            170 => {
                let low = self.i32(aligned + 4).at(NAME, 2389)?;
                let high = self.i32(aligned + 8).at(NAME, 2390)?;
                let count = high.wrapping_sub(low).wrapping_add(1);
                aligned + 12 + 4 * array_size(count).at(NAME, 2392)?
            }
            171 => {
                let count = self.i32(aligned + 4).at(NAME, 2406)?;
                aligned + 8 + 8 * array_size(count).at(NAME, 2408)?
            }
            16 | 21..=25 | 54..=58 | 169 | 188 => {
                let line = if matches!(opcode, 16 | 188) { 2434 } else { 2429 };
                self.byte(start + 1).at(NAME, line)?;
                start + 2
            }
            17 => {
                self.i16(start + 1).at(NAME, 2438)?;
                start + 3
            }
            18 => {
                let index = self.byte(start + 1).at(NAME, 2442)?;
                self.loaded_constant(index.into()).at(NAME, 2442)?;
                start + 2
            }
            19 | 20 => {
                let index = self.u16(start + 1).at(NAME, 2447)?;
                self.loaded_constant(index).at(NAME, 2447)?;
                start + 3
            }
            178..=185 => {
                self.member(start, opcode, method, found)?;
                start + if opcode == INVOKEINTERFACE { 5 } else { 3 }
            }
            186 => {
                self.call_site(start)?;
                start + 5
            }
            187 | 189 | 192 | 193 => {
                self.class(start + 1).at(NAME, 2504)?;
                start + 3
            }
            132 => {
                self.byte(start + 1).at(NAME, 2508)?;
                self.byte(start + 2).at(NAME, 2508)?;
                start + 3
            }
            197 => {
                self.class(start + 1).at(NAME, 2514)?;
                self.byte(start + 3).at(NAME, 2514)?;
                start + 4
            }
            153..=168 | 198 | 199 | 202..=219 => start + 3,
            200 | 201 | 220 => start + 5,
            _ => start + 1,
        })
    }

    fn loaded_constant(&self, index: u16) -> Read<()> {
        if self.constant(index)? == Kind::Null {
            return Err(null_pointer(&[
                "edu.umd.cs.findbugs.classfile.engine.ClassParserUsingASM$ClassParserMethodVisitor.visitLdcInsn(ClassParserUsingASM.java:195)",
                "org.objectweb.asm.MethodVisitor.visitLdcInsn(MethodVisitor.java:559)",
            ]));
        }
        Ok(())
    }

    /// The field or method that an instruction refers to.
    fn member(
        &self,
        start: i32,
        opcode: u8,
        method: &Method,
        found: &mut dyn References,
    ) -> Read<()> {
        let item = self.u16(start + 1).and_then(|index| self.item(index)).at(NAME, 2459)?;
        let name_and_type = self.u16(item + 2).and_then(|index| self.item(index)).at(NAME, 2460)?;
        let owner = self.class(item).at(NAME, 2461)?;
        self.utf8(name_and_type).at(NAME, 2462)?;
        let descriptor = self.utf8(name_and_type + 2).at(NAME, 2463)?;
        if opcode < INVOKEVIRTUAL {
            return Ok(());
        }
        self.tag(item).at(NAME, 2467)?;
        // TODO: `visitMethodInsn` fails for an owner that is missing or empty.
        let Some(owner) = owner.filter(|_| opcode != INVOKEINTERFACE) else { return Ok(()) };
        let is_primitive_array = owner.starts_with('[') && !owner.ends_with(';');
        let has_objects = descriptor.is_some_and(|descriptor| descriptor.contains(['[', 'L']));
        if !is_primitive_array && has_objects && owner != method.class {
            found.class(&owner);
        }
        Ok(())
    }

    /// What an `invokedynamic` instruction refers to.
    fn call_site(&self, start: i32) -> Read<()> {
        let item = self.u16(start + 1).and_then(|index| self.item(index)).at(NAME, 2480)?;
        let name_and_type = self.u16(item + 2).and_then(|index| self.item(index)).at(NAME, 2481)?;
        self.utf8(name_and_type).at(NAME, 2482)?;
        self.utf8(name_and_type + 2).at(NAME, 2483)?;
        let bootstrap = self.u16(item).and_then(|index| self.bootstrap(index)).at(NAME, 2484)?;
        self.u16(bootstrap).and_then(|index| self.handle(index)).at(NAME, 2486)?;
        for index in 0..i32::from(self.u16(bootstrap + 2).at(NAME, 2488)?) {
            let argument = self.u16(bootstrap + 4 + 2 * index);
            argument.and_then(|index| self.constant(index)).at(NAME, 2492)?;
        }
        Ok(())
    }
}

fn array_size(count: i32) -> Read<i32> {
    if count < 0 { Err(negative_size(count)) } else { Ok(count) }
}
