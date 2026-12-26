//! `java.io.DataInputStream` of Java 11.

use std::borrow::Cow;

use super::failure::{fail, Read};

pub struct Input<'a> {
    rest: &'a [u8],
}

impl<'a> Input<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { rest: data }
    }

    /// What is left to read.
    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }

    fn take(&mut self, count: usize, callers: &[(&str, u32)]) -> Read<&'a [u8]> {
        let Some((taken, rest)) = self.rest.split_at_checked(count) else {
            return failed("java.io.EOFException", "", callers);
        };
        self.rest = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self, callers: &[(&str, u32)]) -> Read<[u8; N]> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.take(N, callers)?);
        Ok(bytes)
    }

    pub fn i8(&mut self) -> Read<i8> {
        self.array(&[("readByte", 272)]).map(i8::from_be_bytes)
    }

    pub fn u8(&mut self) -> Read<u8> {
        self.array(&[("readUnsignedByte", 295)]).map(u8::from_be_bytes)
    }

    pub fn u16(&mut self) -> Read<u16> {
        self.array(&[("readUnsignedShort", 345)]).map(u16::from_be_bytes)
    }

    pub fn u16s(&mut self, count: usize) -> Read<()> {
        (0..count).try_for_each(|_| self.u16().map(drop))
    }

    pub fn i32(&mut self) -> Read<i32> {
        self.array(&[("readInt", 397)]).map(i32::from_be_bytes)
    }

    pub fn f32(&mut self) -> Read<()> {
        self.take(4, &[("readInt", 397), ("readFloat", 451)]).map(drop)
    }

    pub fn i64(&mut self) -> Read<()> {
        self.take(8, &[("readFully", 202), ("readLong", 421)]).map(drop)
    }

    pub fn f64(&mut self) -> Read<()> {
        self.take(8, &[("readFully", 202), ("readLong", 421), ("readDouble", 473)]).map(drop)
    }

    /// `readFully`
    pub fn skip(&mut self, count: usize) -> Read<()> {
        self.take(count, &[("readFully", 202), ("readFully", 170)]).map(drop)
    }

    /// `readUTF`, without decoding.
    pub fn utf(&mut self) -> Read<()> {
        let length = self.array(&[("readUnsignedShort", 345), ("readUTF", 594), ("readUTF", 569)])?;
        let length = u16::from_be_bytes(length).into();
        let bytes = self.take(length, &[("readFully", 202), ("readUTF", 614), ("readUTF", 569)])?;
        if bytes.is_ascii() {
            return Ok(());
        }
        decode(bytes, |_| ())
    }
}

/// The text of a constant that `Input::utf` accepted.
pub fn text(bytes: &[u8]) -> Read<Cow<'_, str>> {
    if let (true, Ok(plain)) = (bytes.is_ascii(), std::str::from_utf8(bytes)) {
        return Ok(plain.into());
    }
    let mut units = Vec::with_capacity(bytes.len());
    decode(bytes, |unit| units.push(unit))?;
    Ok(String::from_utf16_lossy(&units).into())
}

fn decode(bytes: &[u8], mut found: impl FnMut(u16)) -> Read<()> {
    let mut start = 0;
    while let Some(&first) = bytes.get(start) {
        let (size, partial_line, malformed_line) = match first >> 4 {
            0..=7 => (1, 0, 0),
            12 | 13 => (2, 635, 639),
            14 => (3, 648, 653),
            _ => return malformed(start, 661),
        };
        let Some(rest) = bytes.get(start + 1..start + size) else {
            return not_utf("malformed input: partial character at end", partial_line);
        };
        if rest.iter().any(|byte| byte & 0xC0 != 0x80) {
            return malformed(start + 2, malformed_line);
        }
        let head = u16::from(first) & [0x7F, 0x1F, 0xF][size - 1];
        found(rest.iter().fold(head, |unit, byte| (unit << 6) | u16::from(byte & 0x3F)));
        start += size;
    }
    Ok(())
}

fn malformed(position: usize, line: u32) -> Read<()> {
    not_utf(&format!("malformed input around byte {position}"), line)
}

fn not_utf(message: &str, line: u32) -> Read<()> {
    failed("java.io.UTFDataFormatException", message, &[("readUTF", line), ("readUTF", 569)])
}

fn failed<T>(class: &str, message: &str, callers: &[(&str, u32)]) -> Read<T> {
    let frame = |(method, line): &(&str, u32)| {
        format!("java.base/java.io.DataInputStream.{method}(DataInputStream.java:{line})")
    };
    let frames: Vec<String> = callers.iter().map(frame).collect();
    fail(class, message, &frames.iter().map(String::as_str).collect::<Vec<_>>())
}
