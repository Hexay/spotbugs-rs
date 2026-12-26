use super::attributes::{self, Attribute, Code};
use super::constant_pool::ConstantPool;
use super::reader::{ParseError, Reader, Result};

const ACC_SYNTHETIC: u16 = 0x1000;

#[derive(Debug, Clone)]
pub struct Member {
    pub access: u16,
    pub name: String,
    pub descriptor: String,
    pub attributes: Vec<Attribute>,
}

impl Member {
    pub fn code(&self) -> Option<&Code> {
        self.attributes.iter().find_map(|a| match a {
            Attribute::Code(code) => Some(code),
            _ => None,
        })
    }

    /// With type parameters, if there is a signature with those.
    pub fn source_signature(&self) -> Option<&str> {
        signature(&self.attributes)
    }

    /// The slashed names of the exceptions that a method declares.
    pub fn exceptions(&self) -> &[String] {
        let declared = self.attributes.iter().find_map(|a| match a {
            Attribute::Exceptions(names) => Some(names.as_slice()),
            _ => None,
        });
        declared.unwrap_or_default()
    }
}

fn signature(attributes: &[Attribute]) -> Option<&str> {
    attributes.iter().find_map(|a| match a {
        Attribute::Signature(signature) => Some(signature.as_str()),
        _ => None,
    })
}

impl ClassFile {
    pub fn source_signature(&self) -> Option<&str> {
        signature(&self.attributes)
    }

    /// The modifiers that `XClass` has: those from the source for a member class.
    pub fn source_access(&self) -> u16 {
        let entries = self.attributes.iter().filter_map(|a| match a {
            Attribute::InnerClasses(entries) => Some(entries),
            _ => None,
        });
        let own = entries.flatten().filter(|e| e.inner == self.name && e.outer.is_some()).last();
        own.map_or(self.access, |entry| entry.access)
    }
}

#[derive(Debug, Clone)]
pub struct ClassFile {
    pub minor: u16,
    pub major: u16,
    pub constants: ConstantPool,
    pub access: u16,
    pub name: String,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    pub fields: Vec<Member>,
    pub methods: Vec<Member>,
    pub attributes: Vec<Attribute>,
}

pub fn parse(data: &[u8]) -> Result<ClassFile> {
    let r = &mut Reader::new(data);
    let magic = r.u32()?;
    if magic != 0xCAFE_BABE {
        return Err(ParseError::BadMagic(magic));
    }
    let minor = r.u16()?;
    let major = r.u16()?;
    let constants = ConstantPool::read(r)?;
    let access = r.u16()?;
    let name = constants.class_name(r.u16()?)?.to_owned();
    let superclass = constants.optional_class_name(r.u16()?)?.map(str::to_owned);
    let interfaces = r.list(|r| Ok(constants.class_name(r.u16()?)?.to_owned()))?;
    let fields = r.list(|r| read_member(r, &constants))?;
    let methods = r.list(|r| read_member(r, &constants))?;
    let attributes = attributes::read_all(r, &constants)?;
    Ok(ClassFile {
        minor,
        major,
        constants,
        access,
        name,
        superclass,
        interfaces,
        fields,
        methods,
        attributes,
    })
}

pub fn is_synthetic(member: &Member) -> bool {
    member.access & ACC_SYNTHETIC != 0
        || member.attributes.iter().any(|a| matches!(a, Attribute::Synthetic))
}

fn read_member(r: &mut Reader, cp: &ConstantPool) -> Result<Member> {
    Ok(Member {
        access: r.u16()?,
        name: cp.utf8(r.u16()?)?.to_owned(),
        descriptor: cp.utf8(r.u16()?)?.to_owned(),
        attributes: attributes::read_all(r, cp)?,
    })
}
