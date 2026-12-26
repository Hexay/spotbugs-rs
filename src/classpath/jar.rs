use std::fs::File;
use std::io::{BufReader, Cursor, Read, Result, Seek};
use std::path::Path;

use chrono::NaiveDate;
use zip::read::ZipFile;
use zip::result::ZipError;
use zip::ZipArchive;

use crate::java::{local_millis, times_in};

trait Source: Read + Seek {}

impl<T: Read + Seek> Source for T {}

pub struct Jar {
    archive: ZipArchive<Box<dyn Source>>,
}

pub struct ClassEntry {
    pub name: String,
    pub size: u64,
    /// In epoch milliseconds, if it is a valid date.
    pub time: Option<i64>,
    pub extra: Vec<u8>,
    pub comment: String,
}

impl Jar {
    pub fn open(path: &Path) -> Result<Self> {
        Self::new(BufReader::new(File::open(path)?))
    }

    pub fn from_bytes(data: impl AsRef<[u8]> + 'static) -> Result<Self> {
        Self::new(Cursor::new(data))
    }

    fn new(source: impl Read + Seek + 'static) -> Result<Self> {
        let source: Box<dyn Source> = Box::new(source);
        Ok(Self { archive: ZipArchive::new(source)? })
    }

    /// Entry names in central-directory order, which decides application class order.
    pub fn entry_names(&self) -> Vec<String> {
        let names = (0..self.archive.len()).filter_map(|i| self.archive.name_for_index(i));
        names.filter(|name| !name.ends_with('/')).map(str::to_owned).collect()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.archive.index_for_name(name).is_some()
    }

    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let mut entry = match self.archive.by_name(name) {
            Ok(entry) => entry,
            Err(ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data)?;
        Ok(Some(data))
    }

    /// `None` if there is no such entry, or if its time is no valid date.
    pub fn entry_time(&mut self, name: &str) -> Option<i64> {
        let index = self.archive.index_for_name(name)?;
        entry_millis(&self.archive.by_index_raw(index).ok()?)
    }

    /// Of the entries that are no directories, in epoch milliseconds.
    pub fn entry_times(&mut self) -> Result<Vec<i64>> {
        let mut times = Vec::new();
        for i in 0..self.archive.len() {
            let entry = self.archive.by_index_raw(i)?;
            if !entry.is_dir() {
                times.extend(entry_millis(&entry));
            }
        }
        Ok(times)
    }

    pub fn class_entries(&mut self) -> Result<Vec<ClassEntry>> {
        let mut classes = Vec::new();
        for i in 0..self.archive.len() {
            let entry = self.archive.by_index_raw(i)?;
            if entry.name().ends_with(".class") {
                classes.push(ClassEntry {
                    name: entry.name().to_owned(),
                    size: entry.size(),
                    time: entry_millis(&entry),
                    extra: entry.extra_data().unwrap_or_default().to_vec(),
                    comment: entry.comment().to_owned(),
                });
            }
        }
        Ok(classes)
    }
}

/// Port of `ZipEntry.getTime`: the time in an extra field, else the DOS time in the local zone.
fn entry_millis<R: Read>(entry: &ZipFile<'_, R>) -> Option<i64> {
    let [modified, ..] = times_in(entry.extra_data().unwrap_or_default());
    if let Some(micros) = modified {
        return Some(micros / 1000);
    }
    let dos = entry.last_modified()?;
    let local = NaiveDate::from_ymd_opt(dos.year().into(), dos.month().into(), dos.day().into())?
        .and_hms_opt(dos.hour().into(), dos.minute().into(), dos.second().into())?;
    local_millis(local)
}
