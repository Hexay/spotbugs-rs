//! Port of `filter/Filter` and of the parts of `SAXBugCollectionHandler` that read one.

mod baseline;
mod error;
mod matcher;
mod screener;
mod signature;
mod xml;

use std::path::Path;

use roxmltree::Node;

use crate::bugs::BugInstance;
use crate::java::{parse_xml, unescape_xml, JavaException, JavaHashMap, FRAMES_OF_READ};
use crate::project::SourceFinder;
pub use baseline::{read_baseline, unreadable_report};
use error::FilterError;
pub use screener::ClassScreener;
use matcher::{Compound, Matcher, NameMatch, Relation};
use signature::{field_signature, method_signature};

type Result<T> = std::result::Result<T, FilterError>;

/// Matches a bug if one of its matchers does that is not disabled.
#[derive(Debug, Clone)]
pub struct Filter(Vec<(Matcher, bool)>);

impl Filter {
    /// The exception has the frames down to the constructor.
    pub fn read(file: &str) -> std::result::Result<Self, JavaException> {
        const CALLERS: [&str; 2] = [
            "edu.umd.cs.findbugs.filter.Filter.parse(Filter.java:210)",
            "edu.umd.cs.findbugs.filter.Filter.<init>(Filter.java:135)",
        ];
        let xml = std::fs::read(file).map_err(|e| {
            JavaException::of_file(Path::new(file), &e, FRAMES_OF_READ).called_by(&CALLERS)
        })?;
        Self::parse(&String::from_utf8_lossy(&xml)).map_err(|e| e.exception())
    }

    fn parse(xml: &str) -> Result<Self> {
        let document = parse_xml(xml)?;
        let root = document.root_element();
        let name = root.tag_name().name();
        if name != "FindBugsFilter" {
            let message = format!("Invalid top-level element (expected FindBugsFilter, saw {name})");
            return Err(message.into());
        }
        Self::from_element(root)
    }

    pub fn from_element(element: Node) -> Result<Self> {
        parse_top_level(element).map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, bug: &BugInstance, sources: &SourceFinder) -> bool {
        self.0.iter().any(|(matcher, is_disabled)| !is_disabled && matcher.matches(bug, sources))
    }
}

fn parse_children(parent: Node) -> Result<Vec<Matcher>> {
    Ok(parse_top_level(parent)?.into_iter().map(|(matcher, _)| matcher).collect())
}

/// Matchers with whether they are disabled, which only has an effect for children of the root.
fn parse_top_level(parent: Node) -> Result<Vec<(Matcher, bool)>> {
    let mut children = Vec::new();
    // The original adds a compound matcher to a set before it reads the children. So after an
    // empty one, all others of its kind are equal to it at that moment and get lost.
    let mut empty_kinds: Vec<Compound> = Vec::new();
    for node in parent.children().filter(Node::is_element) {
        let Some(matcher) = parse_matcher(node)? else { continue };
        if let Matcher::Compound(kind, members) = &matcher {
            if empty_kinds.contains(kind) {
                continue;
            }
            if members.is_empty() {
                empty_kinds.push(*kind);
            }
        }
        children.push((matcher, node.attribute("disabled") == Some("true")));
    }
    Ok(children)
}

/// `None` for elements that the original ignores.
fn parse_matcher(node: Node) -> Result<Option<Matcher>> {
    // Only required attributes are unescaped twice.
    let optional = |name: &str| node.attribute(name).map(str::to_owned);
    let required = |name: &str| {
        let element = node.tag_name().name();
        node.attribute(name).map(unescape_xml).ok_or_else(|| format!("{element} element missing {name} attribute"))
    };
    let role = || optional("role").filter(|role| !role.is_empty());
    let name = || required("name").and_then(|name| NameMatch::new(Some(&name)));
    let class = |spec: &str| -> Result<_> {
        Ok(Matcher::Class { name: NameMatch::new(Some(spec))?, role: None })
    };
    Ok(Some(match node.tag_name().name() {
        "Bug" => bug_matcher(optional("code"), optional("pattern"), optional("category")),
        "BugCode" => bug_matcher(Some(required("name")?), None, None),
        "BugPattern" => bug_matcher(None, Some(required("name")?), None),
        "Class" => Matcher::Class { name: name()?, role: role() },
        "Package" => {
            let package = required("name")?;
            let regex = match package.strip_prefix('~') {
                Some(regex) => regex.to_owned(),
                None => package.replace('.', "\\."),
            };
            class(&format!("~{regex}\\.[^.]+"))?
        }
        "Type" => Matcher::Type {
            descriptor: NameMatch::new(Some(&required("descriptor")?))?,
            role: role(),
            parameters: optional("typeParameters"),
        },
        "Method" => {
            let signature = method_signature(optional("params"), optional("returns"));
            let (name, signature) = member(optional("name"), signature, "MethodMatcher")?;
            Matcher::Method { name, signature, role: role() }
        }
        "Field" => {
            let signature = optional("type").map(|name| field_signature(&name));
            let (name, signature) = member(optional("name"), signature, "FieldMatcher")?;
            Matcher::Field { name, signature, role: role() }
        }
        "Local" => Matcher::Local(name()?),
        "Annotation" => Matcher::Annotation(name()?),
        "Source" => Matcher::Source(name()?),
        "Priority" => Matcher::Priority("Priority", number(required("value")?, "Priority")?),
        "Confidence" => Matcher::Priority("Confidence", number(required("value")?, "Confidence")?),
        "Rank" => Matcher::Rank(number(required("value")?, "Rank")?),
        "FirstVersion" => {
            Matcher::FirstVersion(version(&required("value")?)?, relation(&required("relOp")?)?)
        }
        "LastVersion" => {
            Matcher::LastVersion(version(&required("value")?)?, relation(&required("relOp")?)?)
        }
        "Or" => Matcher::Compound(Compound::Or, parse_children(node)?),
        "Not" => Matcher::Compound(Compound::Not, parse_children(node)?),
        "And" => Matcher::Compound(Compound::And, parse_children(node)?),
        "Match" => {
            let regex = optional("classregex").map(|regex| format!("~{regex}"));
            let mut children = Vec::new();
            if let Some(spec) = regex.or_else(|| optional("class")) {
                children.push(class(&spec)?);
            }
            children.extend(parse_children(node)?);
            Matcher::Compound(Compound::And, children)
        }
        _ => return Ok(None),
    }))
}

fn bug_matcher(
    codes: Option<String>,
    patterns: Option<String>,
    categories: Option<String>,
) -> Matcher {
    let set = |names: Option<String>| {
        let names = names.unwrap_or_default();
        let names = names.split(',').filter(|name| !name.is_empty());
        let mut found = JavaHashMap::default();
        for name in names {
            found.insert(name.trim().to_owned(), ());
        }
        found.iter().map(|(name, ())| name.clone()).collect()
    };
    Matcher::Bug { codes: set(codes), patterns: set(patterns), categories: set(categories) }
}

/// The checks of `MemberMatcher`.
fn member(
    name: Option<String>,
    signature: Option<String>,
    class: &str,
) -> Result<(NameMatch, NameMatch)> {
    if name.is_none() && signature.is_none() {
        let class = format!("edu.umd.cs.findbugs.filter.{class}");
        return Err(format!("{class} must have either name or signature attributes").into());
    }
    Ok((NameMatch::new(name.as_deref())?, NameMatch::new(signature.as_deref())?))
}

fn number(text: String, element: &'static str) -> Result<i32> {
    text.parse().map_err(|_| FilterError::Number(text, element))
}

fn version(text: &str) -> std::result::Result<i64, String> {
    text.parse().map_err(|_| format!("For input string: \"{text}\""))
}

fn relation(name: &str) -> std::result::Result<Relation, String> {
    Relation::by_name(name).ok_or_else(|| format!("Could not find relOp named {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(matchers: &str) -> Result<Filter> {
        Filter::parse(&format!("<FindBugsFilter>{matchers}</FindBugsFilter>"))
    }

    #[test]
    fn matches_bugs_by_pattern_code_and_rank() {
        let bug = BugInstance::new("FL_MATH_USING_FLOAT_PRECISION", 1);
        let matches =
            |matchers| parse(matchers).ok().unwrap().matches(&bug, &SourceFinder::default());
        assert!(matches("<Match><Bug code='XX, FL'/></Match>"));
        assert!(!matches("<Match disabled='true'><Bug code='FL'/></Match>"));
        assert!(matches("<Match><Rank value='5'/></Match>"));
        assert!(!matches("<Match><Rank value='6'/></Match>"));
        assert!(matches("<Match><Not><Priority value='2'/></Not></Match>"));
    }

    #[test]
    fn an_empty_element_hides_later_ones_of_its_kind() {
        let bug = BugInstance::new("FL_MATH_USING_FLOAT_PRECISION", 1);
        let matches =
            |matchers| parse(matchers).ok().unwrap().matches(&bug, &SourceFinder::default());
        assert!(!matches("<Match><And><Bug code='XX'/></And></Match>"));
        assert!(matches("<Match><And/><And><Bug code='XX'/></And></Match>"));
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |matchers| parse(matchers).err().unwrap().message();
        assert_eq!(error("<Match><Class/></Match>"), "Class element missing name attribute");
        assert_eq!(error("<Match><Rank value='x'/></Match>"), "For input string: \"x\"");
    }
}
