//! Port of `CheckExpectedWarnings`: compares the bugs of earlier passes with annotations such as
//! `ExpectWarning`.

use std::collections::HashMap;

use super::context::{is_synthetic, ClassContext, ACC_STATIC};
use crate::bugs::{
    BugAnnotation, BugCollection, BugInstance, BugReporter, Catalog, SourceLine, HIGH_PRIORITY,
    IGNORE_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY, VISIBLE_RANK_MAX,
};
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Constant, Member};
use crate::java::{string_hash, JavaHash, JavaHashMap, LINE_END};

/// The descriptor of an annotation, whether it asks for warnings, and the priority of a bug.
const ANNOTATIONS: [(&str, bool, i32); 4] = [
    ("Ledu/umd/cs/findbugs/annotations/ExpectWarning;", true, HIGH_PRIORITY),
    ("Ledu/umd/cs/findbugs/annotations/DesireWarning;", true, NORMAL_PRIORITY),
    ("Ledu/umd/cs/findbugs/annotations/NoWarning;", false, HIGH_PRIORITY),
    ("Ledu/umd/cs/findbugs/annotations/DesireNoWarning;", false, NORMAL_PRIORITY),
];

const UNAVAILABLE: &str =
    "*** NOTE ***: CheckExpectedWarnings disabled because bug reporter doesn't use a BugCollection";

/// What a warning is about. Class names are dotted.
#[derive(PartialEq, Eq, Hash)]
enum Place {
    Class(String),
    Field(String, String, String, bool),
    Method(String, String, String, bool),
}

struct Warning {
    kind: &'static str,
    abbrev: &'static str,
    priority: i32,
    rank: i32,
    lines: Vec<SourceLine>,
}

/// Made when the first class is visited, as all other detectors are done then.
#[derive(Default)]
pub struct Warnings(State);

#[derive(Default)]
enum State {
    #[default]
    Unread,
    /// Without a collection of the bugs, the detector does nothing.
    Unavailable,
    Known(HashMap<Place, Vec<Warning>>),
}

/// `SourceLineAnnotation` as an element of a set.
#[derive(Clone)]
struct Line(SourceLine);

impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.0.is_equal(&other.0)
    }
}

impl Eq for Line {}

impl JavaHash for Line {
    fn java_hash(&self) -> i32 {
        let SourceLine { class_name, lines, bytecode, role, .. } = &self.0;
        let (start, end) = if lines.0 != -1 { *lines } else { *bytecode };
        [start, end.wrapping_mul(3), string_hash(role)]
            .into_iter()
            .fold(string_hash(class_name), i32::wrapping_add)
    }
}

struct Expectation {
    wants_warnings: bool,
    /// Of a bug about this expectation.
    priority: i32,
    lowest_priority: i32,
    rank: i32,
    count: usize,
}

pub fn visit(known: &mut Warnings, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if matches!(known.0, State::Unread) {
        known.0 = bugs.reported().map_or(State::Unavailable, |all| State::Known(index(&all)));
        if matches!(known.0, State::Unavailable) {
            eprint!("{UNAVAILABLE}{LINE_END}");
        }
    }
    let State::Known(warnings) = &known.0 else { return Ok(()) };
    if class.is_synthetic() {
        return Ok(());
    }
    let name = || class.class_name.clone();
    let mut check = |attributes: &[Attribute], place: Place, target: BugAnnotation| {
        let found = warnings.get(&place).map_or(&[][..], Vec::as_slice);
        check_annotations(class, &class.java_annotations(attributes), found, &target, bugs);
    };
    let target = BugAnnotation::Class(class.annotation());
    check(&class.class.attributes, Place::Class(name()), target);
    let parts = |member: &Member| {
        let is_static = member.access & ACC_STATIC != 0;
        (name(), member.name.clone(), member.descriptor.clone(), is_static)
    };
    for method in class.class.methods.iter().filter(|method| !is_synthetic(method)) {
        let (class_name, name, descriptor, is_static) = parts(method);
        let target = BugAnnotation::Method(class.method_annotation(method));
        check(&method.attributes, Place::Method(class_name, name, descriptor, is_static), target);
    }
    for field in class.class.fields.iter().filter(|field| !is_synthetic(field)) {
        let (class_name, name, descriptor, is_static) = parts(field);
        let target = BugAnnotation::Field(class.field_annotation(field));
        check(&field.attributes, Place::Field(class_name, name, descriptor, is_static), target);
    }
    Ok(())
}

/// A warning about a member of its primary class does not count as one about the class.
fn index(bugs: &BugCollection) -> HashMap<Place, Vec<Warning>> {
    let mut warnings: HashMap<Place, Vec<Warning>> = HashMap::new();
    for bug in bugs.iter() {
        let method = bug.primary_method().map(|m| {
            Place::Method(m.class_name.clone(), m.name.clone(), m.signature.clone(), m.is_static)
        });
        let field = bug.primary_field().map(|f| {
            Place::Field(f.class_name.clone(), f.name.clone(), f.signature.clone(), f.is_static)
        });
        let member_classes = [
            bug.primary_method().map(|method| &method.class_name),
            bug.primary_field().map(|field| &field.class_name),
        ];
        let class = bug.primary_class().map(|class| &class.class_name);
        let class = class.filter(|class| !member_classes.contains(&Some(*class)));
        let places = [method, field, class.map(|class| Place::Class(class.clone()))];
        for place in places.into_iter().flatten() {
            warnings.entry(place).or_default().push(warning(bug));
        }
    }
    warnings
}

fn warning(bug: &BugInstance) -> Warning {
    let others = bug.annotations.iter().filter_map(|annotation| match annotation {
        BugAnnotation::SourceLine(line)
            if line.role == SourceLine::ANOTHER_INSTANCE_ROLE && !line.is_unknown() =>
        {
            Some(line)
        }
        _ => None,
    });
    Warning {
        kind: &bug.pattern.kind,
        abbrev: &bug.pattern.abbrev,
        priority: bug.priority,
        rank: bug.rank(),
        lines: std::iter::once(bug.primary_source_line()).chain(others).cloned().collect(),
    }
}

fn check_annotations(
    class: &ClassContext,
    annotations: &[Annotation],
    warnings: &[Warning],
    target: &BugAnnotation,
    bugs: &mut BugReporter,
) {
    for (descriptor, wants_warnings, priority) in ANNOTATIONS {
        let Some(annotation) = annotations.iter().rfind(|a| a.descriptor == descriptor) else {
            continue;
        };
        let value = |name: &str| {
            annotation.elements.iter().find(|(key, _)| key == name).map(|(_, value)| value)
        };
        let int = |name: &str| constant(value(name)?).and_then(as_int);
        let expectation = Expectation {
            wants_warnings,
            priority,
            lowest_priority: value("confidence").map_or(LOW_PRIORITY, confidence),
            rank: int("rank").unwrap_or(VISIBLE_RANK_MAX),
            count: int("num").map_or(usize::from(wants_warnings), |n| n.max(0) as usize),
        };
        let codes = value("value").and_then(ElementValue::as_str);
        let mut check = |code| {
            if let Some(mut bug) = expectation.check(code, warnings, class) {
                bug.annotations.insert(1, target.clone());
                bugs.report(bug);
            }
        };
        match codes.filter(|codes| !codes.trim().is_empty()) {
            None => check(None),
            Some(codes) => {
                let codes = codes.split(',').filter(|code| !code.is_empty());
                codes.for_each(|code| check(Some(code.trim())));
            }
        }
    }
}

impl Expectation {
    /// The bug for an expectation that is not met, without the member that it is about.
    fn check(&self, code: Option<&str>, warnings: &[Warning], class: &ClassContext) -> Option<BugInstance> {
        let lines = self.matching_lines(code, warnings);
        let has_too_few = self.wants_warnings && lines.len() < self.count;
        if !has_too_few && lines.len() <= self.count
            || has_too_few && code.is_some_and(|c| Catalog::get().is_disabled_by_default(c))
            || !has_too_few && self.wants_warnings && self.count <= 1
        {
            return None;
        }
        let kind =
            if has_too_few { "FB_MISSING_EXPECTED_WARNING" } else { "FB_UNEXPECTED_WARNING" };
        let mut bug = class.bug(kind, self.priority);
        bug.annotations.push(BugAnnotation::string(code.unwrap_or("any bug")));
        if !self.wants_warnings {
            // The original reports one object once per line, and adds the line to it each time.
            let lines = lines.keys().map(|line| BugAnnotation::SourceLine(line.0.clone()));
            bug.annotations.extend(lines);
        } else if !lines.is_empty() {
            let text = format!("Expected {} bugs, saw {}", self.count, lines.len());
            bug.annotations.push(BugAnnotation::string(&text));
        }
        Some(bug)
    }

    /// `countWarnings`: a code that is not known as an abbreviation counts as a type.
    fn matching_lines(&self, code: Option<&str>, warnings: &[Warning]) -> JavaHashMap<Line, ()> {
        let is_abbrev = code.is_some_and(|code| Catalog::get().code(code).is_some());
        let matching = warnings.iter().filter(|warning| {
            let name = if is_abbrev { warning.abbrev } else { warning.kind };
            warning.priority <= self.lowest_priority
                && warning.rank <= self.rank
                && code.is_none_or(|code| code == name)
        });
        let mut lines = JavaHashMap::new();
        lines.extend(matching.flat_map(|w| &w.lines).map(|line| (Line(line.clone()), ())));
        lines
    }
}

fn constant(value: &ElementValue) -> Option<&Constant> {
    if let ElementValue::Constant { value, .. } = value { Some(value) } else { None }
}

fn as_int(constant: &Constant) -> Option<i32> {
    if let Constant::Integer(value) = constant { Some(*value) } else { None }
}


/// The value of the enum `Confidence`.
fn confidence(value: &ElementValue) -> i32 {
    match value {
        ElementValue::Enum { name, .. } => match name.as_str() {
            "HIGH" => HIGH_PRIORITY,
            "MEDIUM" => NORMAL_PRIORITY,
            "IGNORE" => IGNORE_PRIORITY,
            _ => LOW_PRIORITY,
        },
        _ => LOW_PRIORITY,
    }
}
