use super::reader::{ParseError, Reader, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// Index 0 and the second slot of every long/double.
    Unusable,
    Utf8(String),
    Integer(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    String(u16),
    Fieldref { class: u16, name_and_type: u16 },
    Methodref { class: u16, name_and_type: u16 },
    InterfaceMethodref { class: u16, name_and_type: u16 },
    NameAndType { name: u16, descriptor: u16 },
    MethodHandle { kind: u8, reference: u16 },
    MethodType(u16),
    Dynamic { bootstrap: u16, name_and_type: u16 },
    InvokeDynamic { bootstrap: u16, name_and_type: u16 },
    Module(u16),
    Package(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberRef<'a> {
    /// Slashed, or an array descriptor.
    pub class: &'a str,
    pub name: &'a str,
    pub descriptor: &'a str,
}

#[derive(Debug, Clone, Default)]
pub struct ConstantPool(Vec<Constant>);

impl ConstantPool {
    pub fn read(r: &mut Reader) -> Result<Self> {
        let count = r.u16()? as usize;
        let mut pool = Vec::with_capacity(count);
        pool.push(Constant::Unusable);
        while pool.len() < count {
            let constant = read_constant(r, pool.len())?;
            let wide = matches!(constant, Constant::Long(_) | Constant::Double(_));
            pool.push(constant);
            if wide {
                pool.push(Constant::Unusable);
            }
        }
        Ok(Self(pool))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Constant> {
        self.0.iter()
    }

    pub fn get(&self, index: u16) -> Result<&Constant> {
        self.0.get(index as usize).ok_or(ParseError::BadConstantIndex(index))
    }

    pub fn utf8(&self, index: u16) -> Result<&str> {
        match self.get(index)? {
            Constant::Utf8(s) => Ok(s),
            _ => Err(ParseError::BadConstantIndex(index)),
        }
    }

    pub fn class_name(&self, index: u16) -> Result<&str> {
        match self.get(index)? {
            Constant::Class(name) => self.utf8(*name),
            _ => Err(ParseError::BadConstantIndex(index)),
        }
    }

    pub fn mentions_class(&self, name: &str) -> bool {
        self.iter().any(|constant| {
            matches!(constant, Constant::Class(index) if self.utf8(*index) == Ok(name))
        })
    }

    pub fn optional_class_name(&self, index: u16) -> Result<Option<&str>> {
        if index == 0 { Ok(None) } else { self.class_name(index).map(Some) }
    }

    /// The field or method that an instruction refers to.
    pub fn member(&self, index: u16) -> Result<MemberRef<'_>> {
        match self.get(index)? {
            Constant::Fieldref { class, name_and_type }
            | Constant::Methodref { class, name_and_type }
            | Constant::InterfaceMethodref { class, name_and_type } => {
                let (name, descriptor) = self.name_and_type(*name_and_type)?;
                Ok(MemberRef { class: self.class_name(*class)?, name, descriptor })
            }
            _ => Err(ParseError::BadConstantIndex(index)),
        }
    }

    /// `ConstantPoolGen.addFieldref` and `addMethodref`
    pub fn add_member(&mut self, member: MemberRef, is_field: bool) -> u16 {
        let class = self.add_utf8(member.class);
        let class = self.add(Constant::Class(class));
        let name = self.add_utf8(member.name);
        let descriptor = self.add_utf8(member.descriptor);
        let name_and_type = self.add(Constant::NameAndType { name, descriptor });
        self.add(match is_field {
            true => Constant::Fieldref { class, name_and_type },
            false => Constant::Methodref { class, name_and_type },
        })
    }

    fn add_utf8(&mut self, text: &str) -> u16 {
        self.add(Constant::Utf8(text.to_owned()))
    }

    /// The index of the constant, which is new unless there is one like it.
    fn add(&mut self, constant: Constant) -> u16 {
        let known = self.iter().position(|known| *known == constant);
        let index = known.unwrap_or_else(|| {
            self.0.push(constant);
            self.0.len() - 1
        });
        index as u16
    }

    /// Name and descriptor of what an `invokedynamic` instruction calls.
    pub fn call_site(&self, index: u16) -> Result<(&str, &str)> {
        match self.get(index)? {
            Constant::InvokeDynamic { name_and_type, .. } => self.name_and_type(*name_and_type),
            _ => Err(ParseError::BadConstantIndex(index)),
        }
    }

    /// Every field and method that the class refers to.
    pub fn members(&self) -> impl Iterator<Item = MemberRef<'_>> {
        (0..self.len()).filter_map(|index| self.member(u16::try_from(index).ok()?).ok())
    }

    pub fn name_and_type(&self, index: u16) -> Result<(&str, &str)> {
        match self.get(index)? {
            Constant::NameAndType { name, descriptor } => {
                Ok((self.utf8(*name)?, self.utf8(*descriptor)?))
            }
            _ => Err(ParseError::BadConstantIndex(index)),
        }
    }
}

fn read_constant(r: &mut Reader, index: usize) -> Result<Constant> {
    let tag = r.u8()?;
    Ok(match tag {
        1 => {
            let len = r.u16()? as usize;
            let text = decode_modified_utf8(r.bytes(len)?);
            Constant::Utf8(text.ok_or(ParseError::BadModifiedUtf8 { index })?)
        }
        3 => Constant::Integer(r.u32()? as i32),
        4 => Constant::Float(f32::from_bits(r.u32()?)),
        5 => Constant::Long(r.u64()? as i64),
        6 => Constant::Double(f64::from_bits(r.u64()?)),
        7 => Constant::Class(r.u16()?),
        8 => Constant::String(r.u16()?),
        9 => Constant::Fieldref { class: r.u16()?, name_and_type: r.u16()? },
        10 => Constant::Methodref { class: r.u16()?, name_and_type: r.u16()? },
        11 => Constant::InterfaceMethodref { class: r.u16()?, name_and_type: r.u16()? },
        12 => Constant::NameAndType { name: r.u16()?, descriptor: r.u16()? },
        15 => Constant::MethodHandle { kind: r.u8()?, reference: r.u16()? },
        16 => Constant::MethodType(r.u16()?),
        17 => Constant::Dynamic { bootstrap: r.u16()?, name_and_type: r.u16()? },
        18 => Constant::InvokeDynamic { bootstrap: r.u16()?, name_and_type: r.u16()? },
        19 => Constant::Module(r.u16()?),
        20 => Constant::Package(r.u16()?),
        _ => return Err(ParseError::BadConstantTag { index, tag }),
    })
}

// TODO: unpaired surrogates become U+FFFD here; Java keeps them, so string-constant detectors may differ.
fn decode_modified_utf8(bytes: &[u8]) -> Option<String> {
    if bytes.is_ascii() {
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    let mut units = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let continuation = |i: usize| bytes.get(i).filter(|b| *b & 0xC0 == 0x80).map(|b| (b & 0x3F) as u16);
    while i < bytes.len() {
        let b = bytes[i] as u16;
        match b >> 4 {
            0..=7 => {
                units.push(b);
                i += 1;
            }
            12 | 13 => {
                units.push((b & 0x1F) << 6 | continuation(i + 1)?);
                i += 2;
            }
            14 => {
                units.push((b & 0x0F) << 12 | continuation(i + 1)? << 6 | continuation(i + 2)?);
                i += 3;
            }
            _ => return None,
        }
    }
    Some(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::decode_modified_utf8;

    #[test]
    fn decodes_nul_and_surrogate_pairs() {
        assert_eq!(decode_modified_utf8(&[0xC0, 0x80]).unwrap(), "\0");
        let emoji = [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80];
        assert_eq!(decode_modified_utf8(&emoji).unwrap(), "\u{1F600}");
        assert!(decode_modified_utf8(&[0xC3]).is_none());
    }
}
