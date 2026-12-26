//! Port of `AddMessages`: `addMessages`.

use std::path::Path;

use roxmltree::Document;

use super::collection::Collection;
use super::dom::{Element, Node};
use super::Run;
use crate::bugs::{BugCollection, BugInstance, Catalog};
use crate::cli::Stop;
use crate::java::{JavaException, JavaHashMap, FRAMES_OF_WRITE, LINE_END};
use crate::report::Sink;

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.AddMessages.main(AddMessages.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let [input, output] = args else {
        let usage = "Usage: edu.umd.cs.findbugs.AddMessages <input collection> <output collection>";
        return Err(Stop::Exit(1, format!("{usage}{LINE_END}")));
    };
    let collection = Collection::load(run, Some(input))
        .map_err(|error| error.uncaught(&main_frame(185)))?;
    let text = collection.to_document(run);
    let document = Document::parse(&text).map_err(|error| Stop::Unsupported(error.to_string()))?;
    let mut root = Element::of_parsed(document.root_element());
    add_messages(&mut root, &collection.bugs);

    let output = Path::new(output);
    let mut sink = Sink::create(output, false).map_err(|error| {
        let exception = JavaException::of_file(output, &error, FRAMES_OF_WRITE);
        Stop::Uncaught(exception.called_by(&[&main_frame(192)]))
    })?;
    let written = sink.write(&root.to_document()).and_then(|()| sink.close());
    written.map_err(|error| Stop::Unsupported(error.to_string()))?;
    Ok(0)
}

fn add_messages(root: &mut Element, bugs: &BugCollection) {
    let elements = root.elements_mut().filter(|element| element.name == "BugInstance");
    for (element, bug) in elements.zip(bugs.iter()) {
        element.add_with_text("ShortMessage", &bug.pattern.short_description);
        element.add_with_text("LongMessage", &bug.message_with_code());
        for (element, annotation) in element.elements_mut().zip(&bug.annotations) {
            element.add_with_text("Message", &annotation.message());
        }
    }
    add_categories(root, bugs);
    add_patterns(root, bugs);
    add_codes(root, bugs);
}

/// In the order of a Java `HashSet`.
fn names(bugs: &BugCollection, name: impl Fn(&BugInstance) -> &String) -> JavaHashMap<String, ()> {
    let mut names = JavaHashMap::new();
    names.extend(bugs.iter().map(|bug| (name(bug).clone(), ())));
    names
}

fn add_categories(root: &mut Element, bugs: &BugCollection) {
    let catalog = Catalog::get();
    for category in names(bugs, |bug| &bug.pattern.category).keys() {
        let element = root.add("BugCategory", &[("category", category)]);
        let description = catalog.category_description(category).unwrap_or(category);
        element.add_with_text("Description", description);
        let optional = [
            ("Abbreviation", catalog.category_abbreviation(category)),
            ("Details", catalog.category_details(category)),
        ];
        for (name, text) in optional {
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                element.add_with_text(name, text);
            }
        }
    }
}

fn add_patterns(root: &mut Element, bugs: &BugCollection) {
    let catalog = Catalog::get();
    for kind in names(bugs, |bug| &bug.pattern.kind).keys().filter(|kind| catalog.has_pattern(kind)) {
        let pattern = catalog.pattern(kind);
        let attributes =
            [("type", &**kind), ("abbrev", &pattern.abbrev), ("category", &pattern.category)];
        let element = root.add("BugPattern", &attributes);
        element.add_with_text("ShortDescription", &pattern.short_description);
        let details = element.add("Details", &[]);
        if !pattern.details.is_empty() {
            details.children.push(Node::CData(pattern.details.clone()));
        }
    }
}

fn add_codes(root: &mut Element, bugs: &BugCollection) {
    for abbrev in names(bugs, |bug| &bug.pattern.abbrev).keys() {
        let description = Catalog::get().code(abbrev).map_or_else(
            || format!("Error: missing bug code for key {abbrev}"),
            |code| code.description.clone(),
        );
        root.add("BugCode", &[("abbrev", abbrev)]).add_with_text("Description", &description);
    }
}
