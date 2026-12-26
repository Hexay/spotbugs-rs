//! Ports of `UserPreferences` and of what the command line needs from `ProjectFilterSettings`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};

use crate::bugs::{
    DetectorInfo, Plugin, EXP_PRIORITY, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::dataflow::Effort;
use crate::java::read_properties;

const DEFAULT_MIN_RANK: i32 = 15;

/// Files in the order in which they are read, and whether they are used.
pub type FilterFiles = BTreeMap<String, bool>;

pub struct Preferences {
    /// By short name; others are as the plugin says.
    enablement: HashMap<String, bool>,
    pub min_priority: i32,
    pub min_rank: i32,
    effort: String,
    /// Off if a file does not mention it.
    pub merges_similar: bool,
    pub include_files: FilterFiles,
    pub exclude_files: FilterFiles,
    pub baseline_files: FilterFiles,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enablement: HashMap::new(),
            min_priority: NORMAL_PRIORITY,
            min_rank: DEFAULT_MIN_RANK,
            effort: "default".to_owned(),
            merges_similar: false,
            include_files: FilterFiles::new(),
            exclude_files: FilterFiles::new(),
            baseline_files: FilterFiles::new(),
        }
    }
}

impl Preferences {
    /// The error is the message of an `IllegalArgumentException`.
    pub fn read(data: &[u8]) -> Result<Self, String> {
        let mut preferences = Self::default();
        let properties = read_properties(data)?;
        if properties.is_empty() {
            return Ok(preferences);
        }
        let without_prefix = |key: &str| {
            key.replace("/instance/edu.umd.cs.findbugs.plugin.eclipse/", "")
                .replace("/instance/com.github.spotbugs.plugin.eclipse/", "")
        };
        let properties: HashMap<String, String> =
            properties.into_iter().map(|(key, value)| (without_prefix(&key), value)).collect();
        for (key, value) in &properties {
            if key.starts_with("detector") && !key.starts_with("detector_") {
                if let Some((name, is_enabled)) = value.split_once('|') {
                    preferences.enablement.insert(name.to_owned(), parse_bool(is_enabled));
                }
            }
        }
        let threshold = || properties.get("detector_threshold")?.parse().ok();
        if let Some(settings) = properties.get("filter_settings") {
            preferences.read_filter_settings(settings)?;
        } else if let Some(priority @ HIGH_PRIORITY..=EXP_PRIORITY) = threshold() {
            preferences.min_priority = priority;
        }
        if let Some(effort) = properties.get("effort") {
            effort.clone_into(&mut preferences.effort);
        }
        preferences.include_files = numbered_files(&properties, "includefilter");
        preferences.exclude_files = numbered_files(&properties, "excludefilter");
        preferences.baseline_files = numbered_files(&properties, "excludebugs");
        preferences.merges_similar =
            properties.get("mergeSimilarWarnings").is_some_and(|value| parse_bool(value));
        Ok(preferences)
    }

    /// `ProjectFilterSettings.fromEncodedString`. The categories have no effect without a window.
    fn read_filter_settings(&mut self, settings: &str) -> Result<(), String> {
        let mut parts = settings.split('|');
        self.min_priority = match parts.next() {
            Some("High") => HIGH_PRIORITY,
            Some("Low") => LOW_PRIORITY,
            Some("Experimental") => EXP_PRIORITY,
            _ => NORMAL_PRIORITY,
        };
        if let Some(rank) = parts.nth(2).filter(|rank| !rank.is_empty()) {
            self.min_rank = parse_int(rank)?;
        }
        Ok(())
    }

    pub fn enable_only(&mut self) {
        let detectors = Plugin::core().detectors.iter();
        self.enablement = detectors.map(|detector| (detector.name.to_owned(), false)).collect();
    }

    pub fn enable(&mut self, name: &str, is_enabled: bool) {
        self.enablement.insert(name.to_owned(), is_enabled);
    }

    pub fn is_enabled(&self, detector: &DetectorInfo) -> bool {
        self.enablement.get(detector.name).copied().unwrap_or(detector.is_enabled)
    }

    pub fn effort(&self) -> Effort {
        match self.effort.as_str() {
            "default" => Effort::Default,
            "min" => Effort::Min,
            _ => Effort::Max,
        }
    }

    /// Looks for relative files beside the file with the preferences, then in the parent directory.
    pub fn resolve_files(&mut self, preferences_file: &str) {
        let parent = Path::new(preferences_file).parent().filter(|dir| dir.is_dir());
        let Some(base) = parent.filter(|dir| !dir.as_os_str().is_empty()) else { return };
        for files in [&mut self.exclude_files, &mut self.include_files, &mut self.baseline_files] {
            let resolved = std::mem::take(files).into_iter();
            *files = resolved.map(|(name, is_used)| (resolve(name, base), is_used)).collect();
        }
    }
}

fn resolve(name: String, base: &Path) -> String {
    if Path::new(&name).is_absolute() {
        return name;
    }
    let parent = base.parent().filter(|parent| !parent.as_os_str().is_empty());
    let candidates = [Some(base), parent];
    let mut paths = candidates.into_iter().flatten().map(|dir| normalize(&dir.join(&name)));
    paths.find(|path| path.exists()).map_or(name, |path| path.display().to_string())
}

/// `Path.normalize`
pub fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if normal.file_name().is_some() => {
                normal.pop();
            }
            _ => normal.push(component),
        }
    }
    normal
}

/// `key0`, `key1` and so on, up to the first gap.
fn numbered_files(properties: &HashMap<String, String>, key: &str) -> FilterFiles {
    let values = (0..).map_while(|number| properties.get(&format!("{key}{number}")));
    values
        .map(|value| match value.split_once('|') {
            Some((name, is_used)) => (name.to_owned(), parse_bool(is_used)),
            None => (value.to_owned(), true),
        })
        .collect()
}

/// `Boolean.parseBoolean`
pub fn parse_bool(text: &str) -> bool {
    text.eq_ignore_ascii_case("true")
}

/// `Integer.parseInt`, with the message of its exception.
pub fn parse_int(text: &str) -> Result<i32, String> {
    text.parse().map_err(|_| format!("For input string: \"{text}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_preferences() {
        let text = b"detectorFindFloatMath=FindFloatMath|true\neffort=min\n\
            filter_settings=Low|STYLE|false|18\nexcludefilter0=a.xml|false\nexcludefilter2=b.xml";
        let read = Preferences::read(text).unwrap();
        assert_eq!((read.min_priority, read.min_rank), (LOW_PRIORITY, 18));
        assert_eq!(read.effort(), Effort::Min);
        assert_eq!(read.exclude_files, FilterFiles::from([("a.xml".to_owned(), false)]));
        assert!(!read.merges_similar);
        assert!(read.is_enabled(Plugin::core().detector("FindFloatMath").unwrap()));
        assert!(Preferences::read(b"filter_settings=Low|A|false|x").is_err());
    }
}
