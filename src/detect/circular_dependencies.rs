//! Port of `FindCircularDependencies`: loops of classes that call each other.
//!
//! The iteration order of the hash maps decides which loops are found and where they start.

use super::context::{ClassContext, Shared};
use crate::bugs::{BugInstance,BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;

type Names = JavaHashMap<String, ()>;

/// The classes that each class calls.
type Graph = JavaHashMap<String, Names>;

pub fn visit(graph: &mut Graph, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let own = &class.class_name;
    for method in class.methods_with_code() {
        for instruction in method.instructions() {
            let instruction = instruction?;
            if !matches!(instruction.opcode, op::INVOKEVIRTUAL..=op::INVOKESTATIC) {
                continue;
            }
            let called = method.member(&instruction)?.class.replace('/', ".");
            let is_related = called == *own
                || own.starts_with(&called) && called.contains('$')
                || called.starts_with(own) && own.contains('$');
            if called.starts_with("java") || is_related {
                continue;
            }
            graph.compute_if_absent(own.clone(), Names::new).insert(called, ());
        }
    }
    Ok(())
}

pub fn report(graph: &mut Graph, shared: &Shared, bugs: &mut BugReporter) {
    let first = |graph: &Graph| graph.keys().next().cloned();
    remove_leaves(graph);
    while let Some(start) = first(graph) {
        let mut path = Vec::new();
        let is_changed = if find_loop(graph, &start, &start, &mut Names::new(), &mut path) {
            bugs.report(describe(&path, shared));
            remove_links(graph, &path)
        } else {
            graph.remove(&start);
            true
        };
        if is_changed {
            remove_leaves(graph);
        }
    }
}

fn describe(path: &[String], shared: &Shared) -> BugInstance {
    let mut bug = BugInstance::new("CD_CIRCULAR_DEPENDENCY", NORMAL_PRIORITY);
    bug.annotations.extend(path.iter().filter_map(|name| shared.class_annotation(name)));
    bug
}

/// Removes classes until each depends on another one in the graph.
fn remove_leaves(graph: &mut Graph) {
    let mut is_changed = true;
    while is_changed {
        is_changed = false;
        let names: Vec<String> = graph.keys().cloned().collect();
        for name in names {
            let Some(dependencies) = graph.get(&name) else { continue };
            let is_gone = |name: &&String| !graph.contains_key(name);
            let gone: Vec<String> = dependencies.keys().filter(is_gone).cloned().collect();
            let is_leaf = gone.len() == dependencies.len();
            is_changed |= is_leaf || !gone.is_empty();
            if is_leaf {
                graph.remove(&name);
            } else if let Some(dependencies) = graph.get_mut(&name) {
                gone.iter().for_each(|name| {
                    dependencies.remove(name);
                });
            }
        }
    }
}

/// Removes the links of a loop; returns whether that turned one of its classes into a leaf.
fn remove_links(graph: &mut Graph, path: &[String]) -> bool {
    let targets = path.iter().cycle().skip(1);
    let mut has_leaf = false;
    for (name, target) in path.iter().zip(targets) {
        if let Some(dependencies) = graph.get_mut(name) {
            dependencies.remove(target);
            has_leaf |= dependencies.is_empty();
        }
    }
    has_leaf
}

fn find_loop(
    graph: &Graph,
    start: &String,
    current: &String,
    visited: &mut Names,
    path: &mut Vec<String>,
) -> bool {
    let Some(dependencies) = graph.get(current) else { return false };
    visited.insert(current.clone(), ());
    path.push(current.clone());
    for name in dependencies.keys() {
        if name == start || !visited.contains_key(name) && find_loop(graph, start, name, visited, path)
        {
            return true;
        }
    }
    path.pop();
    false
}
