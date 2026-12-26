//! Port of `FindBugsSummaryStats`.

use std::collections::HashSet;

use super::context::ClassContext;
use crate::bugs::BugReporter;
use crate::classfile::reader::Result;
use crate::classfile::Attribute;
use crate::report::ProjectStats;

const ACC_INTERFACE: u16 = 0x0200;

pub fn visit(stats: &mut ProjectStats, context: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let class = context.class;
    if !context.shared.classes.is_app_class(&class.name) {
        return Ok(());
    }
    let codes = || class.methods.iter().filter_map(|m| m.code());
    let line_tables = || {
        codes().flat_map(|c| &c.attributes).filter_map(|a| match a {
            Attribute::LineNumbers(lines) => Some(lines),
            _ => None,
        })
    };
    let lines: HashSet<u16> = line_tables().flatten().map(|(_, line)| *line).collect();
    let body = if lines.is_empty() {
        codes().map(|c| c.bytecode.len()).sum::<usize>() / 10
    } else {
        lines.len()
    };
    let source = class.attributes.iter().find_map(|a| match a {
        Attribute::SourceFile(name) => Some(name.as_str()),
        _ => None,
    });
    stats.add_class(
        &class.name.replace('/', "."),
        source.unwrap_or("<Unknown>"),
        class.access & ACC_INTERFACE != 0,
        1 + class.methods.len() + class.fields.len() + body,
    );
    Ok(())
}
