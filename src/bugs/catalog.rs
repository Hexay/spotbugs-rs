//! Bug patterns, codes, categories and ranks, read from SpotBugs' own data files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use roxmltree::{Document, Node};

use super::ranker::Ranker;
use crate::java::intern;

const DESCRIPTIONS: &str = include_str!("../../resources/annotation_descriptions.properties");

/// The page that describes all patterns: `BugsUrl` of the core plugin.
pub const BUGS_URL: &str = "https://spotbugs.readthedocs.io/en/latest/bugDescriptions.html";

const UNKNOWN_KIND: &str = "UNKNOWN";

#[derive(Clone)]
pub struct BugPattern {
    pub kind: String,
    pub abbrev: String,
    pub category: String,
    pub cwe: u32,
    pub short_description: String,
    pub long_description: String,
    pub details: String,
    /// Before the priority adjustment.
    pub base_rank: i32,
}

impl BugPattern {
    /// `BugPattern.getType`, which is not the type of the bug if that is unknown.
    pub fn described_kind(&self) -> &str {
        if Catalog::get().has_pattern(&self.kind) { &self.kind } else { UNKNOWN_KIND }
    }
}

pub struct BugCode {
    pub description: String,
    pub cwe: u32,
}

pub struct Catalog {
    patterns: HashMap<String, BugPattern>,
    codes: HashMap<String, BugCode>,
    categories: HashMap<String, String>,
    category_abbreviations: HashMap<String, String>,
    category_details: HashMap<String, String>,
    roles: HashMap<&'static str, &'static str>,
    /// Types that a detector reports which runs by default.
    default_kinds: HashSet<String>,
}

impl Catalog {
    pub fn get() -> &'static Self {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(Self::load)
    }

    /// Panics on an unknown type: detectors only name types from the bundled `findbugs.xml`.
    pub fn pattern(&self, kind: &str) -> &BugPattern {
        self.patterns.get(kind).unwrap_or_else(|| panic!("unknown bug type {kind}"))
    }

    /// For a type from a report: an unknown one has the description of `UNKNOWN`.
    pub fn pattern_of_report(&'static self, kind: &str) -> &'static BugPattern {
        static UNKNOWN: Mutex<BTreeMap<String, &'static BugPattern>> = Mutex::new(BTreeMap::new());
        if let Some(pattern) = self.patterns.get(kind) {
            return pattern;
        }
        let mut unknown = UNKNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        unknown.entry(kind.to_owned()).or_insert_with(|| {
            let pattern = self.pattern(UNKNOWN_KIND).clone();
            Box::leak(Box::new(BugPattern { kind: kind.to_owned(), ..pattern }))
        })
    }

    pub fn code(&self, abbrev: &str) -> Option<&BugCode> {
        self.codes.get(abbrev)
    }

    pub fn category_description(&self, category: &str) -> Option<&str> {
        self.categories.get(category).map(String::as_str)
    }

    /// Each with its abbreviation.
    pub fn categories(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.categories.keys().map(|name| (name.as_str(), self.category_abbreviation(name)))
    }

    /// `DetectorFactoryCollection.isDisabledByDefault`, for a type or an abbreviation.
    pub fn is_disabled_by_default(&self, kind_or_abbrev: &str) -> bool {
        if self.patterns.contains_key(kind_or_abbrev) {
            return !self.default_kinds.contains(kind_or_abbrev);
        }
        let mut reported = self.default_kinds.iter().filter_map(|kind| self.patterns.get(kind));
        self.codes.contains_key(kind_or_abbrev)
            && !reported.any(|pattern| pattern.abbrev == kind_or_abbrev)
    }

    pub fn category_abbreviation(&self, category: &str) -> Option<&str> {
        self.category_abbreviations.get(category).map(String::as_str)
    }

    pub fn category_details(&self, category: &str) -> Option<&str> {
        self.category_details.get(category).map(String::as_str)
    }

    pub fn has_pattern(&self, kind: &str) -> bool {
        self.patterns.contains_key(kind)
    }

    /// The message format for an annotation role such as `METHOD_DEFAULT`.
    pub fn role_format(&self, role: &'static str) -> &'static str {
        self.roles.get(role).copied().unwrap_or_else(|| intern(&format!("{role} {{0}}")))
    }

    fn load() -> Self {
        let plugin = parse(include_str!("../../resources/findbugs.xml"));
        let messages = parse(include_str!("../../resources/messages.xml"));
        let ranker = Ranker::new(include_str!("../../resources/bugrank.txt"));
        let texts = keyed(&messages, "BugPattern", "type");
        let patterns = keyed(&plugin, "BugPattern", "type").into_iter().map(|(kind, node)| {
            let text = texts[kind];
            let abbrev = node.attribute("abbrev").unwrap_or_default().to_owned();
            let category = node.attribute("category").unwrap_or_default().to_owned();
            let pattern = BugPattern {
                base_rank: ranker.rank(kind, &abbrev, &category),
                kind: kind.to_owned(),
                abbrev,
                category,
                cwe: cwe(&node),
                short_description: child_text(&text, "ShortDescription"),
                long_description: child_text(&text, "LongDescription"),
                details: child_text(&text, "Details"),
            };
            (kind.to_owned(), pattern)
        });
        let plugin_codes = keyed(&plugin, "BugCode", "abbrev");
        let codes = keyed(&messages, "BugCode", "abbrev").into_iter().map(|(abbrev, node)| {
            let cwe = plugin_codes.get(abbrev).map_or(0, cwe);
            (abbrev.to_owned(), BugCode { description: all_text(&node), cwe })
        });
        let categories = keyed(&messages, "BugCategory", "category");
        let detectors = plugin.descendants().filter(|node| node.has_tag_name("Detector"));
        let enabled = detectors.filter(|node| node.attribute("disabled") != Some("true"));
        let reports = enabled.filter_map(|node| node.attribute("reports"));
        Self {
            default_kinds: reports.flat_map(|kinds| kinds.split(',')).map(str::to_owned).collect(),
            patterns: patterns.collect(),
            codes: codes.collect(),
            categories: texts_of(&categories, "Description"),
            category_abbreviations: texts_of(&categories, "Abbreviation"),
            category_details: texts_of(&categories, "Details"),
            roles: DESCRIPTIONS.lines().filter_map(parse_property).collect(),
        }
    }
}

fn parse(xml: &'static str) -> Document<'static> {
    Document::parse(xml).expect("bundled resource is valid XML")
}

/// Root children named `tag`, by attribute. The first definition wins, as in PluginLoader.
fn keyed<'a>(
    document: &'a Document,
    tag: &'static str,
    key: &str,
) -> HashMap<&'a str, Node<'a, 'a>> {
    let mut found = HashMap::new();
    for node in document.root_element().children().filter(|n| n.has_tag_name(tag)) {
        if let Some(name) = node.attribute(key) {
            found.entry(name).or_insert(node);
        }
    }
    found
}

fn texts_of(nodes: &HashMap<&str, Node>, child: &str) -> HashMap<String, String> {
    nodes.iter().map(|(name, node)| ((*name).to_owned(), child_text(node, child))).collect()
}

fn cwe(node: &Node) -> u32 {
    node.attribute("cweid").and_then(|id| id.parse().ok()).unwrap_or(0)
}

fn child_text(node: &Node, name: &str) -> String {
    node.children().find(|n| n.has_tag_name(name)).map(|n| all_text(&n)).unwrap_or_default()
}

fn all_text(node: &Node) -> String {
    node.children().filter(Node::is_text).filter_map(|n| n.text()).collect()
}

/// Whitespace after the value is kept, as in `java.util.Properties`.
fn parse_property(line: &'static str) -> Option<(&'static str, &'static str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::Catalog;

    #[test]
    fn loads_bundled_data() {
        let catalog = Catalog::get();
        let pattern = catalog.pattern("FL_MATH_USING_FLOAT_PRECISION");
        assert_eq!((pattern.base_rank, pattern.cwe), (5, 1339));
        assert!(pattern.details.starts_with("\n\n<p>") && pattern.details.ends_with("\n\n    "));
        assert_eq!(catalog.role_format("CLASS_DEFAULT"), "In class {0}");
        assert_eq!(catalog.role_format("TYPE_CLOSEIT"), "Need to close {0} ");
        assert_eq!(catalog.category_description("CORRECTNESS"), Some("Correctness"));
        assert!(catalog.is_disabled_by_default("VR_UNRESOLVABLE_REFERENCE"));
        assert!(!catalog.is_disabled_by_default("NP"));
        assert!(!catalog.is_disabled_by_default("no such code"));
    }
}
