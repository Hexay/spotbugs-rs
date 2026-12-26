//! Port of `SourceLineAnnotation.generateRelativeSource`: paths below the common source directory.

use std::path::Path;

use crate::bugs::SourceLine;
use crate::project::{canonical_path, SourceFinder};

pub struct RelativeSources<'a> {
    base: String,
    sources: &'a SourceFinder,
}

impl<'a> RelativeSources<'a> {
    /// `None` if the names of the source directories do not start with a common directory.
    pub fn new(source_dirs: &[String], sources: &'a SourceFinder) -> Option<Self> {
        let (first, others) = source_dirs.split_first()?;
        let mut base = first.as_str();
        for dir in others {
            let pairs = base.char_indices().zip(dir.chars());
            let end = pairs.take_while(|((_, a), b)| a == b).last();
            base = &base[..end.map_or(0, |((i, c), _)| i + c.len_utf8())];
        }
        if base.find("/./").is_some_and(|i| i > 0) {
            base = &base[..base.find("/.")?];
        }
        let base = Path::new(base);
        base.is_dir().then(|| Self { base: canonical_path(base), sources })
    }

    pub fn path_of(&self, line: &SourceLine) -> Option<String> {
        let path = canonical_path(Path::new(&self.sources.find(line)?));
        let rest = path.strip_prefix(&self.base)?;
        let mut rest = rest.chars();
        rest.next()?;
        Some(rest.as_str().to_owned())
    }
}
