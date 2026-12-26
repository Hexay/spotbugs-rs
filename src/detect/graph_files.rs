//! Port of `ViewCFG`, which writes the control flow graph of each method to a file for Graphviz.

use std::fmt::Write;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use super::context::{ClassContext, Shared};
use crate::bugs::BugReporter;
use crate::cfg::{Block, Cfg, Edge, EdgeKind, MethodCode, ENTRY, EXIT};
use crate::classfile::reader::Result;
use crate::dataflow::MethodAnalyses;
use crate::java::LINE_END;

/// The new directory for the files. `Some(None)` if it could not be made.
#[derive(Default)]
pub struct Output(Option<Option<PathBuf>>);

impl Output {
    // TODO: log the error.
    fn directory(&mut self) -> Option<&Path> {
        self.0.get_or_insert_with(|| create_temporary_directory().ok()).as_deref()
    }
}

/// `Files.createTempDirectory`
fn create_temporary_directory() -> std::io::Result<PathBuf> {
    let number = RandomState::new().hash_one(std::process::id());
    let directory = std::env::temp_dir().join(format!("cfg-{number}"));
    std::fs::create_dir(&directory).map(|()| directory)
}

pub fn visit(output: &mut Output, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let Some(directory) = output.directory() else { return Ok(()) };
    let name = &class.class_name;
    let directory = directory.join(match name.rsplit_once('.') {
        Some((package, _)) => format!("{package}.{name}"),
        None => name.clone(),
    });
    // TODO: log errors, also those about graphs.
    if std::fs::create_dir(&directory).is_err() {
        return Ok(());
    }
    let mut constants = class.class.constants.clone();
    for method in &class.class.methods {
        let analyses = MethodAnalyses::new(class.class, method, class.shared.knowledge());
        let text = analyses.map(|MethodAnalyses { cfg, .. }| {
            draw(&cfg, &cfg.code.with_added_constants(&mut constants), &method.name)
        });
        let _ = std::fs::write(unused_file(&directory, &method.name), text.unwrap_or_default());
    }
    Ok(())
}

pub fn finish(output: &mut Output, _: &Shared, _: &mut BugReporter) {
    if let Some(directory) = output.directory() {
        let directory = directory.display();
        print!("CFGs generated into directory: {directory}. Please do not forget to delete it.{LINE_END}");
    }
}

fn unused_file(directory: &Path, method: &str) -> PathBuf {
    let base = method.replace('<', "____").replace('>', "");
    let names = std::iter::once(base.clone()).chain((1..).map(|number| format!("{base}{number}")));
    let mut files = names.map(|name| directory.join(name + ".dot"));
    files.find(|file| !file.exists()).expect("there is no end of names")
}

fn draw(cfg: &Cfg, code: &MethodCode, method: &str) -> String {
    let mut text = format!("digraph {method} {{{LINE_END}");
    for id in cfg.blocks() {
        let content = match id {
            ENTRY => " (ENTRY) ".to_owned(),
            EXIT => " (EXIT) ".to_owned(),
            _ => instructions(code, cfg.block(id)),
        };
        let _ = write!(text, "  Node{id} [shape=record label=\"{{{id}{content}}}\"];{LINE_END}");
    }
    for id in cfg.edges() {
        let edge = cfg.edge(id);
        let Edge { source, target, kind, .. } = edge;
        let node = if *kind == EdgeKind::Exit { "Exit" } else { "Node" };
        let _ = write!(text, "  Node{source} -> {node}{target}");
        if let Some(label) = label(cfg, edge) {
            let _ = write!(text, " [shape=plaintext label=\" {label}\"]");
        }
        let _ = write!(text, ";{LINE_END}");
    }
    text + "}" + LINE_END
}

fn instructions(code: &MethodCode, block: &Block) -> String {
    let mut text = String::new();
    for handle in block.handles() {
        let line = code.describe_briefly(handle).to_string().replace(" ->", "");
        let line = match line.rsplit_once(' ') {
            Some((start, number)) if is_number(number) => format!("{start} #{number}"),
            _ => line,
        };
        text += if text.is_empty() { "|" } else { "" };
        text += &line;
        text += "\\l";
    }
    text
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn label(cfg: &Cfg, edge: &Edge) -> Option<String> {
    let thrower = || {
        let thrower = cfg.block(edge.source).thrower;
        thrower.map_or(-1, |handle| cfg.code.position(handle))
    };
    let text = match edge.kind {
        EdgeKind::IfCmp => "True branch",
        EdgeKind::HandledException => return Some(format!("Handled exception for #{}", thrower())),
        EdgeKind::UnhandledException => {
            return Some(format!("Unhandled exception for #{}", thrower()));
        }
        EdgeKind::Return => "Return",
        EdgeKind::Start => "Start",
        EdgeKind::Exit => "Exit",
        EdgeKind::Switch => "Switch case (non-default)",
        EdgeKind::SwitchDefault => "Switch case (default)",
        EdgeKind::Jsr => "JSR statement",
        EdgeKind::Ret => "RET statement",
        EdgeKind::Goto => "GOTO statement",
        EdgeKind::FallThrough => return None,
    };
    Some(text.to_owned())
}
