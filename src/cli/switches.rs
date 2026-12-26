//! Port of `handleOption`.

use std::io::BufRead;

use super::arguments::path_entries;
use super::preferences::parse_bool;
use super::stop::{Result, SWITCH_CALLERS};
use super::{Settings, Stop};
use crate::bugs::{
    set_abridged_messages, Plugin, EXP_PRIORITY, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::dataflow::Effort;
use crate::java::{JavaException, LINE_END};
use crate::report::{Format, XmlMode, DEFAULT_STYLESHEET};

impl Settings {
    /// `part` is what follows the name after `:` or `=`.
    pub(super) fn switch(&mut self, name: &'static str, part: &str) -> Result<()> {
        self.remember(name, part);
        match name {
            "-showPlugins" => return Err(Stop::Done(plugin_list())),
            "-experimental" => self.max_priority = EXP_PRIORITY,
            "-low" => self.max_priority = LOW_PRIORITY,
            "-medium" => self.max_priority = NORMAL_PRIORITY,
            "-high" => self.max_priority = HIGH_PRIORITY,
            "-longBugCodes" => self.long_bug_codes = true,
            "-progress" => self.shows_progress = true,
            "-timestampNow" => {
                self.project().timestamp = Some(chrono::Utc::now().timestamp_millis());
            }
            "-dontCombineWarnings" => self.merges_similar = false,
            "-relaxed" => self.is_relaxed = true,
            "-applySuppression" => self.applies_suppressions = true,
            "-quiet" => self.quiet = true,
            "-nested" => self.scans_nested = part.is_empty() || parse_bool(part),
            "-exitcode" => self.exit_code = true,
            "-noClassOk" => self.allows_no_classes = true,
            "-xargs" => self.reads_files_from_input = true,
            "-printConfiguration" => self.prints_configuration = true,
            "-version" => self.prints_version = true,
            "-adjustExperimental" => self.lowers_experimental = true,
            "-conserveSpace" => self.effort = Effort::Min,
            "-train" => self.training_output = Some(directory_or_current(part)),
            "-useTraining" => self.training_input = Some(directory_or_current(part)),
            "-workHard" => self.effort = self.effort.max(Effort::Default),
            "-effort" => {
                self.effort = Effort::by_name(part).ok_or_else(|| {
                    let message = "-effort:<value> must be one of min,default,more,max";
                    Stop::rejected(message.to_owned())
                })?;
            }
            "-auxclasspathFromInput" => {
                for line in self.input_lines()? {
                    path_entries(&line).for_each(|entry| self.project().add_aux_entry(entry));
                }
            }
            "-justListOptions" => {
                let options = self.parsed.iter().map(|(name, value)| format!("{name}={value}"));
                let options = options.collect::<Vec<_>>().join(", ");
                let message = format!("textui options are: {{{options}}}");
                let frame = "edu.umd.cs.findbugs.TextUICommandLine.handleOption(TextUICommandLine.java:432)";
                let exception = JavaException::new("java.lang.RuntimeException", &message, &[frame]);
                return Err(Stop::Uncaught(exception.called_by(&SWITCH_CALLERS)));
            }
            _ => return self.report_switch(name, part),
        }
        Ok(())
    }

    fn report_switch(&mut self, name: &str, part: &str) -> Result<()> {
        match name {
            "-sortByClass" => self.add_report(part, 353, |_| Ok(Format::SortedText)),
            "-emacs" => self.add_report(part, 378, |_| Ok(Format::Emacs)),
            "-xdocs" => self.add_report(part, 398, |_| Ok(Format::XDocs)),
            "-xml" => self.add_report(part, 358, |mode| {
                Ok(Format::Xml(match mode {
                    "" => XmlMode::Plain,
                    "withMessages" => XmlMode::WithMessages,
                    "withAbridgedMessages" => {
                        set_abridged_messages();
                        XmlMode::WithMessages
                    }
                    "minimal" => XmlMode::Minimal,
                    _ => return Err(Stop::rejected(format!("Unknown option: -xml:{mode}"))),
                }))
            }),
            "-sarif" => self.add_report(part, 403, |_| Ok(Format::Sarif)),
            "-html" => self.add_report(part, 390, |stylesheet| {
                let is_remote = ["http:", "https:", "ftp:", "jar:"];
                if is_remote.iter().any(|protocol| stylesheet.starts_with(protocol)) {
                    let reason = format!("the port does not load the stylesheet {stylesheet}");
                    return Err(Stop::Unsupported(reason));
                }
                let name = if stylesheet.is_empty() { DEFAULT_STYLESHEET } else { stylesheet };
                Ok(Format::Html(name.to_owned()))
            }),
            _ => Err(unsupported(name)),
        }
    }

    /// `-xargs` and `-auxclasspathFromInput` both read all of stdin and close it.
    pub(super) fn input_lines(&mut self) -> Result<Vec<String>> {
        if std::mem::replace(&mut self.used_input, true) {
            let reason = "the standard input can only be read by one option";
            return Err(Stop::Unsupported(reason.to_owned()));
        }
        let lines: std::io::Result<Vec<String>> = std::io::stdin().lock().lines().collect();
        lines.map_err(|e| Stop::Unsupported(format!("cannot read the standard input: {e}")))
    }

    pub(super) fn remember(&mut self, name: &'static str, value: &str) {
        match self.parsed.iter_mut().find(|(known, _)| *known == name) {
            Some((_, known)) => value.clone_into(known),
            None => self.parsed.push((name, value.to_owned())),
        }
    }
}

fn directory_or_current(part: &str) -> String {
    if part.is_empty() { ".".to_owned() } else { part.to_owned() }
}

pub(super) fn unsupported(option: &str) -> Stop {
    Stop::Unsupported(format!("option {option} is not ported yet"))
}

fn plugin_list() -> String {
    let plugin = Plugin::core();
    [
        "Available plugins:".to_owned(),
        format!("  {} (default: enabled)", plugin.id),
        format!("    Description: {}", plugin.description),
        format!("    Provider: {}", plugin.provider),
        format!("    Website: {}", plugin.website),
    ]
    .map(|line| line + LINE_END)
    .concat()
}
