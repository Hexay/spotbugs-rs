//! `ClassParser`

use super::constants::Constants;
use super::failure::{class_format, At, Read};
use super::input::Input;

const THIS: &str = "ClassParser";
const MAGIC: i32 = 0xCAFE_BABE_u32 as i32;

const FINAL: u16 = 0x10;
/// Those of interfaces are abstract as well.
const INTERFACE_OR_ABSTRACT: u16 = 0x600;

pub struct Parser<'a> {
    pub(super) input: Input<'a>,
    pub(super) constants: Constants<'a>,
    /// How many attributes are being read.
    pub(super) depth: u32,
}

/// What the constructor of `JavaClass` looks up.
struct Names {
    source_file: Option<u16>,
    class: u16,
    superclass: u16,
    interfaces: Vec<u16>,
}

/// `parse`
pub fn parse(data: &[u8], file_name: &str) -> Read<()> {
    let mut input = Input::new(data);
    read_id(&mut input, file_name).at(THIS, "parse", 142)?;
    for line in [287, 288] {
        input.u16().at(THIS, "readVersion", line).at(THIS, "parse", 144)?;
    }
    let constants = Constants::read(&mut input).at(THIS, "readConstantPool", 227);
    let constants = constants.at(THIS, "parse", 147)?;
    Parser { input, constants, depth: 0 }.content(file_name)
}

fn read_id(input: &mut Input, file_name: &str) -> Read<()> {
    if input.i32().at(THIS, "readID", 251)? == MAGIC {
        return Ok(());
    }
    class_format(&format!("{file_name} is not a Java .class file")).at(THIS, "readID", 252)
}

impl Parser<'_> {
    /// All behind the constant pool.
    fn content(&mut self, file_name: &str) -> Read<()> {
        let [class, superclass] = self.class_info(file_name).at(THIS, "parse", 149)?;
        let interfaces = self.u16_table().at(THIS, "readInterfaces", 263).at(THIS, "parse", 151)?;
        self.members("readFields", [237, 240], "Field", 80).at(THIS, "parse", 154)?;
        self.members("readMethods", [273, 276], "Method", 89).at(THIS, "parse", 156)?;
        let source_file = self.attributes().at(THIS, "parse", 158)?;
        self.java_class(&Names { source_file, class, superclass, interfaces }).at(THIS, "parse", 182)
    }

    fn class_info(&mut self, file_name: &str) -> Read<[u16; 2]> {
        const METHOD: &str = "readClassInfo";
        let flags = self.input.u16().at(THIS, METHOD, 206)?;
        if flags & INTERFACE_OR_ABSTRACT != 0 && flags & FINAL != 0 {
            let message = format!("Class {file_name} can't be both final and abstract");
            return class_format(&message).at(THIS, METHOD, 214);
        }
        let class = self.input.u16().at(THIS, METHOD, 216)?;
        let superclass = self.input.u16().at(THIS, METHOD, 217)?;
        Ok([class, superclass])
    }

    fn members(&mut self, method: &str, lines: [u32; 2], class: &str, line: u32) -> Read<()> {
        for _ in 0..self.input.u16().at(THIS, method, lines[0])? {
            self.field_or_method().init(class, &[line]).at(THIS, method, lines[1])?;
        }
        Ok(())
    }

    fn field_or_method(&mut self) -> Read<()> {
        const CLASS: &str = "FieldOrMethod";
        self.input.u16s(3).init(CLASS, &[81])?;
        self.entries(CLASS, [82, 85], |p| p.attribute().map(drop))
    }

    /// Returns the name of the first `SourceFile`.
    fn attributes(&mut self) -> Read<Option<u16>> {
        const METHOD: &str = "readAttributes";
        let mut source_file = None;
        for _ in 0..self.input.u16().at(THIS, METHOD, 192)? {
            let found = self.attribute().at("Attribute", "readAttribute", 167);
            source_file = source_file.or(found.at(THIS, METHOD, 195)?);
        }
        Ok(source_file)
    }

    /// `JavaClass.<init>`
    fn java_class(&self, names: &Names) -> Read<()> {
        const CLASS: &str = "JavaClass";
        if let Some(name) = names.source_file {
            let found = self.constants.utf8(name);
            found.at("SourceFile", "getSourceFileName", 124).init(CLASS, &[226])?;
        }
        self.constants.class_name(names.class).init(CLASS, &[234])?;
        if names.superclass > 0 {
            self.constants.class_name(names.superclass).init(CLASS, &[244])?;
        }
        let mut interfaces = names.interfaces.iter();
        interfaces.try_for_each(|&name| self.constants.class_name(name).init(CLASS, &[251]))
    }
}
