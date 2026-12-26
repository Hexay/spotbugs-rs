//! Port of `ClassPathBuilder`: finds all code bases, in the order in which they are searched.

use std::collections::{HashSet, VecDeque};
use std::io::Result;
use std::path::{Path, PathBuf};

use super::code_base::{CodeBase, Content};
use super::manifest::class_path_entries;
use super::{JImage, Jar};
use crate::project::canonical_path;

pub const JSR305: &[u8] = include_bytes!("../../resources/jsr305-3.0.2.jar");
const ARCHIVE_EXTENSIONS: [&str; 5] = [".jar", ".zip", ".war", ".ear", ".sar"];

enum Locator {
    File(String),
    /// An archive in the code base with this index.
    Nested(usize, String),
}

struct Item {
    locator: Locator,
    is_app: bool,
    is_specified: bool,
}

pub struct FoundCodeBase {
    pub code_base: CodeBase,
    pub is_app: bool,
    /// Empty if it was not scanned.
    pub entries: Vec<String>,
}

pub struct ClassPathBuilder<'a> {
    pub scan_nested: bool,
    /// Called after each code base that the user named.
    pub on_archive: &'a mut dyn FnMut(),
    /// Called for each class file of the application with the code base and the name in it.
    pub on_class: &'a mut dyn FnMut(&mut FoundCodeBase, &str) -> Result<()>,
    /// Called for what is named as an archive but is none.
    pub on_unreadable: &'a mut dyn FnMut(String),
}

impl ClassPathBuilder<'_> {
    pub fn build(
        &mut self,
        app: &[String],
        aux: &[String],
        java_home: &Path,
    ) -> Result<Vec<FoundCodeBase>> {
        let mut seen = HashSet::new();
        let app = app.iter().map(|path| (path, true));
        let mut work = VecDeque::new();
        for (path, is_app) in app.chain(aux.iter().map(|path| (path, false))) {
            if seen.insert(path) {
                let locator = Locator::File(canonical_path(Path::new(path)));
                add_item(&mut work, Item { locator, is_app, is_specified: true });
            }
        }
        let mut found = Vec::new();
        self.process(work, java_home, &mut found)?;
        if !found.iter().any(|found| found.code_base.contains("java/lang/Object.class")) {
            let image = JImage::open(&java_home.join("lib/modules"))?;
            let jar: PathBuf = java_home.join("lib/jrt-fs.jar").components().collect();
            let name = format!("JrtfsCodeBase [file={}]", jar.display());
            found.push(shipped(&name, Content::System(image)));
        }
        // The original adds it to the class path or else finds single classes of it by itself.
        found.push(shipped("",Content::Archive(Jar::from_bytes(JSR305)?.into())));
        Ok(found)
    }

    fn process(
        &mut self,
        mut work: VecDeque<Item>,
        java_home: &Path,
        found: &mut Vec<FoundCodeBase>,
    ) -> Result<()> {
        while let Some(item) = work.pop_front() {
            let name = match &item.locator {
                Locator::File(path) => format!("filesystem:{path}"),
                Locator::Nested(parent, name) => {
                    format!("nested:[{}]{name}", found[*parent].code_base.locator)
                }
            };
            if found.iter().any(|known| known.code_base.locator == name) {
                continue;
            }
            let code_base = match &item.locator {
                Locator::File(path) if path.ends_with(".java") => continue,
                Locator::File(path) => Some(CodeBase::open(path, java_home)?),
                Locator::Nested(parent, entry) => {
                    let data = found[*parent].code_base.read(entry)?;
                    let nested = data.map(|data| CodeBase::open_nested(name.clone(), data));
                    if item.is_app && matches!(nested, Some(None)) {
                        (self.on_unreadable)(name);
                    }
                    nested.flatten()
                }
            };
            if let Some(code_base) = code_base {
                let index = found.len();
                found.push(FoundCodeBase { code_base, is_app: item.is_app, entries: Vec::new() });
                if item.is_app || item.is_specified {
                    self.scan(index, &mut work, found)?;
                }
                add_manifest_items(&item.locator, &found[index].code_base, &mut work)?;
            }
            if item.is_specified {
                (self.on_archive)();
            }
        }
        Ok(())
    }

    fn scan(
        &mut self,
        index: usize,
        work: &mut VecDeque<Item>,
        found: &mut [FoundCodeBase],
    ) -> Result<()> {
        let found = &mut found[index];
        let is_app = found.is_app;
        if let Content::SingleFile { path, .. } = &found.code_base.content {
            let name = path.display().to_string();
            return (self.on_class)(found, &name);
        }
        found.entries = found.code_base.entries();
        let has_archives = is_app || matches!(found.code_base.content, Content::Directory(_));
        for entry in found.entries.clone() {
            if is_app && is_class(&entry) {
                (self.on_class)(found, &entry)?;
            }
            if self.scan_nested && has_archives && is_archive(&entry) {
                let locator = Locator::Nested(index, entry);
                add_item(work, Item { locator, is_app, is_specified: false });
            }
        }
        Ok(())
    }
}

/// Applications come before all others.
fn add_item(work: &mut VecDeque<Item>, item: Item) {
    let place = work.iter().position(|other| !other.is_app).filter(|_| item.is_app);
    work.insert(place.unwrap_or(work.len()), item);
}

fn add_manifest_items(
    locator: &Locator,
    code_base: &CodeBase,
    work: &mut VecDeque<Item>,
) -> Result<()> {
    let manifest = code_base.read("META-INF/MANIFEST.MF")?;
    for entry in class_path_entries(&manifest.unwrap_or_default()) {
        let locator = match locator {
            Locator::File(path) => {
                let path = Path::new(path);
                let base = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
                // `new File(base, entry)` treats an absolute entry as relative, too.
                let file = format!("{}/{entry}", base.display());
                Locator::File(canonical_path(Path::new(&file)))
            }
            Locator::Nested(parent, _) => Locator::Nested(*parent, entry),
        };
        add_item(work, Item { locator, is_app: false, is_specified: false });
    }
    Ok(())
}

fn shipped(name: &str, content: Content) -> FoundCodeBase {
    let (locator, name) = (format!("shipped:{name}"), name.to_owned());
    let code_base = CodeBase { locator, name, content, file_time: None, is_nested: false };
    FoundCodeBase { code_base, is_app: false, entries: Vec::new() }
}

/// `DescriptorFactory.isClassResource`
pub fn is_class(resource: &str) -> bool {
    resource.ends_with(".class") && resource != "module-info.class"
}

fn is_archive(resource: &str) -> bool {
    let extension = resource.rfind('.').map(|i| resource[i..].to_ascii_lowercase());
    extension.is_some_and(|extension| ARCHIVE_EXTENSIONS.contains(&extension.as_str()))
}
