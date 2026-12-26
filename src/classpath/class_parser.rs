//! Port of `ClassParser`, which finds the real name of a class while the code bases are scanned.
//! It stops before the fields, so it accepts classes that cannot be analyzed later.

use crate::asm::References;
use crate::classfile::reader::{ParseError, Reader};
use crate::classfile::{Constant, ConstantPool};
use crate::java::JavaException;

const NEWEST_TAG: u8 = 20;

/// An `InvalidClassFileFormatException`.
struct Invalid {
    reason: &'static str,
    /// The methods of `ClassParser` and their lines, innermost first.
    frames: Vec<(&'static str, u32)>,
}

type Parsed<T> = Result<T, Invalid>;

trait At {
    fn at(self, method: &'static str, line: u32) -> Self;
}

impl<T> At for Parsed<T> {
    fn at(mut self, method: &'static str, line: u32) -> Self {
        if let Err(invalid) = &mut self {
            invalid.frames.push((method, line));
        }
        self
    }
}

fn invalid() -> Invalid {
    Invalid { reason: "Invalid classfile format", frames: Vec::new() }
}

// TODO: the exceptions of the stream that cause this one.
fn too_short(_: ParseError) -> Invalid {
    Invalid { frames: vec![("parse", 144)], ..invalid() }
}

/// The name of the class. `place` is where it was found.
pub fn parse(
    data: &[u8],
    place: &str,
    found: &mut dyn References,
) -> Result<String, JavaException> {
    parse_header(data, found).map_err(|Invalid { reason, frames }| {
        let class = "edu.umd.cs.findbugs.classfile.InvalidClassFileFormatException";
        let exception = JavaException::new(class, &format!("{reason} in {place}"), &[]);
        frames.into_iter().fold(exception, |exception, (method, line)| {
            let class = "edu.umd.cs.findbugs.classfile.engine.ClassParser";
            exception.called_by(&[&format!("{class}.{method}(ClassParser.java:{line})")])
        })
    })
}

fn parse_header(data: &[u8], found: &mut dyn References) -> Parsed<String> {
    let r = &mut Reader::new(data);
    if r.u32().map_err(too_short)? != 0xCAFE_BABE {
        let reason = "Classfile header isn't 0xCAFEBABE";
        return Err(Invalid { reason, frames: vec![("parse", 92)] });
    }
    r.u32().map_err(too_short)?;
    let constants = ConstantPool::read(r).map_err(|e| match e {
        ParseError::BadConstantTag { tag, .. } => {
            let line = if tag > NEWEST_TAG { 246 } else { 250 };
            Invalid { frames: vec![("readConstant", line), ("parse", 101)], ..invalid() }
        }
        e => too_short(e),
    })?;
    let names = Names(&constants);
    r.u16().map_err(too_short)?;
    let mut read_class = |r: &mut Reader, line| {
        let index = r.u16().map_err(too_short)?;
        let name = names.class(index).at("getClassDescriptor", 318).at("parse", line)?;
        name.into_iter().for_each(|name| found.class(name));
        Ok(name)
    };
    let name = read_class(r, 113)?;
    read_class(r, 116)?;
    for _ in 0..r.u16().map_err(too_short)? {
        read_class(r, 128)?;
    }
    for constant in constants.iter() {
        names.mention(constant, found).at("parse", 134)?;
    }
    // TODO: the original fails with a NullPointerException without a name.
    name.map(str::to_owned).ok_or_else(invalid)
}

struct Names<'a>(&'a ConstantPool);

impl<'a> Names<'a> {
    /// `lines`: where the index and the tag are checked.
    fn constant<T>(
        &self,
        index: u16,
        method: &'static str,
        lines: [u32; 2],
        select: impl Fn(&'a Constant) -> Option<T>,
    ) -> Parsed<T> {
        let constant = self.0.get(index).ok().filter(|&found| *found != Constant::Unusable);
        let constant = constant.ok_or_else(invalid);
        let constant = constant.at("checkConstantPoolIndex", 347).at(method, lines[0])?;
        select(constant).ok_or_else(invalid).at("checkConstantTag", 363).at(method, lines[1])
    }

    fn utf8(&self, index: u16) -> Parsed<&'a str> {
        self.constant(index, "getUtf8String", [331, 333], |constant| match constant {
            Constant::Utf8(text) => Some(text.as_str()),
            _ => None,
        })
    }

    fn class(&self, index: u16) -> Parsed<Option<&'a str>> {
        if index == 0 {
            return Ok(None);
        }
        let name = self.constant(index, "getClassName", [300, 302], |constant| match constant {
            Constant::Class(name) => Some(*name),
            _ => None,
        })?;
        self.utf8(name).at("getClassName", 305).map(Some)
    }

    fn descriptor(&self, index: u16) -> Parsed<&'a str> {
        const NAME: &str = "getSignatureFromNameAndType";
        let descriptor = self.constant(index, NAME, [494, 496], |constant| match constant {
            Constant::NameAndType { descriptor, .. } => Some(*descriptor),
            _ => None,
        })?;
        self.utf8(descriptor).at(NAME, 497)
    }

    /// `extractReferencedClasses`, for one constant.
    fn mention(&self, constant: &Constant, found: &mut dyn References) -> Parsed<()> {
        const NAME: &str = "extractReferencedClasses";
        match *constant {
            Constant::Class(name) => found.class_constant(self.utf8(name).at(NAME, 167)?),
            Constant::Fieldref { class, name_and_type }
            | Constant::Methodref { class, name_and_type }
            | Constant::InterfaceMethodref { class, name_and_type } => {
                // TODO: the original fails with a NullPointerException without a class.
                let class = self.class(class).at(NAME, 176)?;
                class.into_iter().for_each(|name| found.classes_in(name));
                found.classes_in(self.descriptor(name_and_type).at(NAME, 180)?);
            }
            _ => {}
        }
        Ok(())
    }
}
