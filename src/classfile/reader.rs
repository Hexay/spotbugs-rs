use std::fmt;

use crate::java::JavaException;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    UnexpectedEof { offset: usize },
    BadMagic(u32),
    BadConstantTag { index: usize, tag: u8 },
    BadConstantIndex(u16),
    BadModifiedUtf8 { index: usize },
    BadElementTag(u8),
    /// What a detector of the original throws at a class that is fine.
    Thrown(Box<JavaException>),
}

impl From<JavaException> for ParseError {
    fn from(e: JavaException) -> Self {
        Self::Thrown(Box::new(e))
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { offset } => write!(f, "unexpected end of class file at {offset}"),
            Self::BadMagic(m) => write!(f, "bad magic {m:#010x}"),
            Self::BadConstantTag { index, tag } => write!(f, "bad constant tag {tag} at #{index}"),
            Self::BadConstantIndex(i) => write!(f, "bad constant pool index #{i}"),
            Self::BadModifiedUtf8 { index } => write!(f, "malformed UTF-8 constant at #{index}"),
            Self::BadElementTag(tag) => write!(f, "bad annotation element tag {tag}"),
            Self::Thrown(e) => f.write_str(&e.text),
        }
    }
}

impl std::error::Error for ParseError {}

pub type Result<T> = std::result::Result<T, ParseError>;

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).filter(|&e| e <= self.data.len());
        let end = end.ok_or(ParseError::UnexpectedEof { offset: self.pos })?;
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    /// Reads a u16 count followed by that many items.
    pub fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let count = self.u16()?;
        (0..count).map(|_| item(self)).collect()
    }
}
