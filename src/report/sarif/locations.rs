//! Port of `sarif/Location`.

use super::json::Json;
use crate::bugs::{BugAnnotation, BugInstance, SourceLine, UNKNOWN_SOURCE_FILE};
use crate::java::{file_uri, file_uri_hash, is_relative_uri, quote, JavaHash, JavaHashMap};
use crate::project::{guessed_path, SourceFinder};

/// The URI of a source directory.
#[derive(PartialEq, Eq)]
struct BaseUri(String);

impl JavaHash for BaseUri {
    fn java_hash(&self) -> i32 {
        file_uri_hash(&self.0)
    }
}

/// Finds places, and remembers in which source directories they are.
pub struct Locations<'a> {
    sources: &'a SourceFinder,
    bases: JavaHashMap<BaseUri, String>,
}

impl<'a> Locations<'a> {
    pub fn new(sources: &'a SourceFinder) -> Self {
        Self { sources, bases: JavaHashMap::new() }
    }

    /// `getOriginalUriBaseIds`
    pub fn bases(&self) -> Json {
        let members = self.bases.iter();
        let members = members.map(|(BaseUri(uri), id)| {
            (id.clone(), Json::object([("uri", uri.as_str().into())]))
        });
        Json::Object(members.collect())
    }

    pub fn of_bug(&mut self, bug: &BugInstance) -> Option<Json> {
        let physical = self.physical(bug.primary_source_line());
        let logical = logical(bug)?;
        let location = Json::Object(Vec::new()).with("physicalLocation", physical);
        Some(location.with_items("logicalLocations", vec![logical]))
    }

    fn physical(&mut self, line: &SourceLine) -> Option<Json> {
        let artifact = self.artifact(line)?;
        Some(Json::object([("artifactLocation", artifact)]).with("region", region(line.lines)))
    }

    fn artifact(&mut self, line: &SourceLine) -> Option<Json> {
        if let Some(base) = self.sources.base_of(line) {
            return Some(self.artifact_in(file_uri(base), quote(&guessed_path(line))));
        }
        let path = line.source_path();
        let is_known = line.source_file != UNKNOWN_SOURCE_FILE && is_relative_uri(&path);
        is_known.then(|| Json::object([("uri", path.into())]))
    }

    fn artifact_in(&mut self, base: String, uri: String) -> Json {
        let base = BaseUri(base);
        let id = file_uri_hash(&base.0).to_string();
        if !self.bases.contains_key(&base) {
            self.bases.insert(base, id.clone());
        }
        Json::object([("uri", uri.into()), ("uriBaseId", id.into())])
    }

    /// `Location.fromStackTraceElement` for a frame such as `java.base/a.B.c(B.java:1)`.
    pub fn of_frame(&mut self, frame: &str) -> Json {
        let (called, place) = frame.trim_end_matches(')').split_once('(').unwrap_or((frame, ""));
        let called = called.rsplit('/').next().unwrap_or(called);
        let (class, method) = called.rsplit_once('.').unwrap_or(("", called));
        let (file, line) = match place.rsplit_once(':') {
            Some((file, line)) => (Some(file), line),
            None if place == "Native Method" => (None, "-2"),
            None => (Some(place), "-1"),
        };
        let logical = Json::object([
            ("name", method.into()),
            ("kind", "function".into()),
            ("fullyQualifiedName", called.into()),
            ("properties", Json::object([("line-number", line.into())])),
        ]);
        let physical = file.and_then(|file| self.physical_of_frame(class, file, line));
        let location = Json::Object(Vec::new()).with("physicalLocation", physical);
        location.with_items("logicalLocations", vec![logical])
    }

    fn physical_of_frame(&mut self, class: &str, file: &str, line: &str) -> Option<Json> {
        let package = class.rsplit_once('.').map_or("", |(package, _)| package);
        let (base, path) = self.sources.place_of(package, file)?;
        let (base, uri) = (file_uri(base), file_uri(&path));
        let uri = uri.strip_prefix(&base).unwrap_or(&uri).to_owned();
        let artifact = self.artifact_in(base, uri);
        let line = line.parse().unwrap_or(-1);
        Some(Json::object([("artifactLocation", artifact)]).with("region", region((line, line))))
    }
}

fn region((start, end): (i32, i32)) -> Option<Json> {
    (start > 0 && end > 0).then(|| {
        let end = (start != end).then_some(Json::Number(end.into()));
        Json::object([("startLine", Json::Number(start.into()))]).with("endLine", end)
    })
}

/// `LogicalLocation.findKind`
fn kind_of(annotation: &BugAnnotation) -> Option<&'static str> {
    Some(match annotation {
        BugAnnotation::Class(_) => "type",
        BugAnnotation::Method(_) => "function",
        BugAnnotation::Field(_) => "member",
        BugAnnotation::LocalVariable(_) => "variable",
        _ => return None,
    })
}

/// Uses the last annotation of each type.
fn logical(bug: &BugInstance) -> Option<Json> {
    let last = |kind: &str| bug.annotations.iter().rev().find(|&part| kind_of(part) == Some(kind));
    let class = match last("type") {
        Some(BugAnnotation::Class(class)) => Some(class),
        _ => None,
    };
    let method_name = match last("function") {
        Some(BugAnnotation::Method(method)) => Some(method.full_name()),
        _ => None,
    };
    let (kind, qualified_name) = match (last("variable"), last("member")) {
        (Some(BugAnnotation::LocalVariable(variable)), _) => {
            // Without a method, the original throws a NullPointerException.
            ("variable", format!("{}#{}", method_name.unwrap_or_default(), variable.name))
        }
        (_, Some(BugAnnotation::Field(field))) => {
            ("member", format!("{}.{}", class?.class_name, field.name))
        }
        _ => match method_name {
            Some(name) => ("function", name),
            None => ("type", class?.class_name.clone()),
        },
    };
    let name = last(kind)?.format("givenClass", class).unwrap_or_default();
    Some(Json::object([
        ("name", name.into()),
        ("kind", kind.into()),
        ("fullyQualifiedName", qualified_name.into()),
    ]))
}
