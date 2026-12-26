//! Ports of `sarif/Rule`, `sarif/Placeholder` and `sarif/MessageFormat`.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::json::Json;
use super::weaknesses;
use crate::bugs::{BugInstance, BugPattern, BUGS_URL};

/// See tools/PlainDescriptions.java.
const PLAIN_DESCRIPTIONS: &str = include_str!("../../../resources/plain_descriptions.txt");

pub struct Rule {
    pub pattern: &'static BugPattern,
    /// The message with its placeholders numbered.
    text: String,
    /// The placeholders as the pattern has them.
    placeholders: Vec<&'static str>,
}

impl Rule {
    pub fn new(pattern: &'static BugPattern) -> Self {
        let mut text = String::new();
        let mut placeholders = Vec::new();
        let mut rest = pattern.long_description.as_str();
        while let Some((before, tail)) = rest.split_once('{') {
            let (field, tail) = tail.split_once('}').expect("bundled message has matching braces");
            text.push_str(&format!("{before}{{{}}}", placeholders.len()));
            placeholders.push(field);
            rest = tail;
        }
        text.push_str(rest);
        Self { pattern, text, placeholders }
    }

    pub fn arguments(&self, bug: &BugInstance) -> Vec<Json> {
        let format = |field: &&str| {
            let (index, key) = field.split_once('.').unwrap_or((*field, ""));
            let index: usize = index.parse().expect("bundled message has a numeric field");
            let count = bug.annotations.len();
            let text = match bug.annotations.get(index) {
                Some(part) => part.format(key, bug.primary_class()).unwrap_or_default(),
                None => format!("?>?{index}/{count}???"),
            };
            Json::Text(text)
        };
        self.placeholders.iter().map(format).collect()
    }

    pub fn to_json(&self) -> Json {
        let pattern = self.pattern;
        let kind = pattern.kind.as_str();
        let text = Json::message(&with_period(&self.text));
        let tags = [&pattern.category].into_iter().filter(|category| !category.is_empty());
        let tags: Vec<Json> = tags.map(|category| category.as_str().into()).collect();
        let properties = (!tags.is_empty()).then(|| Json::object([("tags", Json::Array(tags))]));
        let relationships = if pattern.cwe > 0 { vec![relationship(pattern.cwe)] } else { vec![] };
        Json::object([
            ("id", kind.into()),
            ("shortDescription", Json::message(&with_period(&pattern.short_description))),
            ("fullDescription", Json::message(&plain_description(kind))),
            ("messageStrings", Json::object([("default", text)])),
            ("helpUri", format!("{BUGS_URL}#{kind}").into()),
        ])
        .with("properties", properties)
        .with_items("relationships", relationships)
    }
}

fn with_period(text: &str) -> String {
    let end = if text.ends_with('.') { "" } else { "." };
    format!("{text}{end}")
}

fn relationship(cwe: u32) -> Json {
    let component = Json::object([
        ("name", weaknesses::NAME.into()),
        ("guid", weaknesses::taxonomy_guid().into()),
    ]);
    let target = Json::object([
        ("id", cwe.to_string().into()),
        ("guid", weaknesses::taxon_guid(cwe).into()),
        ("toolComponent", component),
    ]);
    Json::object([("target", target), ("kinds", Json::Array(vec!["superset".into()]))])
}

fn plain_description(kind: &str) -> String {
    static TEXTS: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let texts = TEXTS
        .get_or_init(|| PLAIN_DESCRIPTIONS.lines().filter_map(|l| l.split_once('\t')).collect());
    match texts.get(kind).copied().unwrap_or_default() {
        "" => "No detailed description available for this bug pattern.".to_owned(),
        text => unescape(text),
    }
}

fn unescape(text: &str) -> String {
    let parts = text.split("\\\\").map(|part| part.replace("\\n", "\n").replace("\\r", "\r"));
    parts.collect::<Vec<_>>().join("\\")
}
