//! The constructor of `ClassReader` and its methods that read a single value.

use std::cell::OnceCell;
use std::rc::Rc;

use super::failure::{illegal_argument, out_of_bounds, At, Read};

const NEWEST_MAJOR: i16 = 72;

/// Offsets are signed and wrap, because damaged files make those of the original do so.
pub struct ClassReader<'a> {
    pub(super) data: &'a [u8],
    /// Where the content of each constant starts, behind its tag.
    items: Vec<i32>,
    texts: Vec<OnceCell<Rc<str>>>,
    max_text_length: usize,
    /// Of the access flags.
    pub(super) header: i32,
    pub(super) bootstrap_methods: Option<Vec<i32>>,
}

impl<'a> ClassReader<'a> {
    pub fn new(data: &'a [u8]) -> Read<Self> {
        let mut reader = Self {
            data,
            items: Vec::new(),
            texts: Vec::new(),
            max_text_length: 0,
            header: 0,
            bootstrap_methods: None,
        };
        let major = reader.i16(6).at("<init>", 200)?;
        let minor = reader.i16(4).at("<init>", 201)?;
        if major > NEWEST_MAJOR || (major == NEWEST_MAJOR && minor != 0) {
            let message = format!("Unsupported class file version {major}.{}", minor as u16);
            return Err(illegal_argument(&message)).at("<init>", 206);
        }
        let has_bootstrap_methods = reader.read_constants()?;
        if has_bootstrap_methods {
            let found = reader.read_bootstrap_methods().at("<init>", 282)?;
            reader.bootstrap_methods = Some(found);
        }
        Ok(reader)
    }

    /// Whether a constant refers to a bootstrap method.
    fn read_constants(&mut self) -> Read<bool> {
        let count = usize::from(self.u16(8).at("<init>", 210)?);
        self.items = vec![0; count];
        self.texts = vec![OnceCell::new(); count];
        let mut has_bootstrap_methods = false;
        let mut offset: i32 = 10;
        let mut index = 1;
        while index < count {
            self.items[index] = offset + 1;
            index += 1;
            let size = match self.byte(offset).at("<init>", 226)? {
                3 | 4 | 9..=12 => 5,
                17 | 18 => {
                    has_bootstrap_methods = true;
                    5
                }
                5 | 6 => {
                    index += 1;
                    9
                }
                1 => {
                    let size = 3 + i32::from(self.u16(offset + 1).at("<init>", 250)?);
                    self.max_text_length = self.max_text_length.max(size as usize);
                    size
                }
                15 => 4,
                7 | 8 | 16 | 19 | 20 => 3,
                _ => return Err(illegal_argument("")).at("<init>", 269),
            };
            offset += size;
        }
        self.header = offset;
        Ok(has_bootstrap_methods)
    }

    fn read_bootstrap_methods(&self) -> Read<Vec<i32>> {
        const NAME: &str = "readBootstrapMethodsAttribute";
        let mut offset = self.first_attribute_offset().at(NAME, 3530)?;
        for _ in 0..self.u16(offset.wrapping_sub(2)).at(NAME, 3531)? {
            let name = self.utf8(offset).at(NAME, 3533)?;
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 3534)?;
            offset = offset.wrapping_add(6);
            if name.as_deref() == Some("BootstrapMethods") {
                if self.exceeds(length, offset) {
                    return Err(illegal_argument("")).at(NAME, 3538);
                }
                let count = self.u16(offset).at(NAME, 3541)?;
                let mut method = offset + 2;
                let mut found = Vec::with_capacity(count.into());
                for _ in 0..count {
                    found.push(method);
                    method += 4 + 2 * i32::from(self.u16(method + 2).at(NAME, 3549)?);
                }
                return Ok(found);
            }
            offset = offset.wrapping_add(length);
        }
        Err(illegal_argument("")).at(NAME, 3555)
    }

    /// Of the class.
    pub(super) fn first_attribute_offset(&self) -> Read<i32> {
        const NAME: &str = "getFirstAttributeOffset";
        let interfaces = self.u16(self.header + 6).at(NAME, 3484)?;
        let mut offset = self.header + 8 + 2 * i32::from(interfaces);
        for [count_line, attributes_line, length_line] in [[3487, 3494, 3502], [3507, 3510, 3513]] {
            let count = self.u16(offset).at(NAME, count_line)?;
            offset = offset.wrapping_add(2);
            for _ in 0..count {
                let attributes = self.u16(offset.wrapping_add(6)).at(NAME, attributes_line)?;
                offset = offset.wrapping_add(8);
                for _ in 0..attributes {
                    let length = self.i32(offset.wrapping_add(2)).at(NAME, length_line)?;
                    offset = offset.wrapping_add(6).wrapping_add(length);
                }
            }
        }
        Ok(offset.wrapping_add(2))
    }

    /// Whether so many bytes from the offset on are more than there are.
    pub(super) fn exceeds(&self, length: i32, offset: i32) -> bool {
        length > (self.data.len() as i32).wrapping_sub(offset)
    }

    pub(super) fn byte(&self, offset: i32) -> Read<u8> {
        let found = usize::try_from(offset).ok().and_then(|offset| self.data.get(offset));
        found.copied().ok_or_else(|| out_of_bounds(offset.into(), self.data.len()))
    }

    fn bytes<const N: usize>(&self, offset: i32) -> Read<[u8; N]> {
        let start = usize::try_from(offset).ok();
        let found = start.and_then(|start| self.data.get(start..start.checked_add(N)?));
        if let Some(found) = found.and_then(|found| found.try_into().ok()) {
            return Ok(found);
        }
        let mut bytes = [0; N];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = self.byte(offset.wrapping_add(index as i32))?;
        }
        Ok(bytes)
    }

    pub(super) fn u8(&self, offset: i32) -> Read<u8> {
        self.byte(offset).at("readByte", 3644)
    }

    pub(super) fn u16(&self, offset: i32) -> Read<u16> {
        self.bytes(offset).map(u16::from_be_bytes).at("readUnsignedShort", 3670)
    }

    pub(super) fn i16(&self, offset: i32) -> Read<i16> {
        self.bytes(offset).map(i16::from_be_bytes).at("readShort", 3682)
    }

    pub(super) fn i32(&self, offset: i32) -> Read<i32> {
        self.bytes(offset).map(i32::from_be_bytes).at("readInt", 3694)
    }

    pub(super) fn i64(&self, offset: i32) -> Read<()> {
        self.i32(offset).at("readLong", 3708)?;
        self.i32(offset.wrapping_add(4)).at("readLong", 3709).map(drop)
    }

    /// `cpInfoOffsets[index]`
    pub(super) fn item(&self, index: u16) -> Read<i32> {
        let found = self.items.get(usize::from(index)).copied();
        found.ok_or_else(|| out_of_bounds(index.into(), self.items.len()))
    }

    pub(super) fn utf8(&self, offset: i32) -> Read<Option<Rc<str>>> {
        let index = self.u16(offset).at("readUTF8", 3726)?;
        if offset == 0 || index == 0 {
            return Ok(None);
        }
        self.text(index).at("readUTF8", 3730).map(Some)
    }

    pub(super) fn text(&self, index: u16) -> Read<Rc<str>> {
        let Some(known) = self.texts.get(usize::from(index)) else {
            return Err(out_of_bounds(index.into(), self.texts.len())).at("readUtf", 3743);
        };
        if let Some(text) = known.get() {
            return Ok(text.clone());
        }
        let offset = self.item(index).at("readUtf", 3747)?;
        let length = self.u16(offset).at("readUtf", 3749)?;
        let text = self.decode(offset.wrapping_add(2), length.into(), self.max_text_length);
        let text: Rc<str> = text.at("readUtf", 3749)?.into();
        Ok(known.get_or_init(|| text).clone())
    }

    /// `limit` is the length of the buffer.
    pub(super) fn decode(&self, start: i32, length: i32, limit: usize) -> Read<String> {
        let end = start.wrapping_add(length);
        let plain = usize::try_from(start).ok().and_then(|start| {
            let bytes = self.data.get(start..usize::try_from(end).ok()?)?;
            (bytes.is_ascii() && bytes.len() <= limit).then(|| std::str::from_utf8(bytes).ok())?
        });
        if let Some(plain) = plain {
            return Ok(plain.to_owned());
        }
        let mut units: Vec<u16> = Vec::new();
        let mut offset = start;
        while offset < end {
            let first = self.byte(offset).at("readUtf", 3767)?;
            let (size, line) = match first {
                0..=0x7F => (1, 3769),
                _ if first & 0xE0 == 0xC0 => (2, 3771),
                _ => (3, 3774),
            };
            let mut unit = u16::from(first) & [0x7F, 0x1F, 0xF][size - 1];
            for index in 1..size as i32 {
                let next = self.byte(offset.wrapping_add(index)).at("readUtf", line)?;
                unit = (unit << 6) + u16::from(next & 0x3F);
            }
            if units.len() == limit {
                return Err(out_of_bounds(limit as i64, limit)).at("readUtf", line);
            }
            units.push(unit);
            offset = offset.wrapping_add(size as i32);
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// `readClass`, for the constant whose index is at the offset.
    pub(super) fn class(&self, offset: i32) -> Read<Option<Rc<str>>> {
        self.stringish(offset).at("readClass", 3815)
    }

    fn stringish(&self, offset: i32) -> Read<Option<Rc<str>>> {
        let index = self.u16(offset).at("readStringish", 3800)?;
        let item = self.item(index).at("readStringish", 3800)?;
        self.utf8(item).at("readStringish", 3800)
    }
}
