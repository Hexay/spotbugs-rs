//! Ports of the `Matcher` classes.

use fancy_regex::Regex;

use crate::bugs::{BugAnnotation, BugInstance, UNKNOWN_SOURCE_FILE};
use crate::project::SourceFinder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compound {
    And,
    Or,
    /// Only looks at its first child.
    Not,
}

#[derive(Debug, Clone, Copy)]
pub enum Relation {
    Eq,
    Leq,
    Neq,
    Geq,
    Lt,
    Gt,
}

#[derive(Debug, Clone)]
pub enum Matcher {
    Compound(Compound, Vec<Matcher>),
    /// Each list in the order of a Java `HashSet`.
    Bug { codes: Vec<String>, patterns: Vec<String>, categories: Vec<String> },
    Class { name: NameMatch, role: Option<String> },
    Method { name: NameMatch, signature: NameMatch, role: Option<String> },
    Field { name: NameMatch, signature: NameMatch, role: Option<String> },
    Local(NameMatch),
    Type { descriptor: NameMatch, role: Option<String>, parameters: Option<String> },
    /// `PriorityMatcher` or `ConfidenceMatcher`, by the name of the element.
    Priority(&'static str, i32),
    /// This rank or a less scary one.
    Rank(i32),
    FirstVersion(i64, Relation),
    LastVersion(i64, Relation),
    Annotation(NameMatch),
    Source(NameMatch),
}

/// A text, a regular expression for the whole name, or anything.
#[derive(Debug, Clone)]
pub enum NameMatch {
    Any,
    Exact(String),
    /// With the text it was made of.
    Pattern(String, Regex),
}

impl NameMatch {
    pub fn new(spec: Option<&str>) -> Result<Self, String> {
        Ok(match spec {
            None => Self::Any,
            Some(spec) => match spec.strip_prefix('~') {
                Some(regex) => {
                    let whole = Regex::new(&format!("^(?:{regex})\\z"));
                    Self::Pattern(spec.to_owned(), whole.map_err(|e| format!("{regex}: {e}"))?)
                }
                None => Self::Exact(spec.to_owned()),
            },
        })
    }

    fn matches(&self, name: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Exact(exact) => exact == name,
            Self::Pattern(_, regex) => regex.is_match(name).unwrap_or(false),
        }
    }
}

impl Relation {
    const ALL: [Self; 6] = [Self::Eq, Self::Leq, Self::Neq, Self::Geq, Self::Lt, Self::Gt];

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|relation| relation.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Eq => "EQ",
            Self::Leq => "LEQ",
            Self::Neq => "NEQ",
            Self::Geq => "GEQ",
            Self::Lt => "LT",
            Self::Gt => "GT",
        }
    }

    fn check(self, a: i64, b: i64) -> bool {
        match self {
            Self::Eq => a == b,
            Self::Leq => a <= b,
            Self::Neq => a != b,
            Self::Geq => a >= b,
            Self::Lt => a < b,
            Self::Gt => a > b,
        }
    }
}

/// The annotation of the given role, if there is one, else the primary one for `$or_primary`.
macro_rules! annotation {
    ($bug:expr, $variant:ident, $role:expr) => {
        $bug.annotations.iter().find_map(|a| match a {
            BugAnnotation::$variant(found) if $role == found.role => Some(found),
            _ => None,
        })
    };
}

impl Matcher {
    pub fn matches(&self, bug: &BugInstance, sources: &SourceFinder) -> bool {
        match self {
            Self::Compound(kind, children) => {
                let mut results = children.iter().map(|child| child.matches(bug, sources));
                match kind {
                    Compound::And => results.all(|result| result),
                    Compound::Or => results.any(|result| result),
                    Compound::Not => results.next().is_some_and(|result| !result),
                }
            }
            Self::Bug { codes, patterns, categories } => {
                codes.contains(&bug.pattern.abbrev)
                    || patterns.contains(&bug.pattern.kind)
                    || categories.contains(&bug.pattern.category)
            }
            Self::Class { name, role } => {
                let with_role = role.as_ref().and_then(|r| annotation!(bug, Class, r));
                let class = with_role.or_else(|| bug.primary_class());
                class.is_some_and(|c| name.matches(&c.class_name))
            }
            Self::Method { name, signature, role } => {
                let method = match role {
                    Some(role) => annotation!(bug, Method, role),
                    None => bug.primary_method(),
                };
                method.is_some_and(|m| name.matches(&m.name) && signature.matches(&m.signature))
            }
            Self::Field { name, signature, role } => {
                let field = match role {
                    Some(role) => annotation!(bug, Field, role),
                    None => bug.primary_field(),
                };
                field.is_some_and(|f| name.matches(&f.name) && signature.matches(&f.signature))
            }
            Self::Local(name) => {
                bug.primary_local_variable().is_some_and(|v| name.matches(&v.name))
            }
            Self::Type { descriptor, role, parameters } => {
                let with_role = role.as_ref().and_then(|r| annotation!(bug, Type, r));
                let found = with_role.or_else(|| bug.primary_type());
                found.is_some_and(|t| {
                    descriptor.matches(&t.descriptor)
                        && (parameters.is_none() || *parameters == t.type_parameters)
                })
            }
            Self::Priority(_, priority) => bug.priority == *priority,
            Self::Rank(rank) => bug.rank() >= *rank,
            Self::FirstVersion(version, relation) => relation.check(bug.history.first, *version),
            Self::LastVersion(version, relation) => relation.check(bug.history.last, *version),
            Self::Annotation(name) => java_annotations(bug).any(|found| name.matches(found)),
            Self::Source(name) => matches_source(name, bug, sources),
        }
    }
}

fn java_annotations(bug: &BugInstance) -> impl Iterator<Item = &String> {
    bug.annotations.iter().flat_map(|a| match a {
        BugAnnotation::Class(c) => &c.java_annotations[..],
        BugAnnotation::Method(m) => &m.java_annotations[..],
        BugAnnotation::Field(f) => &f.java_annotations[..],
        _ => &[],
    })
}

/// The file name of the class, or else the path of the bug's source file.
fn matches_source(name: &NameMatch, bug: &BugInstance, sources: &SourceFinder) -> bool {
    let Some(class) = bug.primary_class() else { return false };
    let file = &class.source_lines.source_file;
    if file.is_empty() {
        return false;
    }
    let line = bug.primary_source_line();
    name.matches(file)
        || (line.source_file != UNKNOWN_SOURCE_FILE && name.matches(&sources.real_path(line)))
}
