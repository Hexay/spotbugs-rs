//! `java.util.zip.ZipOutputStream` with its default settings, for files without Zip64.

use std::collections::HashSet;
use std::io::{self, Error, ErrorKind, Write};

use chrono::{DateTime, Datelike, Timelike};
use flate2::{Compression, Crc};

use super::deflate::deflate;
use super::local_zone;
use super::zip_extra::{times_in, without, EXTENDED_TIMES, ZIP64};

/// The fields of a `ZipEntry` that a caller sets.
pub struct NewEntry<'a> {
    pub name: &'a str,
    /// In epoch milliseconds.
    pub time: i64,
    pub extra: &'a [u8],
    pub comment: &'a str,
}

struct Written {
    name: String,
    comment: String,
    dos_time: u32,
    /// Seconds of the time of modification, last access and creation.
    times: [Option<i32>; 3],
    extra: Vec<u8>,
    crc: u32,
    packed: u32,
    size: u32,
    offset: u32,
}

pub struct ZipOutput<W: Write> {
    out: W,
    level: Compression,
    position: u32,
    names: HashSet<String>,
    entries: Vec<Written>,
}

const VERSION: u16 = 20;
/// Sizes come after the data, and names are in UTF-8.
const FLAGS: u16 = 0x0808;
const DEFLATED: u16 = 8;
const DOS_TIME_BEFORE_1980: u32 = (1 << 21) | (1 << 16);

impl<W: Write> ZipOutput<W> {
    pub fn new(out: W) -> Self {
        Self::with_level(out, Compression::default())
    }

    /// `setLevel`
    pub fn with_level(out: W, level: Compression) -> Self {
        Self { out, level, position: 0, names: HashSet::new(), entries: Vec::new() }
    }

    /// `putNextEntry`, `write` and `closeEntry`
    pub fn add(&mut self, entry: &NewEntry, data: &[u8]) -> io::Result<()> {
        let (dos_time, times) = times_of(entry)?;
        if !self.names.insert(entry.name.to_owned()) {
            return Err(Error::new(ErrorKind::InvalidData, format!("duplicate entry: {}", entry.name)));
        }
        let mut written = Written {
            name: entry.name.to_owned(),
            comment: entry.comment.to_owned(),
            dos_time,
            times,
            extra: without(entry.extra, &[EXTENDED_TIMES, ZIP64]),
            crc: 0,
            packed: 0,
            size: small(data.len())?,
            offset: self.position,
        };
        let mut head = Record::new(0x0403_4b50);
        head.short(VERSION).short(FLAGS).short(DEFLATED).int(dos_time).int(0).int(0).int(0);
        let times = written.extended_times(true);
        head.short(small(entry.name.len())?).short(small(times.len() + written.extra.len())?);
        head.bytes(entry.name.as_bytes()).bytes(&times).bytes(&written.extra);
        self.write(&head.0)?;

        let packed = deflate(data, self.level)?;
        self.write(&packed)?;
        let mut crc = Crc::new();
        crc.update(data);
        (written.crc, written.packed) = (crc.sum(), small(packed.len())?);
        let mut tail = Record::new(0x0807_4b50);
        tail.int(written.crc).int(written.packed).int(written.size);
        self.write(&tail.0)?;
        self.entries.push(written);
        Ok(())
    }

    /// Returns the stream below, which stays open.
    pub fn close(mut self) -> io::Result<W> {
        let start = self.position;
        for entry in std::mem::take(&mut self.entries) {
            self.write(&entry.central_record()?)?;
        }
        let count: u16 = small(self.names.len())?;
        let mut end = Record::new(0x0605_4b50);
        end.short(0).short(0).short(count).short(count);
        end.int(self.position - start).int(start).short(0);
        self.write(&end.0)?;
        Ok(self.out)
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let end = self.position.checked_add(small(data.len())?);
        self.position = end.filter(|end| *end < u32::MAX).ok_or_else(too_large)?;
        self.out.write_all(data)
    }
}

impl Written {
    /// The central directory only has the time of modification, but tells of the others.
    fn extended_times(&self, is_local: bool) -> Vec<u8> {
        if self.times.iter().all(Option::is_none) {
            return Vec::new();
        }
        let flags = (0..3).filter(|i| self.times[*i].is_some()).fold(0, |flags, i| flags | 1 << i);
        let shown = if is_local { &self.times[..] } else { &self.times[..1] };
        let times: Vec<u8> = shown.iter().flatten().flat_map(|time| time.to_le_bytes()).collect();
        let mut field = Record(Vec::new());
        field.short(EXTENDED_TIMES).short(times.len() as u16 + 1).bytes(&[flags]).bytes(&times);
        field.0
    }

    fn central_record(&self) -> io::Result<Vec<u8>> {
        let times = self.extended_times(false);
        let mut record = Record::new(0x0201_4b50);
        record.short(VERSION).short(VERSION).short(FLAGS).short(DEFLATED).int(self.dos_time);
        record.int(self.crc).int(self.packed).int(self.size);
        record.short(small(self.name.len())?).short(small(times.len() + self.extra.len())?);
        record.short(small(self.comment.len())?).short(0).short(0).int(0).int(self.offset);
        record.bytes(self.name.as_bytes()).bytes(&times).bytes(&self.extra);
        record.bytes(self.comment.as_bytes());
        Ok(record.0)
    }
}

/// Little-endian fields.
struct Record(Vec<u8>);

impl Record {
    fn new(signature: u32) -> Self {
        Self(signature.to_le_bytes().to_vec())
    }

    fn short(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn int(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }
}

/// `setTime` and then `setExtra`, whose times win.
fn times_of(entry: &NewEntry) -> io::Result<(u32, [Option<i32>; 3])> {
    let local = DateTime::from_timestamp_millis(entry.time).map(|time| time.with_timezone(&local_zone()));
    let local = local.filter(|local| entry.time >= 0 && local.year() >= 1980);
    let [mut modified, accessed, created] = times_in(entry.extra);
    let dos_time = match local {
        Some(local) => {
            (local.year() as u32 - 1980) << 25
                | local.month() << 21
                | local.day() << 16
                | local.hour() << 11
                | local.minute() << 5
                | local.second() >> 1
        }
        None => {
            modified = modified.or(Some(entry.time * 1000));
            DOS_TIME_BEFORE_1980
        }
    };
    let seconds = [modified, accessed, created].map(|time| time.map(|micros| micros / 1_000_000));
    if seconds.iter().flatten().any(|time| *time > i32::MAX.into()) {
        return Err(Error::new(ErrorKind::Unsupported, "an entry with a time after 2038"));
    }
    Ok((dos_time, seconds.map(|time| time.map(|seconds| seconds as i32))))
}

fn small<T: TryFrom<usize>>(size: usize) -> io::Result<T> {
    T::try_from(size).map_err(|_| too_large())
}

fn too_large() -> Error {
    Error::new(ErrorKind::Unsupported, "a zip file that needs Zip64")
}
