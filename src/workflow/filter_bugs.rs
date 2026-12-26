//! Port of `workflow/Filter`: `filterBugs`.

use std::cmp::Ordering;
use std::collections::HashSet;

use super::collection::Collection;
use super::filter_options::{Options, COMMAND_LINE};
use super::sloppy::Renames;
use super::when::Versions;
use super::Run;
use crate::bugs::{BugAnnotation, BugInstance, History, MethodAnnotation, SourceLine};
use crate::cli::Stop;
use crate::java::LINE_END;
use crate::project::SourceFinder;

/// The options with what they mean for a report.
struct Criteria<'a> {
    options: &'a Options,
    first: i64,
    after: i64,
    before: i64,
    last: i64,
    present: i64,
    absent: i64,
    mutated: i64,
    /// Places where one bug came and another one went in the same version.
    mutation_points: HashSet<String>,
    /// Of the report.
    sequence: i64,
    suppressions: Option<crate::filter::Filter>,
    sources: SourceFinder,
    /// Sorted.
    unique: Vec<BugInstance>,
}

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.Filter.main(Filter.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut options = Options::default();
    let files = COMMAND_LINE.parse(run, args, |given| options.handle(run, given))?;
    let line = if files.is_empty() { 700 } else { 702 };
    let mut original = Collection::load(run, files.first().map(String::as_str))
        .map_err(|error| error.uncaught(&main_frame(line)))?;
    let mut result = original.without_bugs();
    result.has_messages = options.is_on("-withMessages");
    let mut criteria = Criteria::new(&options, &original, &result)?;
    if let Some(class) = &options.class {
        result.stats.purge_unmatched(|name| class.finds(name), |name| class.starts(name));
    }
    let trimmed = trim(&options, &original, &mut result)?;

    let (mut passed, mut dropped) = (0, 0);
    for mut bug in std::mem::take(&mut original.bugs) {
        if !criteria.accepts(&bug) || trimmed.is_some_and(|last| bug.history.first > last) {
            dropped += 1;
            continue;
        }
        if trimmed.is_some_and(|last| bug.history.last >= last) {
            bug.history.last = History::NEVER;
            bug.history.is_removed_by_change = false;
        }
        result.add_unchanged(bug);
        passed += 1;
    }
    if options.is_on("-purgeHistory") {
        result.clear_versions();
        result.bugs.iter_mut().for_each(|bug| bug.history = History::default());
    }
    let output = files.get(1).map(String::as_str);
    if output.is_some() {
        print!("{passed} warnings passed through, {dropped} warnings dropped{LINE_END}");
    }
    if options.is_on("-withSource") && !options.is_on("-dontUpdateStats") {
        result.stats.retain_classes(|name| {
            criteria.sources.find(&SourceLine::unknown(name.to_owned(), None)).is_some()
        });
    }
    result.stats.recompute_from_components();
    result.save(run, output, &main_frame(798))?;
    Ok(0)
}

/// Makes a past version the current one. Returns it, unless it is negative.
fn trim(
    options: &Options,
    original: &Collection,
    result: &mut Collection,
) -> Result<Option<i64>, Stop> {
    let Some(when) = options.version("-trimToVersion") else { return Ok(None) };
    let last = Versions::new(original, result).number(when, true);
    let last = last.map_err(|stop| stop.called_by(&[&main_frame(736)]))?;
    result.return_to(last, &main_frame(739))?;
    Ok((last >= 0).then_some(last))
}

impl<'a> Criteria<'a> {
    /// `adjustFilter` and `getReady`
    fn new(options: &'a Options, original: &Collection, result: &Collection) -> Result<Self, Stop> {
        let versions = Versions::new(result, result);
        let number = |name: &str, is_later, line| {
            let adjust = format!("edu.umd.cs.findbugs.workflow.Filter$FilterCommandLine.adjustFilter(Filter.java:{line})");
            let number = versions.number_or_none(options.version(name), is_later);
            number.map_err(|stop| stop.called_by(&[&adjust, &main_frame(713)]))
        };
        let first = number("-first", true, 351)?;
        let mutated = number("-maybeMutated", true, 352)?;
        let mut last = number("-last", true, 353)?;
        let before = number("-before", true, 354)?;
        let after = number("-after", false, 355)?;
        let present = number("-present", true, 356)?;
        let absent = number("-absent", true, 357)?;
        let fixed = number("-fixed", true, 363)?;
        if fixed >= 0 {
            last = fixed - 1;
        }
        let places = |is_wanted: &dyn Fn(&History) -> bool| -> HashSet<String> {
            let bugs = original.bugs.iter().filter(|bug| is_wanted(&bug.history));
            bugs.filter_map(place_of).collect()
        };
        let added = places(&|history| history.first == mutated);
        let removed = places(&|h| h.first != mutated && h.last == mutated.wrapping_sub(1));
        let (sources, _) = SourceFinder::new(&result.project.source_dirs);
        Ok(Self {
            options,
            first,
            after,
            before,
            last,
            present,
            absent,
            mutated,
            mutation_points: added.intersection(&removed).cloned().collect(),
            sequence: original.sequence,
            suppressions: result.project.suppressions.clone(),
            sources,
            unique: Vec::new(),
        })
    }

    fn accepts(&mut self, bug: &BugInstance) -> bool {
        self.matches(bug) != self.options.is_on("-not")
    }

    /// `evaluate`
    fn matches(&mut self, bug: &BugInstance) -> bool {
        self.passes_files(bug)
            && bug.priority <= self.options.priority
            && self.has_wanted_versions(bug)
            && self.has_wanted_parts(bug)
            && self.options.wanted("-sloppyUnique").is_none_or(|wanted| self.is_unique(bug) == wanted)
    }

    fn passes_files(&self, bug: &BugInstance) -> bool {
        let options = self.options;
        options.include.iter().all(|filter| filter.matches(bug, &self.sources))
            && !options.exclude.iter().any(|filter| filter.matches(bug, &self.sources))
            && (options.excluded_hashes.is_empty()
                || !options.excluded_hashes.contains(&bug.instance_hash()))
            && options.hashes.as_ref().is_none_or(|hashes| hashes.contains(&bug.instance_hash()))
    }

    fn has_wanted_versions(&self, bug: &BugInstance) -> bool {
        let options = self.options;
        let has = |name| options.version(name).is_some();
        let History { first, last, .. } = bug.history;
        let duration = if last < 0 { self.sequence } else { last } - first;
        let is_live_at = |now| now >= first && (!bug.history.is_dead() || last >= now);
        !(has("-first") && first != self.first
            || has("-after") && first <= self.after
            || has("-before") && first >= self.before
            || options.duration > 0 && duration > i64::from(options.duration)
            || (has("-last") || has("-fixed")) && (self.last < 0 || last != self.last)
            || has("-present") && !is_live_at(self.present)
            || has("-absent") && is_live_at(self.absent)
            || has("-maybeMutated") && !self.is_mutated(bug))
    }

    fn is_mutated(&self, bug: &BugInstance) -> bool {
        let History { first, last, .. } = bug.history;
        (first == self.mutated || last == self.mutated.wrapping_sub(1))
            && place_of(bug).is_some_and(|place| self.mutation_points.contains(&place))
    }

    fn has_wanted_parts(&self, bug: &BugInstance) -> bool {
        let options = self.options;
        let is = |name, actual| options.wanted(name).is_none_or(|wanted| wanted == actual);
        let history = &bug.history;
        let line = bug.primary_source_line();
        let finds_class = |class: &super::finder::Finder| {
            bug.primary_class().is_some_and(|c| class.finds(&c.class_name))
        };
        is("-hasField", bug.primary_field().is_some())
            && is("-hasLocal", bug.primary_local_variable().is_some())
            && (options.max_rank == i32::MAX || bug.rank() <= options.max_rank)
            && is("-active", !history.is_dead())
            && is("-removedByChange", history.is_removed_by_change)
            && is("-introducedByChange", history.is_introduced_by_change)
            && is("-newCode", !history.is_introduced_by_change && history.first != 0)
            && is("-removedCode", !history.is_removed_by_change && history.is_dead())
            && options.kind.as_ref().is_none_or(|kind| kind.finds(&bug.pattern.kind))
            && options.class.as_ref().is_none_or(finds_class)
            && options.calls.as_ref().is_none_or(|calls| {
                called_method(bug).is_some_and(|m| calls.finds(&m.class_name) || calls.finds(&m.name))
            })
            && (options.categories.is_empty() || options.categories.contains(&bug.pattern.category))
            && is("-hashChanged", !bug.is_hash_consistent())
            && !(options.is_on("-applySuppression")
                && self.suppressions.as_ref().is_some_and(|filter| filter.matches(bug, &self.sources)))
            && is("-knownSource", !line.is_unknown())
            && options.wanted("-withSource").is_none_or(|w| w == self.sources.find(line).is_some())
    }

    /// Remembers the bug if it is.
    fn is_unique(&mut self, bug: &BugInstance) -> bool {
        let compare = |other: &BugInstance| -> Ordering {
            Renames::default().compare_sloppily(other, bug)
        };
        match self.unique.binary_search_by(compare) {
            Ok(_) => false,
            Err(position) => {
                self.unique.insert(position, bug.clone());
                true
            }
        }
    }
}

fn called_method(bug: &BugInstance) -> Option<&MethodAnnotation> {
    bug.annotations.iter().find_map(|annotation| match annotation {
        BugAnnotation::Method(method) if method.role == MethodAnnotation::CALLED_ROLE => Some(method),
        _ => None,
    })
}

/// `getBugLocation`
fn place_of(bug: &BugInstance) -> Option<String> {
    let method = bug.primary_method().cloned().map(BugAnnotation::Method);
    let place = method.or_else(|| bug.primary_field().cloned().map(BugAnnotation::Field));
    place.map(|annotation| annotation.message())
}
