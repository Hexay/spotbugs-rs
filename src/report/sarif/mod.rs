//! Port of `SarifBugReporter` and `BugCollectionAnalyser`.

mod json;
mod locations;
mod rules;
mod weaknesses;

use self::json::Json;
use self::locations::Locations;
use self::rules::Rule;
use super::errors::AnalysisError;
use super::xml_report::SPOTBUGS_VERSION;
use super::ErrorLog;
use crate::bugs::{BugCollection, BugInstance, Plugin};
use crate::java::{language, string_hash, table_order, JavaException};
use crate::project::SourceFinder;

const SCHEMA: &str =
    "https://raw.githubusercontent.com/oasis-tcs/sarif-spec/master/Schemata/sarif-schema-2.1.0.json";

pub fn to_sarif(bugs: &BugCollection, errors: &ErrorLog, sources: &SourceFinder) -> String {
    let mut rules: Vec<Rule> = Vec::new();
    let mut results = Vec::new();
    let mut locations = Locations::new(sources);
    for bug in bugs.iter() {
        let known = rules.iter().position(|rule| rule.pattern.kind == bug.pattern.kind);
        let index = known.unwrap_or_else(|| {
            rules.push(Rule::new(bug.pattern));
            rules.len() - 1
        });
        results.push(result(index, &rules[index], bug, &mut locations));
    }
    let taxonomy = weaknesses::taxonomy(rules.iter().map(|rule| rule.pattern.cwe));
    let run = Json::object([
        ("tool", tool(&rules)),
        ("invocations", Json::Array(vec![invocation(errors, bugs, &mut locations)])),
        ("results", Json::Array(results)),
        ("originalUriBaseIds", locations.bases()),
        ("taxonomies", Json::Array(taxonomy.into_iter().collect())),
    ]);
    let log = Json::object([
        ("version", "2.1.0".into()),
        ("$schema", SCHEMA.into()),
        ("runs", Json::Array(vec![run])),
    ]);
    let mut out = String::new();
    log.write(&mut out);
    out
}

fn tool(rules: &[Rule]) -> Json {
    let plugin = Plugin::core();
    let extension = Json::object([
        ("version", SPOTBUGS_VERSION.into()),
        ("name", plugin.id.into()),
        ("shortDescription", Json::message(&plugin.description)),
        ("informationUri", plugin.website.into()),
        ("organization", plugin.provider.into()),
    ]);
    let taxonomy = Json::object([
        ("name", weaknesses::NAME.into()),
        ("guid", weaknesses::taxonomy_guid().into()),
    ]);
    let driver = Json::object([
        ("name", "SpotBugs".into()),
        ("version", SPOTBUGS_VERSION.into()),
        ("language", language().into()),
        ("informationUri", "https://spotbugs.github.io/".into()),
        ("rules", Json::Array(rules.iter().map(Rule::to_json).collect())),
        ("supportedTaxonomies", Json::Array(vec![taxonomy])),
    ]);
    Json::object([("extensions", Json::Array(vec![extension])), ("driver", driver)])
}

fn result(index: usize, rule: &Rule, bug: &BugInstance, locations: &mut Locations) -> Json {
    let message = Json::object([
        ("id", "default".into()),
        ("text", rule.pattern.short_description.as_str().into()),
    ]);
    let level = match bug.rank() {
        ..=9 => "error",
        10..=14 => "warning",
        _ => "note",
    };
    Json::object([
        ("ruleId", rule.pattern.kind.as_str().into()),
        ("ruleIndex", Json::Number(index as i64)),
        ("message", message.with_items("arguments", rule.arguments(bug))),
        ("level", level.into()),
    ])
    .with_items("locations", locations.of_bug(bug).into_iter().collect())
}

/// The code counts every error, unlike the exit code of the program.
fn invocation(errors: &ErrorLog, bugs: &BugCollection, locations: &mut Locations) -> Json {
    let has_errors = errors.iter().len() > 0;
    let has_missing = !errors.missing_classes.is_empty();
    let has_bugs = !bugs.is_empty();
    let flags = [
        (has_errors, 4, "ERROR"),
        (has_missing, 2, "MISSING CLASS"),
        (has_bugs, 1, "BUGS FOUND"),
    ];
    let set = flags.iter().filter(|(is_set, ..)| *is_set);
    let code = set.clone().map(|(_, flag, _)| flag).sum();
    let names: Vec<&str> = set.map(|(.., name)| *name).collect();
    let description = if names.is_empty() { "SUCCESS".to_owned() } else { names.join(",") };
    let missing = has_missing.then(|| {
        let names = errors.missing_classes.join(", ");
        let message = format!("Classes needed for analysis were missing: [{names}]");
        notification("spotbugs-missing-classes", &message, None, locations)
    });
    Json::object([
        ("exitCode", Json::Number(code)),
        ("exitCodeDescription", description.into()),
        ("executionSuccessful", Json::Bool(!has_errors && !has_missing)),
    ])
    .with_items("toolExecutionNotifications", error_notifications(errors, locations))
    .with_items("toolConfigurationNotifications", missing.into_iter().collect())
}

/// In the order of a `HashSet`. That of errors with an exception differs on every run of the
/// original.
fn error_notifications(errors: &ErrorLog, locations: &mut Locations) -> Vec<Json> {
    let all: Vec<&AnalysisError> = errors.iter().collect();
    let hashes: Vec<i32> = all.iter().map(|error| string_hash(&error.message)).collect();
    let order = table_order(&hashes, all.len()).into_iter();
    order
        .map(|index| {
            let id = format!("spotbugs-error-{index}");
            notification(&id, &all[index].message, all[index].exception.as_ref(), locations)
        })
        .collect()
}

fn notification(
    id: &str,
    message: &str,
    exception: Option<&JavaException>,
    locations: &mut Locations,
) -> Json {
    Json::object([
        ("descriptor", Json::object([("id", id.into())])),
        ("message", Json::message(message)),
        ("level", "error".into()),
    ])
    .with("exception", exception.map(|exception| exception_json(exception, locations)))
}

fn exception_json(exception: &JavaException, locations: &mut Locations) -> Json {
    // First, because the order decides that of the source directories.
    let causes = exception.cause.iter().map(|cause| exception_json(cause, locations)).collect();
    let message = Some(exception.message()).filter(|message| !message.is_empty());
    let frames = exception.located_frames();
    let frames = frames.iter().map(|frame| Json::object([("location", locations.of_frame(frame))])).collect();
    let stack = Json::object([("message", Json::message(message.unwrap_or("no message given")))])
        .with_items("frames", frames);
    Json::object([("kind", exception.class().into())])
        .with("message", message.map(Json::from))
        .with("stack", Some(stack))
        .with_items("innerExceptions", causes)
}
