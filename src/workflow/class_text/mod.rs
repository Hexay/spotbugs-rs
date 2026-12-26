//! What `toString` of BCEL's `JavaClass`, `Method` and `Code` returns.

mod annotations;
mod attributes;
mod code;
mod constants;
mod module;
mod signature;
mod stack_map;

use self::attributes::Attribute;
use self::code::Code;
use self::signature::{access, access_prefix, compact};
use crate::classfile::reader::{Reader, Result};
use crate::classfile::ConstantPool;

struct LocalVariable {
    start: u16,
    length: u16,
    name: String,
    signature: String,
    index: u16,
}

struct Member<'a> {
    access: u16,
    name: &'a str,
    signature: &'a str,
    attributes: Vec<Attribute<'a>>,
}

/// A class file whose attributes are not parsed yet.
pub struct ClassText<'a> {
    pool: &'a ConstantPool,
    version: [u16; 2],
    access: u16,
    name: String,
    superclass: String,
    interfaces: Vec<String>,
    fields: Vec<Member<'a>>,
    methods: Vec<Member<'a>>,
    attributes: Vec<Attribute<'a>>,
}

/// The constants of a class file, and where they end.
pub fn read_constants(data: &[u8]) -> Result<(ConstantPool, usize)> {
    let r = &mut Reader::new(data);
    r.u64()?;
    let pool = ConstantPool::read(r)?;
    Ok((pool, r.position()))
}

fn read_attributes<'a>(r: &mut Reader<'a>, pool: &'a ConstantPool) -> Result<Vec<Attribute<'a>>> {
    r.list(|r| {
        let name = pool.utf8(r.u16()?)?;
        let length = r.u32()? as usize;
        Ok(Attribute { name, data: r.bytes(length)? })
    })
}

fn read_members<'a>(r: &mut Reader<'a>, pool: &'a ConstantPool) -> Result<Vec<Member<'a>>> {
    r.list(|r| {
        Ok(Member {
            access: r.u16()?,
            name: pool.utf8(r.u16()?)?,
            signature: pool.utf8(r.u16()?)?,
            attributes: read_attributes(r, pool)?,
        })
    })
}

impl<'a> ClassText<'a> {
    /// `data` without the constants.
    pub fn read(header: &[u8], data: &'a [u8], pool: &'a ConstantPool) -> Result<Self> {
        let version = &mut Reader::new(header);
        version.u32()?;
        let (minor, major) = (version.u16()?, version.u16()?);
        let r = &mut Reader::new(data);
        let class = |index| Ok(compact(pool.class_name(index)?, false));
        Ok(Self {
            pool,
            version: [major, minor],
            access: r.u16()?,
            name: class(r.u16()?)?,
            superclass: compact(pool.optional_class_name(r.u16()?)?.unwrap_or("java/lang/Object"), false),
            interfaces: r.list(|r| class(r.u16()?))?,
            fields: read_members(r, pool)?,
            methods: read_members(r, pool)?,
            attributes: read_attributes(r, pool)?,
        })
    }

    pub fn constants(&self) -> String {
        constants::list(self.pool)
    }

    /// Of each method with its code, as `System.out.println` gets them.
    pub fn method_texts(&self) -> Result<Vec<String>> {
        let mut texts = Vec::new();
        for method in &self.methods {
            texts.push(self.method(method)?);
            if let Some(code) = self.code(method)? {
                texts.push(code.text(self.pool)?);
            }
        }
        Ok(texts)
    }

    pub fn text(&self, file_name: &str) -> Result<String> {
        let Self { pool, version: [major, minor], access, name, superclass, .. } = self;
        let kind = if access & 0x200 != 0 { "interface" } else { "class" };
        let mut out = format!("{}{kind} {name} extends {superclass}\n", access_prefix(*access, true));
        if !self.interfaces.is_empty() {
            out += &format!("implements\t\t{}\n", self.interfaces.join(", "));
        }
        let source = self.attributes.iter().find(|attribute| attribute.name == "SourceFile");
        let source = source.map(|source| pool.utf8(Reader::new(source.data).u16()?)).transpose()?;
        let facts = [
            ("file name\t\t", file_name.to_owned()),
            ("compiled from\t\t", source.unwrap_or("<Unknown>").to_owned()),
            ("compiler version\t", format!("{major}.{minor}")),
            ("access flags\t\t", access.to_string()),
            ("constant pool\t\t", format!("{} entries", pool.len())),
            ("ACC_SUPER flag\t\t", (access & 0x20 != 0).to_string()),
        ];
        out.extend(facts.map(|(label, fact)| format!("{label}{fact}\n")));
        if !self.attributes.is_empty() {
            out += "\nAttribute(s):\n";
        }
        for attribute in &self.attributes {
            out += &indented(&attributes::text(attribute, pool)?);
        }
        self.write_annotations(&mut out)?;
        for (label, members) in [("fields", &self.fields), ("methods", &self.methods)] {
            if !members.is_empty() {
                out += &format!("\n{} {label}:\n", members.len());
            }
            for member in members {
                let text = if label == "fields" { self.field(member) } else { self.method(member) };
                out += &format!("\t{}\n", text?);
            }
        }
        Ok(out)
    }

    fn write_annotations(&self, out: &mut String) -> Result<()> {
        let mut annotations = Vec::new();
        for attribute in &self.attributes {
            if matches!(attribute.name, "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations") {
                annotations.extend(annotations::read_all(&mut Reader::new(attribute.data), self.pool)?);
            }
        }
        if !annotations.is_empty() {
            *out += "\nAnnotation(s):\n";
        }
        out.extend(annotations.iter().map(|annotation| indented(annotation)));
        Ok(())
    }

    fn field(&self, field: &Member) -> Result<String> {
        let kind = signature::type_name(field.signature, true)?;
        let mut out = format!("{}{kind} {}", access_prefix(field.access, false), field.name);
        let (values, others): (Vec<_>, Vec<_>) =
            field.attributes.iter().partition(|attribute| attribute.name == "ConstantValue");
        if let Some(value) = values.first() {
            out += &format!(" = {}", attributes::text(value, self.pool)?);
        }
        for attribute in others {
            out += &format!(" [{}]", attributes::text(attribute, self.pool)?);
        }
        Ok(out)
    }

    fn method(&self, method: &Member) -> Result<String> {
        let code = self.code(method)?;
        let table = code.iter().flat_map(|code| &code.attributes);
        let variables = table.into_iter().find(|table| table.name == "LocalVariableTable");
        let variables = variables
            .map(|table| attributes::read_variables(&mut Reader::new(table.data), self.pool))
            .transpose()?;
        let access = access(method.access, false);
        let mut out = signature::method(method.signature, method.name, &access, variables.as_deref())?;
        for attribute in &method.attributes {
            if !matches!(attribute.name, "Code" | "Exceptions") {
                out += &format!(" [{}]", attributes::text(attribute, self.pool)?);
            }
        }
        if let Some(thrown) = method.attributes.iter().find(|a| a.name == "Exceptions") {
            out += &format!("\n\t\tthrows {}", attributes::text(thrown, self.pool)?);
        }
        Ok(out)
    }

    fn code(&self, method: &Member<'a>) -> Result<Option<Code<'a>>> {
        let code = method.attributes.iter().find(|attribute| attribute.name == "Code");
        code.map(|code| Code::read(code.data, self.pool)).transpose()
    }
}

/// `JavaClass.indent` leaves out empty lines.
fn indented(text: &str) -> String {
    text.split('\n').filter(|line| !line.is_empty()).map(|line| format!("\t{line}\n")).collect()
}
