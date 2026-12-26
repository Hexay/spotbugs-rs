//! Reader for the JDK 9+ `lib/modules` runtime image.
//!
//! Layout: 28-byte header, redirect table, offsets table, location attributes, strings, resources.
//! Integers in the header and tables use the byte order of the platform that built the image.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

use memmap2::Mmap;

use crate::fast_hash::FastMap;

const MAGIC: u32 = 0xCAFE_DADA;
const HEADER_LEN: usize = 28;

const ATTR_END: u8 = 0;
const ATTR_MODULE: usize = 1;
const ATTR_PARENT: usize = 2;
const ATTR_BASE: usize = 3;
const ATTR_EXTENSION: usize = 4;
const ATTR_OFFSET: usize = 5;
const ATTR_COMPRESSED: usize = 6;
const ATTR_UNCOMPRESSED: usize = 7;

struct Location {
    offset: usize,
    compressed: usize,
    uncompressed: usize,
}

pub struct JImage {
    data: Mmap,
    resources_start: usize,
    classes: FastMap<String, Location>,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message)
}

fn slice(data: &[u8], start: usize, len: usize) -> Result<&[u8]> {
    let end = start.checked_add(len).ok_or_else(|| invalid("jimage offset overflow"))?;
    data.get(start..end).ok_or_else(|| invalid("truncated jimage"))
}

fn u32_at(data: &[u8], pos: usize) -> Result<u32> {
    let bytes = slice(data, pos, 4)?;
    Ok(u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

impl JImage {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: the runtime image is installed read-only and not modified while mapped.
        let data = unsafe { Mmap::map(&file)? };
        if u32_at(&data, 0)? != MAGIC {
            return Err(invalid("not a jimage file"));
        }
        let table_len = u32_at(&data, 16)? as usize;
        let locations_len = u32_at(&data, 20)? as usize;
        let strings_len = u32_at(&data, 24)? as usize;

        let offsets_start = HEADER_LEN + table_len * 4;
        let locations_start = offsets_start + table_len * 4;
        let strings_start = locations_start + locations_len;
        let resources_start = strings_start + strings_len;
        let locations = slice(&data, locations_start, locations_len)?;
        let strings = slice(&data, strings_start, strings_len)?;

        let mut classes = FastMap::with_capacity_and_hasher(table_len, Default::default());
        for i in 0..table_len {
            let at = u32_at(&data, offsets_start + i * 4)? as usize;
            let attrs = read_attributes(locations, at)?;
            let text = |kind: usize| string_at(strings, attrs[kind] as usize);
            if text(ATTR_EXTENSION)? != "class" || text(ATTR_MODULE)?.is_empty() {
                continue;
            }
            let (parent, base) = (text(ATTR_PARENT)?, text(ATTR_BASE)?);
            let name = if parent.is_empty() { base.to_owned() } else { format!("{parent}/{base}") };
            let location = Location {
                offset: attrs[ATTR_OFFSET] as usize,
                compressed: attrs[ATTR_COMPRESSED] as usize,
                uncompressed: attrs[ATTR_UNCOMPRESSED] as usize,
            };
            classes.insert(name, location);
        }
        Ok(Self { data, resources_start, classes })
    }

    /// Looks up a class by slashed name, e.g. `java/lang/Object`.
    pub fn class_bytes(&self, name: &str) -> Result<Option<&[u8]>> {
        let Some(location) = self.classes.get(name) else {
            return Ok(None);
        };
        // TODO: support images built with `jlink --compress`.
        if location.compressed != 0 {
            return Err(Error::new(ErrorKind::Unsupported, "compressed jimage resource"));
        }
        let start = self.resources_start + location.offset;
        slice(&self.data, start, location.uncompressed).map(Some)
    }

    /// Whether `class_bytes` fails for some classes.
    pub fn is_compressed(&self) -> bool {
        self.classes.values().any(|location| location.compressed != 0)
    }

    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(String::as_str)
    }
}

/// Each attribute is a (kind << 3 | len - 1) byte followed by a big-endian value.
fn read_attributes(locations: &[u8], mut pos: usize) -> Result<[u64; 8]> {
    let mut attrs = [0; 8];
    loop {
        let head = slice(locations, pos, 1)?[0];
        let kind = head >> 3;
        if kind == ATTR_END {
            return Ok(attrs);
        }
        let len = (head & 7) as usize + 1;
        let value = slice(locations, pos + 1, len)?.iter().fold(0, |v, b| v << 8 | *b as u64);
        *attrs.get_mut(kind as usize).ok_or_else(|| invalid("bad jimage attribute"))? = value;
        pos += 1 + len;
    }
}

fn string_at(strings: &[u8], pos: usize) -> Result<&str> {
    let tail = strings.get(pos..).ok_or_else(|| invalid("bad jimage string offset"))?;
    let end = tail.iter().position(|b| *b == 0).ok_or_else(|| invalid("unterminated string"))?;
    std::str::from_utf8(&tail[..end]).map_err(|_| invalid("non-UTF-8 jimage string"))
}
