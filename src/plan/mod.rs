//! Port of `ExecutionPlan`: which detectors run in which pass, and in what order.

mod constraints;
mod descriptor_order;

use std::collections::HashSet;

use crate::detect::Detector;
use constraints::{Constraint, Selector, BETWEEN_PASSES, WITHIN_PASS};
use descriptor_order::position;

/// Detectors in the order in which they see a class.
pub type Pass = Vec<&'static Detector>;

pub struct Plan {
    pub passes: Vec<Pass>,
    chosen: Pass,
}

impl Plan {
    /// Panics on a cycle in the constraints.
    pub fn new(chosen: &[&'static Detector]) -> Self {
        Self { passes: arrange(with_required(chosen)), chosen: chosen.to_vec() }
    }

    /// `DetectorFactoryChooser.wasForciblyEnabled`
    pub fn is_forced(&self, detector: &Detector) -> bool {
        !contains(&self.chosen, detector.name)
    }
}

fn arrange(detectors: Pass) -> Vec<Pass> {
    let mut unassigned = detectors.clone();
    let mut passes = Vec::new();
    for members in split(&detectors) {
        remove(&mut unassigned, &members);
        passes.push(members);
    }
    // This may pull detectors into a pass that no constraint has assigned so far.
    for pass in &mut passes {
        *pass = sort(std::mem::take(pass), &unassigned);
        remove(&mut unassigned, pass);
    }
    if passes.is_empty() {
        passes.push(Pass::new());
    }
    let last = passes.last_mut().expect("there is a pass");
    last.extend(by_position(unassigned));
    passes
}

/// Adds the detectors on which the chosen ones depend.
fn with_required(chosen: &[&'static Detector]) -> Pass {
    let mut detectors = chosen.to_vec();
    let constraints = || BETWEEN_PASSES.iter().chain(WITHIN_PASS);
    loop {
        let missing = constraints().find_map(|Constraint { earlier, later }| {
            let Selector::Named(name) = earlier else { return None };
            let is_needed = !contains(&detectors, name) && selects_any(*later, &detectors);
            is_needed.then(|| Detector::by_name(name)).flatten()
        });
        let Some(missing) = missing else { return detectors };
        detectors.push(missing);
    }
}

/// Port of `buildPassList`. Detectors without constraints between passes are left out.
fn split(detectors: &[&'static Detector]) -> Vec<Pass> {
    let mut graph = Graph::new(BETWEEN_PASSES.iter(), detectors);
    let mut passes = Vec::new();
    while !graph.vertices.is_empty() {
        let targets: HashSet<&str> = graph.edges.iter().map(|(_, later)| later.name).collect();
        let (ready, blocked): (Pass, Pass) =
            graph.vertices.iter().copied().partition(|detector| !targets.contains(detector.name));
        assert!(!ready.is_empty(), "cycle in inter-pass ordering constraints");
        graph.edges.retain(|(earlier, _)| !contains(&ready, earlier.name));
        graph.vertices = blocked;
        passes.push(ready);
    }
    passes
}

/// Port of `sortPass`.
fn sort(members: Pass, unassigned: &[&'static Detector]) -> Pass {
    let applicable = WITHIN_PASS.iter().filter(|constraint| {
        selects_any(constraint.earlier, &members) || selects_any(constraint.later, &members)
    });
    let available: Pass = members.iter().chain(unassigned).copied().collect();
    let mut pass = Graph::new(applicable, &available).topological_order();
    let mut rest = members;
    remove(&mut rest, &pass);
    pass.extend(by_position(rest));
    pass
}

#[derive(Default)]
struct Graph {
    vertices: Pass,
    edges: Vec<(&'static Detector, &'static Detector)>,
}

impl Graph {
    /// A detector becomes a vertex even if the other side of its constraint does not run.
    fn new<'a>(
        constraints: impl Iterator<Item = &'a Constraint>,
        detectors: &[&'static Detector],
    ) -> Self {
        let mut graph = Self::default();
        for constraint in constraints {
            let earlier = graph.add_selected(constraint.earlier, detectors);
            let later = graph.add_selected(constraint.later, detectors);
            for source in earlier {
                graph.edges.extend(later.iter().map(|target| (source, *target)));
            }
        }
        graph
    }

    fn add_selected(&mut self, selector: Selector, detectors: &[&'static Detector]) -> Pass {
        let selected: Pass =
            detectors.iter().copied().filter(|detector| selector.selects(detector)).collect();
        for detector in &selected {
            if !contains(&self.vertices, detector.name) {
                self.vertices.push(detector);
            }
        }
        selected
    }

    /// `DepthFirstSearch.topologicalSortIterator`
    fn topological_order(&self) -> Pass {
        let mut finished = Pass::new();
        let mut visited = HashSet::new();
        for vertex in &self.vertices {
            self.finish(vertex, &mut visited, &mut finished);
        }
        finished.reverse();
        finished
    }

    fn finish(
        &self,
        vertex: &'static Detector,
        visited: &mut HashSet<&'static str>,
        finished: &mut Pass,
    ) {
        if visited.insert(vertex.name) {
            for (_, later) in self.edges.iter().filter(|(source, _)| source.name == vertex.name) {
                self.finish(later, visited, finished);
            }
            finished.push(vertex);
        }
    }
}

fn contains(detectors: &[&'static Detector], name: &str) -> bool {
    detectors.iter().any(|detector| detector.name == name)
}

fn selects_any(selector: Selector, detectors: &[&'static Detector]) -> bool {
    detectors.iter().any(|detector| selector.selects(detector))
}

fn remove(detectors: &mut Pass, removed: &[&'static Detector]) {
    detectors.retain(|detector| !contains(removed, detector.name));
}

fn by_position(mut detectors: Pass) -> Pass {
    detectors.sort_by_key(|detector| position(detector.name));
    detectors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bugs::Plugin;
    use crate::detect::DETECTORS;

    fn all_ported() -> Pass {
        DETECTORS.iter().collect()
    }

    fn plan(names: &[&str]) -> Vec<Vec<&'static str>> {
        let chosen: Pass = names.iter().map(|name| Detector::by_name(name).unwrap()).collect();
        let passes = Plan::new(&chosen).passes.into_iter();
        passes.map(|pass| pass.iter().map(|detector| detector.name).collect()).collect()
    }

    #[test]
    fn every_detector_of_the_plugin_is_ported() {
        let names = Plugin::core().detectors.iter().map(|info| info.name);
        let missing: Vec<&str> = names.filter(|name| Detector::by_name(name).is_none()).collect();
        assert_eq!(missing, Vec::<&str>::new());
    }

    #[test]
    fn detectors_without_reports_need_no_other_pass() {
        assert_eq!(plan(&["TestDataflowAnalysis"]), [["TestDataflowAnalysis"]]);
    }

    #[test]
    fn reporting_detectors_pull_in_the_first_pass() {
        let first = vec!["NoteSuppressedWarnings", "FieldItemSummary", "BuildAccessMethodsDatabase"];
        let last = vec!["URLProblems", "WaitInLoop", "FindBugsSummaryStats"];
        assert_eq!(plan(&["FindBugsSummaryStats", "WaitInLoop", "URLProblems"]), [first, last]);
    }

    #[test]
    fn every_ported_detector_runs_once() {
        let passes = Plan::new(&all_ported()).passes;
        let mut names: Vec<&str> = passes.iter().flatten().map(|d| d.name).collect();
        assert_eq!(names.len(), DETECTORS.len());
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), DETECTORS.len());
    }
}
