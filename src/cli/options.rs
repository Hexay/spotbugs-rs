//! The options of `TextUICommandLine` and `FindBugsCommandLine`, and `CommandLine.printUsage`.

use std::fmt::Write;

use crate::java::LINE_END;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Switch,
    /// A switch that can be followed by `:part`; the text describes the part.
    WithPart(&'static str),
    /// The text describes the argument.
    WithArgument(&'static str),
}

use Form::{Switch, WithArgument, WithPart};

pub struct OptionInfo {
    pub name: &'static str,
    pub form: Form,
    description: &'static str,
}

struct Group {
    title: &'static str,
    options: &'static [OptionInfo],
}

pub const fn option(name: &'static str, form: Form, description: &'static str) -> OptionInfo {
    OptionInfo { name, form, description }
}

/// Accepted, but left out of the usage text.
const UNLISTED: [&str; 2] = ["-justListOptions", "-outputFile"];

pub const PATH_LIST: &str = if cfg!(windows) { "jar1[;jar2...]" } else { "jar1[:jar2...]" };

const GROUPS: &[Group] = &[
    Group {
        title: "General FindBugs options:",
        options: &[
            option("-project", WithArgument("project"), "analyze given project"),
            option("-home", WithArgument("home directory"), "specify SpotBugs home directory"),
            option("-pluginList", WithArgument(PATH_LIST), "specify list of plugin Jar files to load"),
            option("-effort", WithPart("min|less|default|more|max"), "set analysis effort level"),
            option("-adjustExperimental", Switch, "lower priority of experimental Bug Patterns"),
            option("-workHard", Switch, "ensure analysis effort is at least 'default'"),
            option("-conserveSpace", Switch, "same as -effort:min (for backward compatibility)"),
            option("-showPlugins", Switch, "show list of available detector plugins"),
            option("-userPrefs", WithArgument("filename"), "user preferences file, e.g /path/to/project/.settings/edu.umd.cs.findbugs.core.prefs for Eclipse projects"),
        ],
    },
    Group {
        title: "Output options:",
        options: &[
            option("-justListOptions", Switch, "throw an exception that lists the provided options"),
            option("-timestampNow", Switch, "set timestamp of results to be current time"),
            option("-quiet", Switch, "suppress error messages"),
            option("-longBugCodes", Switch, "report long bug codes"),
            option("-progress", Switch, "display progress in terminal window"),
            option("-release", WithArgument("release name"), "set the release name of the analyzed application"),
            option("-experimental", Switch, "report of any confidence level including experimental bug patterns"),
            option("-low", Switch, "report warnings of any confidence level"),
            option("-medium", Switch, "report only medium and high confidence warnings [default]"),
            option("-high", Switch, "report only high confidence warnings"),
            option("-maxRank", WithArgument("rank"), "only report issues with a bug rank at least as scary as that provided"),
            option("-dontCombineWarnings", Switch, "Don't combine warnings that differ only in line number"),
            option("-sortByClass", Switch, "sort warnings by class"),
            option("-xml", WithPart("withMessages"), "XML output (optionally with messages)"),
            option("-xdocs", Switch, "xdoc XML output to use with Apache Maven"),
            option("-sarif", Switch, "SARIF 2.1.0 output"),
            option("-html", WithPart("stylesheet"), "Generate HTML output (default stylesheet is default.xsl)"),
            option("-emacs", Switch, "Use emacs reporting format"),
            option("-relaxed", Switch, "Relaxed reporting mode (more false positives!)"),
            option("-train", WithPart("outputDir"), "Save training data (experimental); output dir defaults to '.'"),
            option("-useTraining", WithPart("inputDir"), "Use training data (experimental); input dir defaults to '.'"),
            option("-redoAnalysis", WithArgument("filename"), "Redo analysis using configuration from previous analysis"),
            option("-sourceInfo", WithArgument("filename"), "Specify source info file (line numbers for fields/classes)"),
            option("-projectName", WithArgument("project name"), "Descriptive name of project"),
            option("-reanalyze", WithArgument("filename"), "redo analysis in provided file"),
            option("-outputFile", WithArgument("filename"), "Save output in named file"),
            option("-output", WithArgument("filename"), "Save output in named file"),
            option("-nested", WithPart("true|false"), "analyze nested jar/zip archives (default=true)"),
        ],
    },
    Group {
        title: "Output filtering options:",
        options: &[
            option("-bugCategories", WithArgument("cat1[,cat2...]"), "only report bugs in given categories"),
            option("-onlyAnalyze", WithArgument("classes/packages"), "only analyze given classes and packages; end with .* to indicate classes in a package, .- to indicate a package prefix"),
            option("-excludeBugs", WithArgument("baseline bugs"), "exclude bugs that are also reported in the baseline xml output"),
            option("-exclude", WithArgument("filter file"), "exclude bugs matching given filter"),
            option("-include", WithArgument("filter file"), "include only bugs matching given filter"),
            option("-applySuppression", Switch, "Exclude any bugs that match suppression filter loaded from fbp file"),
        ],
    },
    Group {
        title: "Detector (visitor) configuration options:",
        options: &[
            option("-visitors", WithArgument("v1[,v2...]"), "run only named visitors"),
            option("-omitVisitors", WithArgument("v1[,v2...]"), "omit named visitors"),
            option("-chooseVisitors", WithArgument("+v1,-v2,..."), "selectively enable/disable detectors"),
            option("-choosePlugins", WithArgument("+p1,-p2,..."), "selectively enable/disable plugins"),
            option("-adjustPriority", WithArgument("v1=(+[int]|-[int]|[int]|raise|lower|suppress)[,...]"), "adjust the priority of warnings for given detectors (simple or fully qualified class names) or bug patterns, or suppress them completely. [int] sets it to an absolute value. Note that -1 is equivalent to raise, and semantically increases the priority."),
        ],
    },
    Group {
        title: "Project configuration options:",
        options: &[
            option("-auxclasspath", WithArgument("classpath"), "set aux classpath for analysis"),
            option("-auxclasspathFromInput", Switch, "read aux classpath from standard input"),
            option("-auxclasspathFromFile", WithArgument("filepath"), "read aux classpaths from a designated file"),
            option("-sourcepath", WithArgument("source path"), "set source path for analyzed classes"),
            option("-exitcode", Switch, "set exit code of process"),
            option("-noClassOk", Switch, "output empty warning file if no classes are specified"),
            option("-xargs", Switch, "get list of classfiles/jarfiles from standard input rather than command line"),
            option("-analyzeFromFile", WithArgument("filepath"), "get the list of class/jar files from a designated file"),
            option("-bugReporters", WithArgument("name,name2,-name3"), "bug reporter decorators to explicitly enable/disable"),
            option("-printConfiguration", Switch, "print configuration and exit, without running analysis"),
            option("-version", Switch, "print version, check for updates and exit, without running analysis"),
        ],
    },
];

pub fn find(name: &str) -> Option<&'static OptionInfo> {
    all().find(|option| option.name == name)
}

fn all() -> impl Iterator<Item = &'static OptionInfo> {
    GROUPS.iter().flat_map(|group| group.options)
}

impl OptionInfo {
    fn synopsis(&self) -> String {
        match self.form {
            Switch => self.name.to_owned(),
            WithPart(part) => format!("{}[:{part}]", self.name),
            WithArgument(argument) => format!("{} <{argument}>", self.name),
        }
    }
}

/// `CommandLine.printUsage`
pub fn usage() -> String {
    let width = width_of(all());
    let mut out = String::new();
    for group in GROUPS {
        let _ = write!(out, "  {}{LINE_END}", group.title);
        out.push_str(&usage_lines(group.options, &UNLISTED, width));
    }
    out
}

/// The same for a program whose options are in no group.
pub fn usage_of(options: &[OptionInfo], unlisted: &[&str]) -> String {
    usage_lines(options, unlisted, width_of(options.iter()))
}

/// Unlisted options count too.
fn width_of<'a>(options: impl Iterator<Item = &'a OptionInfo>) -> usize {
    options.map(|option| option.synopsis().len()).max().unwrap_or(0) + 1
}

fn usage_lines(options: &[OptionInfo], unlisted: &[&str], width: usize) -> String {
    let listed = options.iter().filter(|option| !unlisted.contains(&option.name));
    listed.map(|o| format!("    {:width$}{}{LINE_END}", o.synopsis(), o.description)).collect()
}
