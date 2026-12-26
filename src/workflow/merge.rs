//! Port of `Update.mergeCollections`: puts a new version of a report on top of the older ones.

use super::collection::Collection;
use super::matching::{match_bugs, Rules};
use crate::bugs::{BugInstance, History};
use crate::cli::Stop;
use crate::java::{JavaException, LINE_END};

/// Bugs that are gone stay as dead ones.
pub fn merge_collections(old: &Collection, new: Collection, rules: &Rules) -> Result<Collection, Stop> {
    if let Some(dead) = new.bugs.iter().find(|bug| bug.history.is_dead()) {
        let name = format!("{}: {}", dead.pattern.abbrev, dead.pattern.short_description);
        let message = format!("Can't merge bug collections if the newer collection contains dead bugs: {name}");
        let frame = "edu.umd.cs.findbugs.workflow.Update.mergeCollections(Update.java:197)";
        let class = "java.lang.IllegalArgumentException";
        return Err(Stop::Uncaught(JavaException::new(class, &message, &[frame])));
    }
    let mut result = new.without_bugs();
    result.versions = old.versions.clone();
    let mut version = old.current_version();
    version.timestamp = version.known_timestamp();
    result.versions.push(version);
    result.sequence = old.sequence + 1;

    let old_bugs: Vec<&BugInstance> = old.bugs.iter().collect();
    let new_bugs: Vec<&BugInstance> = new.bugs.iter().collect();
    let matches = match_bugs(&old_bugs, &new_bugs, result.sequence, rules);

    let source_files = new.stats.source_files();
    for (bug, is_matched) in old_bugs.iter().zip(matches.is_old_matched) {
        if is_matched {
            continue;
        }
        let mut bug = (*bug).clone();
        if !bug.history.is_dead() {
            let is_class_analyzed = bug.primary_class().is_some_and(|class| {
                source_files.contains(&class.source_lines.source_file)
                    || new.stats.finds_class(&class.class_name)
            });
            bug.history.is_removed_by_change |= is_class_analyzed;
            bug.history.last = old.sequence;
        }
        result.add_unchanged(bug);
    }
    for (bug, known) in new_bugs.iter().zip(matches.old_of_new) {
        let mut bug = (*bug).clone();
        match known.map(|index| &old_bugs[index].history) {
            Some(History { first, is_introduced_by_change, .. }) => {
                bug.history.first = *first;
                bug.history.is_introduced_by_change = *is_introduced_by_change;
            }
            None => {
                bug.history.first = result.sequence;
                let class = bug.primary_class().map(|class| class.class_name.as_str());
                bug.history.is_introduced_by_change |=
                    class.is_some_and(|name| old.stats.finds_class(name));
            }
        }
        let message = bug.message();
        if !result.add_unchanged(bug) {
            print!("Failed to add bug{message}{LINE_END}");
        }
    }
    Ok(result)
}
