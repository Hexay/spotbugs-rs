//! Port of `BugInstance.writeXML` and the pattern descriptions in `SortedBugCollection`.

use super::xml_annotations::{write_annotation, write_synthetic_line};
use super::XmlOutput;
use crate::bugs::{
    has_abridged_messages, BugAnnotation, BugCollection, BugInstance, Catalog, History, Occurrence,
};
use crate::java::JavaHashMap;

/// The hidden bugs count for the occurrence numbers of the others.
pub fn write_bugs(
    xml: &mut XmlOutput,
    bugs: &BugCollection,
    messages: bool,
    is_hidden: impl Fn(&BugInstance) -> bool,
) {
    for (bug, occurrence) in bugs.iter().zip(bugs.occurrences()) {
        if !is_hidden(bug) {
            write_bug(xml, bug, &occurrence, messages);
        }
    }
}

fn write_bug(xml: &mut XmlOutput, bug: &BugInstance, occurrence: &Occurrence, messages: bool) {
    xml.start_tag("BugInstance");
    xml.attribute("type", &bug.pattern.kind);
    xml.attribute("priority", bug.priority);
    xml.attribute("rank", bug.rank());
    xml.attribute("abbrev", &bug.pattern.abbrev);
    xml.attribute("category", &bug.pattern.category);
    if messages {
        xml.attribute("instanceHash", bug.instance_hash());
        xml.attribute("instanceOccurrenceNum", occurrence.number);
        xml.attribute("instanceOccurrenceMax", occurrence.max);
        write_cwe(xml, bug.cwe());
    } else if let Some(hash) = bug.old_hash.as_ref().filter(|_| !bug.is_hash_consistent()) {
        xml.attribute("oldInstanceHash", hash);
    }
    write_history(xml, &bug.history);
    xml.stop_tag();
    if messages {
        xml.text_element("ShortMessage", &bug.pattern.short_description);
        let is_abridged = has_abridged_messages();
        let message = if is_abridged { bug.abridged_message() } else { bug.message() };
        xml.text_element("LongMessage", &message);
    }
    for annotation in &bug.annotations {
        write_annotation(xml, bug, annotation, messages);
    }
    let has_line = bug.annotations.iter().any(|a| matches!(a, BugAnnotation::SourceLine(_)));
    if messages && !has_line {
        write_synthetic_line(xml, bug.primary_source_line());
    }
    for (name, value) in &bug.properties {
        xml.start_tag("Property");
        xml.attribute("name", name);
        xml.attribute("value", value);
        xml.stop_empty_tag();
    }
    xml.close_tag("BugInstance");
}

fn write_history(xml: &mut XmlOutput, history: &History) {
    if history.first > 0 {
        xml.attribute("first", history.first);
    }
    if history.last >= 0 {
        xml.attribute("last", history.last);
    }
    if history.is_introduced_by_change {
        xml.attribute("introducedByChange", "true");
    }
    if history.is_removed_by_change {
        xml.attribute("removedByChange", "true");
    }
}

fn write_cwe(xml: &mut XmlOutput, cwe: u32) {
    if cwe != 0 {
        xml.attribute("cweid", cwe);
    }
}

/// Categories, patterns and codes of the reported bugs, each in `HashSet<String>` order.
pub fn write_descriptions(xml: &mut XmlOutput, bugs: &BugCollection) {
    let catalog = Catalog::get();
    for category in hash_ordered(bugs, |bug| &bug.pattern.category).keys() {
        let Some(description) = catalog.category_description(category) else { continue };
        xml.start_tag("BugCategory");
        xml.attribute("category", category);
        xml.stop_tag();
        xml.text_element("Description", description);
        xml.close_tag("BugCategory");
    }
    for kind in hash_ordered(bugs, |bug| bug.pattern.described_kind()).keys() {
        let pattern = catalog.pattern(kind);
        xml.start_tag("BugPattern");
        xml.attribute("type", kind);
        xml.attribute("abbrev", &pattern.abbrev);
        xml.attribute("category", &pattern.category);
        write_cwe(xml, pattern.cwe);
        xml.stop_tag();
        xml.text_element("ShortDescription", &pattern.short_description);
        xml.cdata_element("Details", &pattern.details);
        xml.close_tag("BugPattern");
    }
    for abbrev in hash_ordered(bugs, |bug| &bug.pattern.abbrev).keys() {
        let Some(code) = catalog.code(abbrev) else { continue };
        xml.start_tag("BugCode");
        xml.attribute("abbrev", abbrev);
        write_cwe(xml, code.cwe);
        xml.stop_tag();
        xml.text_element("Description", &code.description);
        xml.close_tag("BugCode");
    }
}

fn hash_ordered(
    bugs: &BugCollection,
    select: impl Fn(&BugInstance) -> &str,
) -> JavaHashMap<String, ()> {
    let mut set = JavaHashMap::new();
    bugs.iter().for_each(|bug| {
        set.insert(select(bug).to_owned(), ());
    });
    set
}
