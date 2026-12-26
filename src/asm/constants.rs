//! `ClassReader.readConst` and the constants that refer to others.

use super::failure::{class_cast, illegal_argument, null_pointer, too_deep, At, Read};
use super::reader::ClassReader;

const TAG_CLASS: u8 = 7;
const TAG_DYNAMIC: u8 = 17;
const MAX_DEPTH: u32 = 127;

/// Only what makes a difference to those who read a constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Handle,
    Null,
    /// With the name of its Java class.
    Other(&'static str),
}

impl ClassReader<'_> {
    /// Where the content of each class constant is, in the order of the constant pool.
    pub(super) fn class_constants(&self) -> impl Iterator<Item = i32> + '_ {
        let count = self.u16(8).unwrap_or_default();
        let items = (1..count).filter_map(|index| self.item(index).ok());
        items.filter(|&item| item > 0 && self.tag(item).is_ok_and(|tag| tag == TAG_CLASS))
    }

    /// Of the constant with that content.
    pub(super) fn tag(&self, item: i32) -> Read<u8> {
        self.byte(item - 1)
    }

    pub(super) fn constant(&self, index: u16) -> Read<Kind> {
        const NAME: &str = "readConst";
        let item = self.item(index).at(NAME, 3917)?;
        Ok(match self.tag(item).at(NAME, 3918)? {
            3 => self.i32(item).at(NAME, 3920).map(|_| Kind::Other("java.lang.Integer"))?,
            4 => self.i32(item).at(NAME, 3922).map(|_| Kind::Other("java.lang.Float"))?,
            5 => self.i64(item).at(NAME, 3924).map(|()| Kind::Other("java.lang.Long"))?,
            6 => self.i64(item).at(NAME, 3926).map(|()| Kind::Other("java.lang.Double"))?,
            TAG_CLASS => self.type_constant(item, "getObjectType", 252, 3928)?,
            8 => match self.utf8(item).at(NAME, 3930)? {
                Some(_) => Kind::Other("java.lang.String"),
                None => Kind::Null,
            },
            16 => self.type_constant(item, "getMethodType", 264, 3932)?,
            15 => {
                self.u8(item).at(NAME, 3934)?;
                let reference = self.u16(item + 1).and_then(|index| self.item(index));
                let reference = reference.at(NAME, 3935)?;
                let name_and_type = self.u16(reference + 2).and_then(|index| self.item(index));
                let name_and_type = name_and_type.at(NAME, 3936)?;
                self.class(reference).at(NAME, 3937)?;
                self.utf8(name_and_type).at(NAME, 3938)?;
                self.utf8(name_and_type + 2).at(NAME, 3939)?;
                self.tag(reference).at(NAME, 3940)?;
                Kind::Handle
            }
            TAG_DYNAMIC => {
                self.dynamic(index, MAX_DEPTH).at(NAME, 3945)?;
                Kind::Other("org.objectweb.asm.ConstantDynamic")
            }
            _ => return Err(illegal_argument("")).at(NAME, 3951),
        })
    }

    fn type_constant(&self, item: i32, method: &str, line: u32, caller: u32) -> Read<Kind> {
        let text = self.utf8(item).at("readConst", caller)?;
        // TODO: the empty name, at which `charAt` fails.
        if text.is_none() {
            let frame = format!("org.objectweb.asm.Type.{method}(Type.java:{line})");
            return Err(null_pointer(&[&frame])).at("readConst", caller);
        }
        Ok(Kind::Other("org.objectweb.asm.Type"))
    }

    // TODO: the original remembers what it has read, which matters for constants that refer to
    // each other many times.
    fn dynamic(&self, index: u16, depth: u32) -> Read<()> {
        const NAME: &str = "readConstantDynamic";
        if depth == 0 {
            return Err(too_deep("Too many nested ConstantDynamic")).at(NAME, 3861);
        }
        let item = self.item(index).at(NAME, 3867)?;
        let name_and_type = self.u16(item + 2).and_then(|index| self.item(index)).at(NAME, 3868)?;
        self.utf8(name_and_type).at(NAME, 3869)?;
        self.utf8(name_and_type + 2).at(NAME, 3870)?;
        let mut method = self.u16(item).and_then(|index| self.bootstrap(index)).at(NAME, 3871)?;
        let handle = self.u16(method).at(NAME, 3872)?;
        if self.is_dynamic(handle).at(NAME, 3873)? {
            return Err(class_cast("ConstantDynamic cannot be cast to Handle")).at(NAME, 3874);
        }
        self.handle(handle).at(NAME, 3876)?;
        let count = self.u16(method + 2).at(NAME, 3877)?;
        method += 4;
        for _ in 0..count {
            let argument = self.u16(method).at(NAME, 3880)?;
            if self.is_dynamic(argument).at(NAME, 3882)? {
                self.dynamic(argument, depth - 1).at(NAME, 3883)?;
            } else {
                self.constant(argument).at(NAME, 3884)?;
            }
            method += 2;
        }
        Ok(())
    }

    fn is_dynamic(&self, index: u16) -> Read<bool> {
        let item = self.item(index).at("isConstantDynamic", 3898)?;
        Ok(self.tag(item).at("isConstantDynamic", 3899)? == TAG_DYNAMIC)
    }

    /// `(Handle) readConst(index)`
    pub(super) fn handle(&self, index: u16) -> Read<()> {
        match self.constant(index)? {
            Kind::Handle | Kind::Null => Ok(()),
            // TODO: the part of the message about modules and class loaders.
            Kind::Other(class) => {
                let target = "org.objectweb.asm.Handle";
                Err(class_cast(&format!("class {class} cannot be cast to class {target}")))
            }
        }
    }

    /// `bootstrapMethodOffsets[index]`
    pub(super) fn bootstrap(&self, index: u16) -> Read<i32> {
        let methods = self.bootstrap_methods.as_ref().ok_or_else(|| null_pointer(&[]))?;
        let found = methods.get(usize::from(index)).copied();
        found.ok_or_else(|| super::failure::out_of_bounds(index.into(), methods.len()))
    }
}
