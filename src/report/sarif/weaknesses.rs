//! Ports of `WeaknessCatalog`, `Taxon` and `GUIDCalculator`.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use sha1::{Digest, Sha1};

use super::json::Json;

pub const NAME: &str = "CWE";
const VERSION: &str = "4.10";
const RELEASE_DATE: &str = "2023-01-31";

struct Weakness {
    name: String,
    description: String,
    level: &'static str,
}

pub fn taxonomy_guid() -> String {
    format_guid(&hash(&[], &format!("{NAME}{VERSION}")))
}

pub fn taxon_guid(cwe: u32) -> String {
    let namespace = hash(&[], &format!("{NAME}{VERSION}"));
    format_guid(&hash(&namespace, &cwe.to_string()))
}

/// The taxonomy with those of the numbers that the catalog knows, if there are any.
pub fn taxonomy(numbers: impl Iterator<Item = u32>) -> Option<Json> {
    let catalog = catalog();
    let known = numbers.filter_map(|cwe| Some((cwe.to_string(), (cwe, catalog.get(&cwe)?))));
    // Ordered by the number as text.
    let known: BTreeMap<String, (u32, &Weakness)> = known.collect();
    if known.is_empty() {
        return None;
    }
    let taxa = known.iter().map(|(id, (cwe, weakness))| {
        Json::object([
            ("id", id.as_str().into()),
            ("guid", taxon_guid(*cwe).into()),
            ("shortDescription", Json::message(&weakness.name)),
            ("fullDescription", Json::message(&weakness.description)),
            ("defaultConfiguration", Json::object([("level", weakness.level.into())])),
        ])
    });
    let information = format!("https://cwe.mitre.org/data/published/cwe_v{VERSION}.pdf/");
    let download = format!("https://cwe.mitre.org/data/xml/cwec_v{VERSION}.xml.zip");
    Some(Json::object([
        ("name", NAME.into()),
        ("version", VERSION.into()),
        ("minimumRequiredLocalizedDataSemanticVersion", VERSION.into()),
        ("releaseDateUtc", RELEASE_DATE.into()),
        ("guid", taxonomy_guid().into()),
        ("informationUri", information.into()),
        ("downloadUri", download.into()),
        ("isComprehensive", Json::Bool(true)),
        ("organization", "MITRE".into()),
        ("language", "en".into()),
        ("shortDescription", Json::message("The MITRE Common Weakness Enumeration")),
        ("taxa", Json::Array(taxa.collect())),
    ]))
}

/// The file has one member on each line, and all values are strings.
fn catalog() -> &'static HashMap<u32, Weakness> {
    static CATALOG: OnceLock<HashMap<u32, Weakness>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let members = include_str!("../../../resources/CWE_4.10.json").lines().filter_map(|line| {
            let (name, value) = line.trim().trim_end_matches(',').split_once("\": \"")?;
            Some((name.strip_prefix('"')?, unescape(value.strip_suffix('"')?)))
        });
        let mut found = HashMap::new();
        let mut weakness = HashMap::new();
        for (name, value) in members {
            weakness.insert(name, value);
            if name == "severity" {
                let mut take = |name| weakness.remove(name).unwrap_or_default();
                let level = match take("severity").as_str() {
                    "high" => "error",
                    "medium" => "warning",
                    "low" => "note",
                    _ => "none",
                };
                let number = take("cweid").parse().expect("bundled catalog has numeric ids");
                let entry = Weakness { name: take("name"), description: take("description"), level };
                found.insert(number, entry);
            }
        }
        found
    })
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let digits: String = chars.by_ref().take(4).collect();
                out.extend(u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// A version 5 UUID.
fn hash(namespace: &[u8], name: &str) -> [u8; 16] {
    let digest = Sha1::new().chain_update(namespace).chain_update(name).finalize();
    let mut guid = [0; 16];
    guid.copy_from_slice(&digest[..16]);
    guid[6] = guid[6] & 0x0F | 0x50;
    guid[8] = guid[8] & 0x3F | 0x80;
    guid
}

fn format_guid(guid: &[u8; 16]) -> String {
    let hex: String = guid.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_whole_catalog() {
        let lines = include_str!("../../../resources/CWE_4.10.json").lines();
        let count = lines.filter(|line| line.contains("\"cweid\"")).count();
        assert_eq!(catalog().len(), count);
        assert_eq!(catalog()[&1004].name, "Sensitive Cookie Without 'HttpOnly' Flag");
        assert_eq!(catalog()[&1004].level, "warning");
    }
}
