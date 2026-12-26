//! Port of the parts of `SAXBugCollectionHandler` that read a bug from a report.

use std::cell::Cell;
use std::fmt;

use roxmltree::Node;

use super::{
    BugAnnotation, BugInstance, Catalog, ClassAnnotation, FieldAnnotation, History, IntAnnotation,
    LocalVariableAnnotation, MethodAnnotation, SourceLine, StringAnnotation, TypeAnnotation,
};
use crate::java::{intern, unescape_xml};

/// What the original throws for a report that is well-formed but wrong.
#[derive(Debug, PartialEq, Eq)]
pub enum Malformed {
    /// A `SAXException`.
    Content(String),
    /// A runtime exception with its class.
    Unchecked(&'static str, String),
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Content(message) => f.write_str(message),
            Self::Unchecked(class, message) => write!(f, "{class}: {message}"),
        }
    }
}

type Result<T> = std::result::Result<T, Malformed>;

/// Their content is ignored too.
pub const DISCARDED: [&str; 3] = ["Message", "ShortMessage", "LongMessage"];

/// Reads a `BugInstance` element.
pub fn read_bug(node: Node) -> Result<BugInstance> {
    let kind = required(node, "type")?;
    let priority = required(node, "priority")?;
    let priority = priority.parse().map_err(|_| {
        Malformed::Content(format!("BugInstance with invalid priority value \"{priority}\""))
    })?;
    let mut bug = BugInstance::with_pattern(Catalog::get().pattern_of_report(&kind), priority);
    bug.history = read_history(node)?;
    let hash = node.attribute("instanceHash").or_else(|| node.attribute("oldInstanceHash"));
    bug.old_hash = hash.map(str::to_owned);
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "UserAnnotation" => {}
            name if DISCARDED.contains(&name) => {}
            "Property" => {
                let name = required(child, "name")?;
                bug.properties.insert(intern(&name), required(child, "value")?);
            }
            _ => bug.annotations.extend(read_annotation(child)?),
        }
    }
    Ok(bug)
}

fn read_history(node: Node) -> Result<History> {
    let version = |name, default| match node.attribute(name) {
        Some(text) => parse_number(text),
        None => Ok(default),
    };
    let is_true = |name| node.attribute(name).is_some_and(parse_boolean);
    let history = History {
        first: version("first", 0)?,
        last: version("last", History::NEVER)?,
        is_introduced_by_change: is_true("introducedByChange"),
        is_removed_by_change: is_true("removedByChange"),
    };
    if history.is_impossible() {
        let message = format!("{}..{}", history.first, history.last);
        return Err(Malformed::Unchecked("java.lang.IllegalArgumentException", message));
    }
    if history.is_dead() && history.first > history.last {
        return Err(Malformed::Unchecked("java.lang.IllegalStateException", "huh".to_owned()));
    }
    Ok(history)
}

/// `None` for a source line that the report only shows because the bug has none.
fn read_annotation(node: Node) -> Result<Option<BugAnnotation>> {
    let class_name = || class_name(node);
    let is_static = || node.attribute("isStatic").is_some_and(parse_boolean);
    let role = |default| node.attribute("role").map_or(default, intern);
    Ok(Some(match node.tag_name().name() {
        "Class" => {
            let class_name = class_name()?;
            BugAnnotation::Class(ClassAnnotation {
                role: role(ClassAnnotation::DEFAULT_ROLE),
                java_annotations: java_annotations(node),
                source_lines: member_lines(node, &class_name)?,
                class_name,
            })
        }
        "Method" => BugAnnotation::Method(MethodAnnotation {
            class_name: class_name()?,
            name: required(node, "name")?,
            signature: required(node, "signature")?.replace('.', "/"),
            is_static: is_static(),
            role: role(MethodAnnotation::DEFAULT_ROLE),
            java_annotations: java_annotations(node),
            source_lines: nested_line(node)?,
        }),
        "Field" => {
            let class_name = class_name()?;
            let name = required(node, "name")?;
            let signature = required(node, "signature")?.replace('.', "/");
            required(node, "isStatic")?;
            BugAnnotation::Field(FieldAnnotation {
                name,
                signature,
                source_signature: node.attribute("sourceSignature").map(str::to_owned),
                is_static: is_static(),
                role: role(FieldAnnotation::DEFAULT_ROLE),
                java_annotations: java_annotations(node),
                source_lines: member_lines(node, &class_name)?,
                class_name,
            })
        }
        "Type" => BugAnnotation::Type(TypeAnnotation {
            descriptor: required(node, "descriptor")?,
            role: role(TypeAnnotation::DEFAULT_ROLE),
            type_parameters: node.attribute("typeParameters").map(unescape_xml),
            source_lines: nested_line(node)?,
        }),
        "LocalVariable" => {
            let invalid = "Invalid integer value in attribute of LocalVariable element";
            let name = required(node, "name")?;
            let known = Some(name.as_str()).filter(|name| *name != "?");
            let register = integer(node, "register", invalid)?;
            let pc = integer(node, "pc", invalid)?;
            let variable = LocalVariableAnnotation::new(known, register, pc);
            BugAnnotation::LocalVariable(LocalVariableAnnotation { role: role(variable.role), ..variable })
        }
        "String" => BugAnnotation::String(StringAnnotation {
            value: unescape_xml(&required(node, "value")?),
            role: role(StringAnnotation::DEFAULT_ROLE),
        }),
        "Int" => BugAnnotation::Int(IntAnnotation {
            value: integer(node, "value", "Bad integer value in Int")?,
            role: role(IntAnnotation::DEFAULT_ROLE),
        }),
        "SourceLine" => {
            let line = read_line(node)?;
            if node.attribute("synthetic") == Some("true") {
                return Ok(None);
            }
            BugAnnotation::SourceLine(SourceLine { role: role(SourceLine::DEFAULT_ROLE), ..line })
        }
        other => return Err(Malformed::Content(format!("Unknown bug annotation named {other}"))),
    }))
}

fn class_name(node: Node) -> Result<String> {
    let name = required(node, "classname")?;
    if name.is_empty() {
        let message = "Empty classname not allowed".to_owned();
        return Err(Malformed::Unchecked("java.lang.IllegalArgumentException", message));
    }
    Ok(name.replace('/', "."))
}

/// `String.split` drops empty names at the end.
fn java_annotations(node: Node) -> Vec<String> {
    let Some(names) = node.attribute("classAnnotationNames") else { return Vec::new() };
    if names.is_empty() {
        return vec![String::new()];
    }
    let names = names.trim_end_matches(',');
    if names.is_empty() { Vec::new() } else { names.split(',').map(str::to_owned).collect() }
}

fn member_lines(node: Node, class_name: &str) -> Result<SourceLine> {
    Ok(nested_line(node)?.unwrap_or_else(|| SourceLine::unknown(class_name.to_owned(), None)))
}

fn nested_line(node: Node) -> Result<Option<SourceLine>> {
    let mut found = None;
    for line in node.children().filter(|child| child.has_tag_name("SourceLine")) {
        found = Some(read_line(line)?);
    }
    Ok(found)
}

fn read_line(node: Node) -> Result<SourceLine> {
    let class_name = required(node, "classname")?;
    let number = |name| match node.attribute(name) {
        Some(_) => integer(node, name, "Bad integer value in SourceLine element"),
        None => Ok(-1),
    };
    let line = SourceLine::unknown(class_name, node.attribute("sourcefile"));
    let is_synthetic = node.attribute("synthetic") == Some("true");
    Ok(SourceLine {
        is_synthetic: Cell::new(is_synthetic),
        lines: (number("start")?, number("end")?),
        bytecode: (number("startBytecode")?, number("endBytecode")?),
        ..line
    })
}

/// `getRequiredAttribute`
pub fn required(node: Node, name: &str) -> Result<String> {
    let element = node.tag_name().name();
    let value = node.attribute(name).map(unescape_xml);
    value.ok_or_else(|| Malformed::Content(format!("{element} element missing {name} attribute")))
}

fn integer(node: Node, name: &str, error: &str) -> Result<i32> {
    required(node, name)?.parse().map_err(|_| Malformed::Content(error.to_owned()))
}

/// Where the original does not catch the `NumberFormatException`.
pub fn parse_number<T: std::str::FromStr>(text: &str) -> Result<T> {
    text.parse().map_err(|_| {
        let message = format!("For input string: \"{text}\"");
        Malformed::Unchecked("java.lang.NumberFormatException", message)
    })
}

/// `Boolean.parseBoolean`
pub fn parse_boolean(text: &str) -> bool {
    text.eq_ignore_ascii_case("true")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(attributes: &str, content: &str) -> Result<BugInstance> {
        let xml = format!("<BugInstance {attributes}>{content}</BugInstance>");
        read_bug(roxmltree::Document::parse(&xml).unwrap().root_element())
    }

    #[test]
    fn reads_history_and_unknown_types() {
        let bug = read("type='X' priority='2' first='1' last='3' removedByChange='true'", "").unwrap();
        assert_eq!((bug.history.first, bug.history.last), (1, 3));
        assert!(bug.history.is_removed_by_change);
        assert_eq!((bug.pattern.kind.as_str(), bug.pattern.described_kind()), ("X", "UNKNOWN"));
    }

    #[test]
    fn explains_what_is_missing() {
        let error = read("type='X' priority='2'", "<Class/>").err().unwrap();
        let expected = "Class element missing classname attribute".to_owned();
        assert_eq!(error, Malformed::Content(expected));
    }

    #[test]
    fn leaves_out_synthetic_lines() {
        let lines = "<SourceLine classname='a' synthetic='true'/><SourceLine classname='a' start='5'/>";
        assert_eq!(read("type='X' priority='2'", lines).unwrap().annotations.len(), 1);
    }
}
