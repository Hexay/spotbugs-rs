use std::cell::OnceCell;

use super::constant_pool::ConstantPool;
use super::instructions::Instructions;
use super::reader::{Reader, Result};

#[derive(Debug, Clone)]
pub struct ExceptionHandler {
    pub start_pc: u16,
    pub end_pc: u16,
    pub handler_pc: u16,
    /// Constant pool class index; 0 catches everything.
    pub catch_type: u16,
}

#[derive(Debug, Clone)]
pub struct LocalVariable {
    pub start_pc: u16,
    pub length: u16,
    pub name: String,
    pub descriptor: String,
    pub index: u16,
}

#[derive(Debug, Clone)]
pub struct InnerClass {
    pub inner: String,
    pub outer: Option<String>,
    pub name: Option<String>,
    pub access: u16,
}

#[derive(Debug, Clone)]
pub struct Code {
    pub attribute_length: usize,
    pub max_stack: u16,
    pub max_locals: u16,
    pub bytecode: Vec<u8>,
    pub handlers: Vec<ExceptionHandler>,
    pub attributes: Vec<Attribute>,
    has_back_branch: OnceCell<bool>,
}

impl Code {
    /// Whether an instruction jumps to itself or backwards. Every detector asks this.
    pub fn has_back_branch(&self) -> bool {
        *self.has_back_branch.get_or_init(|| has_back_branch(&self.bytecode))
    }

    /// The first table, if there is one.
    pub fn local_variables(&self) -> Option<&[LocalVariable]> {
        self.attributes.iter().find_map(|attribute| match attribute {
            Attribute::LocalVariables(variables) => Some(variables.as_slice()),
            _ => None,
        })
    }
}

#[derive(Debug, Clone)]
pub enum Attribute {
    Code(Code),
    ConstantValue(u16),
    Exceptions(Vec<String>),
    SourceFile(String),
    Signature(String),
    LineNumbers(Vec<(u16, u16)>),
    LocalVariables(Vec<LocalVariable>),
    /// The same with generic signatures in the place of the descriptors.
    LocalVariableTypes(Vec<LocalVariable>),
    InnerClasses(Vec<InnerClass>),
    EnclosingMethod { class: String, method: Option<(String, String)> },
    BootstrapMethods(Vec<(u16, Vec<u16>)>),
    Synthetic,
    Deprecated,
    /// Annotations, StackMapTable and anything unrecognised, kept raw.
    Other { name: String, data: Vec<u8> },
}

pub(super) fn read_all(r: &mut Reader, cp: &ConstantPool) -> Result<Vec<Attribute>> {
    r.list(|r| {
        let name = cp.utf8(r.u16()?)?;
        let len = r.u32()? as usize;
        read_one(name, r.bytes(len)?, cp)
    })
}

fn read_one(name: &str, data: &[u8], cp: &ConstantPool) -> Result<Attribute> {
    let r = &mut Reader::new(data);
    Ok(match name {
        "Code" => Attribute::Code(read_code(r, data.len(), cp)?),
        "ConstantValue" => Attribute::ConstantValue(r.u16()?),
        "Exceptions" => Attribute::Exceptions(r.list(|r| Ok(cp.class_name(r.u16()?)?.to_owned()))?),
        "SourceFile" => Attribute::SourceFile(cp.utf8(r.u16()?)?.to_owned()),
        "Signature" => Attribute::Signature(cp.utf8(r.u16()?)?.to_owned()),
        "LineNumberTable" => Attribute::LineNumbers(r.list(|r| Ok((r.u16()?, r.u16()?)))?),
        "LocalVariableTable" => Attribute::LocalVariables(r.list(|r| read_local(r, cp))?),
        "LocalVariableTypeTable" => {
            Attribute::LocalVariableTypes(r.list(|r| read_local(r, cp))?)
        }
        "InnerClasses" => Attribute::InnerClasses(r.list(|r| read_inner_class(r, cp))?),
        "EnclosingMethod" => {
            let class = cp.class_name(r.u16()?)?.to_owned();
            let method = match r.u16()? {
                0 => None,
                i => cp.name_and_type(i).map(|(n, d)| Some((n.to_owned(), d.to_owned())))?,
            };
            Attribute::EnclosingMethod { class, method }
        }
        "BootstrapMethods" => {
            Attribute::BootstrapMethods(r.list(|r| Ok((r.u16()?, r.list(Reader::u16)?)))?)
        }
        "Synthetic" => Attribute::Synthetic,
        "Deprecated" => Attribute::Deprecated,
        _ => Attribute::Other { name: name.to_owned(), data: data.to_vec() },
    })
}

fn has_back_branch(bytecode: &[u8]) -> bool {
    Instructions::new(bytecode).map_while(Result::ok).any(|instruction| {
        let pc = instruction.pc as i64;
        let (default, cases) = instruction.switch_targets().unzip();
        let mut targets = instruction.branch_target().into_iter().chain(default);
        targets.any(|target| target <= pc)
            || cases.is_some_and(|cases| cases.iter().any(|target| *target <= pc))
    })
}

fn read_code(r: &mut Reader, attribute_length: usize, cp: &ConstantPool) -> Result<Code> {
    let max_stack = r.u16()?;
    let max_locals = r.u16()?;
    let len = r.u32()? as usize;
    Ok(Code {
        has_back_branch: OnceCell::new(),
        attribute_length,
        max_stack,
        max_locals,
        bytecode: r.bytes(len)?.to_vec(),
        handlers: r.list(|r| {
            Ok(ExceptionHandler {
                start_pc: r.u16()?,
                end_pc: r.u16()?,
                handler_pc: r.u16()?,
                catch_type: r.u16()?,
            })
        })?,
        attributes: read_all(r, cp)?,
    })
}

fn read_local(r: &mut Reader, cp: &ConstantPool) -> Result<LocalVariable> {
    Ok(LocalVariable {
        start_pc: r.u16()?,
        length: r.u16()?,
        name: cp.utf8(r.u16()?)?.to_owned(),
        descriptor: cp.utf8(r.u16()?)?.to_owned(),
        index: r.u16()?,
    })
}

fn read_inner_class(r: &mut Reader, cp: &ConstantPool) -> Result<InnerClass> {
    let inner = cp.class_name(r.u16()?)?.to_owned();
    let outer = cp.optional_class_name(r.u16()?)?.map(str::to_owned);
    let name = match r.u16()? {
        0 => None,
        i => Some(cp.utf8(i)?.to_owned()),
    };
    Ok(InnerClass { inner, outer, name, access: r.u16()? })
}
