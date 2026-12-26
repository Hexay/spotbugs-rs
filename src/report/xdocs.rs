//! Port of `XDocsBugReporter`, whose document dom4j writes with `OutputFormat.createPrettyPrint`.

use super::ErrorLog;
use crate::bugs::BugInstance;

/// Bugs grouped by class, both in the order of discovery.
#[derive(Default)]
pub struct XDocs {
    files: Vec<(String, Vec<String>)>,
}

impl XDocs {
    pub fn add(&mut self, bug: &BugInstance) {
        let class = bug.primary_class().map_or("", |class| &class.class_name);
        let element = bug_element(bug);
        match self.files.iter_mut().find(|(name, _)| name == class) {
            Some((_, bugs)) => bugs.push(element),
            None => self.files.push((class.to_owned(), vec![element])),
        }
    }

    pub fn to_xml(&self, errors: &ErrorLog) -> String {
        let mut out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<BugCollection>\n".to_owned();
        for (class, bugs) in &self.files {
            out.push_str(&format!("  <file classname=\"{}\">\n", escape_attribute(class)));
            bugs.iter().for_each(|bug| out.push_str(bug));
            out.push_str("  </file>\n");
        }
        let messages = errors.plain_messages().map(|message| ("AnalysisError", message));
        let missing = errors.sorted_missing_classes().into_iter();
        let missing = missing.map(|name| ("MissingClass", name.as_str()));
        let children: String = messages
            .chain(missing)
            .map(|(name, text)| match trim(text).as_str() {
                "" => format!("    <{name}/>\n"),
                text => format!("    <{name}>{}</{name}>\n", escape_text(text)),
            })
            .collect();
        if children.is_empty() {
            out.push_str("  <Errors/>\n");
        } else {
            out.push_str(&format!("  <Errors>\n{children}  </Errors>\n"));
        }
        out + "</BugCollection>\n"
    }
}

fn bug_element(bug: &BugInstance) -> String {
    let priority = match bug.priority {
        1 => "High",
        2 => "Normal",
        3 => "Low",
        _ => "Experimental",
    };
    // The original escapes the message itself, and then dom4j does it again.
    let message = escape_attribute(&escape_message(&bug.message_with_code()));
    let line = bug.primary_source_line().lines.0;
    format!(
        "    <BugInstance type=\"{}\" priority=\"{priority}\" message=\"{message}\" line=\"{line}\"/>\n",
        bug.pattern.kind,
    )
}

/// `OutputFormat.setTrimText`: runs of white space become one blank.
fn trim(text: &str) -> String {
    text.split([' ', '\t', '\n', '\r', '\x0C']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

fn escape_message(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('>', "&gt;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_attribute(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}
