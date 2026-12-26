//! Ports of `SuppressionMatcher` and the `WarningSuppressor` classes.

use fancy_regex::Regex;

use super::{
    BugAnnotation, BugInstance, ClassAnnotation, FieldAnnotation, IntAnnotation, MethodAnnotation,
    StringAnnotation, NORMAL_PRIORITY,
};
use crate::java::JavaHashMap;

pub enum MatchType {
    Default,
    Exact,
    /// Matched against the whole type, category or abbreviation.
    // TODO: java.util.regex features that fancy-regex lacks, and its syntax error.
    Regex(Regex),
}

pub enum Target {
    Class,
    /// The method and the names and descriptors of the lambda bodies it owns.
    Method(MethodAnnotation, Vec<(String, String)>),
    Field(FieldAnnotation),
    /// The method and the register of the parameter.
    Parameter(MethodAnnotation, i32),
}

pub struct Suppressor {
    /// Type prefix, category or abbreviation; `None` suppresses everything.
    pub pattern: Option<String>,
    pub match_type: MatchType,
    pub class: ClassAnnotation,
    pub target: Target,
    /// False for generated code, where a useless suppression is not worth a report.
    pub is_reportable: bool,
}

/// A suppression on a whole package. A useless one is never reported: its bug would have the
/// package as primary class, and the original drops bugs outside application classes.
struct PackageSuppressor {
    package: String,
    pattern: Option<String>,
    match_type: MatchType,
}

struct Entry {
    suppressor: Suppressor,
    /// Entries used together with this one, for the parts of a record component.
    linked: Vec<usize>,
    used: bool,
}

#[derive(Default)]
pub struct Suppressions {
    entries: Vec<Entry>,
    /// Its order shows in the reports.
    by_top_level_class: JavaHashMap<String, Vec<usize>>,
    packages: Vec<PackageSuppressor>,
}

impl Suppressions {
    /// Returns an id for [`Self::link`].
    pub fn add(&mut self, suppressor: Suppressor) -> usize {
        let id = self.entries.len();
        let class = suppressor.class.top_level_class().to_owned();
        self.by_top_level_class.compute_if_absent(class, Vec::new).push(id);
        self.entries.push(Entry { suppressor, linked: Vec::new(), used: false });
        id
    }

    pub fn add_package(&mut self, package: String, pattern: Option<String>, match_type: MatchType) {
        self.packages.push(PackageSuppressor { package, pattern, match_type });
    }

    /// Using one of these suppressions makes all of them count as used.
    pub fn link(&mut self, ids: &[usize]) {
        for id in ids {
            self.entries[*id].linked.extend(ids);
        }
    }

    /// Whether the bug is suppressed. Only the first matching suppression is marked as used.
    pub fn suppress(&mut self, bug: &BugInstance) -> bool {
        if bug.pattern.abbrev == "US" {
            return false;
        }
        let Some(class) = bug.primary_class() else { return false };
        let candidates = self.by_top_level_class.get(&class.top_level_class().to_owned());
        let first = candidates.into_iter().flatten().copied().find(|id| {
            self.entries[*id].suppressor.matches(bug, class)
        });
        if let Some(id) = first {
            self.entries[id].used = true;
            for linked in self.entries[id].linked.clone() {
                self.entries[linked].used = true;
            }
            return true;
        }
        self.packages.iter().any(|p| {
            p.match_type.matches(p.pattern.as_deref(), bug)
                && class.class_name.starts_with(&p.package)
        })
    }

    pub fn useless_suppression_bugs(&self) -> Vec<BugInstance> {
        let ids = self.by_top_level_class.iter().flat_map(|(_, ids)| ids);
        let useless = ids.map(|&id| &self.entries[id]).filter(|e| !e.used && e.suppressor.is_reportable);
        useless.map(|e| e.suppressor.useless_suppression_bug()).collect()
    }
}

impl Suppressor {
    fn matches(&self, bug: &BugInstance, class: &ClassAnnotation) -> bool {
        if !self.match_type.matches(self.pattern.as_deref(), bug)
            || !class.class_name.starts_with(&self.class.class_name)
        {
            return false;
        }
        match &self.target {
            Target::Class => true,
            Target::Method(method, lambdas) => bug.primary_method().map_or(true, |found| {
                let is_lambda = || {
                    found.class_name == method.class_name
                        && lambdas.iter().any(|(n, s)| *n == found.name && *s == found.signature)
                };
                method.is_same_method(found) || is_lambda()
            }),
            Target::Field(field) => bug.primary_field().is_some_and(|f| field.is_same_field(f)),
            Target::Parameter(method, register) => {
                bug.primary_method().is_some_and(|m| method.is_same_method(m))
                    && bug.primary_local_variable().is_some_and(|v| v.register == *register)
            }
        }
    }

    fn useless_suppression_bug(&self) -> BugInstance {
        let (kind, member) = match &self.target {
            Target::Class => ("US_USELESS_SUPPRESSION_ON_CLASS", None),
            Target::Method(method, _) => (
                "US_USELESS_SUPPRESSION_ON_METHOD",
                Some(BugAnnotation::Method(method.clone())),
            ),
            Target::Field(field) => {
                ("US_USELESS_SUPPRESSION_ON_FIELD", Some(BugAnnotation::Field(field.clone())))
            }
            Target::Parameter(method, _) => (
                "US_USELESS_SUPPRESSION_ON_METHOD_PARAMETER",
                Some(BugAnnotation::Method(method.clone())),
            ),
        };
        let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
        bug.annotations.push(BugAnnotation::Class(self.class.clone()));
        bug.annotations.extend(member);
        if let Target::Parameter(_, register) = self.target {
            let role = "LOCAL_VARIABLE_PARAMETER";
            bug.annotations.push(BugAnnotation::Int(IntAnnotation { value: register + 1, role }));
        }
        let pattern = self.pattern.as_ref().map(|p| format!("{p} ")).unwrap_or_default();
        bug.annotations.push(BugAnnotation::String(StringAnnotation::from_raw(&pattern)));
        bug
    }
}

impl MatchType {
    fn matches(&self, pattern: Option<&str>, bug: &BugInstance) -> bool {
        let Some(pattern) = pattern else { return true };
        let (kind, category, abbrev) =
            (&bug.pattern.kind, &bug.pattern.category, &bug.pattern.abbrev);
        match self {
            Self::Default => {
                kind.starts_with(pattern)
                    || category.eq_ignore_ascii_case(pattern)
                    || abbrev.eq_ignore_ascii_case(pattern)
            }
            Self::Exact => [kind, category, abbrev].iter().any(|name| *name == pattern),
            Self::Regex(regex) => {
                [kind, category, abbrev].iter().any(|name| regex.is_match(name).unwrap_or(false))
            }
        }
    }
}
