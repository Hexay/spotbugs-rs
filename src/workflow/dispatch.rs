//! Which class the scripts in `bin` start, and what is ported of it.

use super::{
    add_messages, churn, copy_source, filter_bugs, list_info, mine_history, obfuscate, print_bugs,
    print_class, rejar, set_info, treemap, union, update, xpath_find, Main,
};

pub enum Program {
    Ported(Main),
    /// The scripts name classes that SpotBugs does not have any more.
    Missing,
    Unported,
}

/// By the names of the scripts, also those in `deprecated` and `experimental`.
const SCRIPTS: [(&str, &str); 23] = [
    ("addMessages", "AddMessages"),
    ("computeBugHistory", "workflow.Update"),
    ("convertXmlToText", "PrintingBugReporter"),
    ("copyBuggySource", "workflow.CopyBuggySource"),
    ("defectDensity", "workflow.DefectDensity"),
    ("filterBugs", "workflow.Filter"),
    ("findbugs-msv", "workflow.MergeSummarizeAndView"),
    ("listBugDatabaseInfo", "workflow.ListBugDatabaseInfo"),
    ("mineBugHistory", "workflow.MineBugHistory"),
    ("printAppVersion", "workflow.PrintAppVersion"),
    ("printClass", "visitclass.PrintClass"),
    ("rejarForAnalysis", "workflow.RejarClassesForAnalysis"),
    ("setBugDatabaseInfo", "workflow.SetBugDatabaseInfo"),
    ("unionBugs", "workflow.UnionResults"),
    ("xpathFind", "xml.XPathFind"),
    ("bugHistory", "workflow.BugHistory"),
    ("unionResults", "workflow.UnionResults"),
    ("updateBugs", "workflow.Update"),
    ("backdateHistoryUsingSource", "workflow.BackdateHistoryUsingSource"),
    ("churn", "workflow.Churn"),
    ("obfuscate", "workflow.ObfuscateBugs"),
    ("treemapVisualization", "workflow.TreemapVisualization"),
    ("fb", "workflow.FB"),
];

/// By the options of `spotbugs.bat`.
const FLAGS: [(&str, &str); 14] = [
    ("-addMessages", "AddMessages"),
    ("-computeBugHistory", "workflow.Update"),
    ("-xmltotext", "PrintingBugReporter"),
    ("-copyBS", "workflow.CopyBuggySource"),
    ("-defectDensity", "workflow.DefectDensity"),
    ("-filterBugs", "workflow.Filter"),
    ("-listBugDatabaseInfo", "workflow.ListBugDatabaseInfo"),
    ("-mineBugHistory", "workflow.MineBugHistory"),
    ("-printAppVersion", "workflow.PrintAppVersion"),
    ("-printClass", "workflow.PrintClass"),
    ("-rejar", "workflow.RejarClassesForAnalysis"),
    ("-setInfo", "workflow.SetBugDatabaseInfo"),
    ("-unionBugs", "workflow.UnionResults"),
    ("-xpathFind", "workflow.XPathFind"),
];

/// By the commands of `fb` that work on reports.
const COMMANDS: [(&str, &str); 9] = [
    ("addMessages", "AddMessages"),
    ("list", "PrintingBugReporter"),
    ("filter", "workflow.Filter"),
    ("set", "workflow.SetBugDatabaseInfo"),
    ("history", "workflow.MineBugHistory"),
    ("union", "workflow.UnionResults"),
    ("merge", "workflow.Update"),
    ("dis", "visitclass.PrintClass"),
    ("errors", "workflow.ListErrors"),
];

const PROGRAMS: [(&str, Main); 18] = [
    ("workflow.ObfuscateBugs", obfuscate::main),
    ("workflow.Churn", churn::main),
    ("workflow.TreemapVisualization", treemap::main),
    ("visitclass.PrintClass", print_class::main),
    ("AddMessages", add_messages::main),
    ("PrintingBugReporter", print_bugs::main),
    ("workflow.CopyBuggySource", copy_source::main),
    ("workflow.DefectDensity", list_info::density),
    ("workflow.Filter", filter_bugs::main),
    ("workflow.ListBugDatabaseInfo", list_info::list),
    ("workflow.ListErrors", list_info::list_errors),
    ("workflow.MineBugHistory", mine_history::main),
    ("workflow.PrintAppVersion", list_info::print_version),
    ("workflow.RejarClassesForAnalysis", rejar::main),
    ("workflow.SetBugDatabaseInfo", set_info::main),
    ("workflow.UnionResults", union::main),
    ("workflow.Update", update::main),
    ("xml.XPathFind", xpath_find::main),
];

const MISSING: [&str; 5] = [
    "workflow.BackdateHistoryUsingSource",
    "workflow.BugHistory",
    "workflow.MergeSummarizeAndView",
    "workflow.PrintClass",
    "workflow.XPathFind",
];

pub fn class_of_script(name: &str) -> Option<&'static str> {
    let is_same = |script: &str| {
        if cfg!(windows) { script.eq_ignore_ascii_case(name) } else { script == name }
    };
    SCRIPTS.iter().find(|(script, _)| is_same(script)).map(|(_, class)| *class)
}

pub fn class_of_flag(arg: &str) -> Option<&'static str> {
    find(&FLAGS, arg)
}

pub fn class_of_command(name: &str) -> Option<&'static str> {
    find(&COMMANDS, name)
}

/// The class is named without `edu.umd.cs.findbugs`.
pub fn program(class: &str) -> Program {
    match find(&PROGRAMS, class) {
        Some(main) => Program::Ported(main),
        None if MISSING.contains(&class) => Program::Missing,
        None => Program::Unported,
    }
}

fn find<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table.iter().find(|(known, _)| *known == name).map(|(_, value)| *value)
}
