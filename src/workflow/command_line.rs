//! Port of `CommandLine.parse` for programs with their own options.

use std::ops::RangeInclusive;

use super::Run;
use crate::cli::options::{usage_of, Form, OptionInfo};
use crate::cli::{split_option, Stop};
use crate::java::{JavaException, LINE_END};

pub struct CommandLine {
    pub usage: &'static str,
    pub options: &'static [OptionInfo],
    pub unlisted: &'static [&'static str],
    /// How many files the original wants.
    pub files: RangeInclusive<usize>,
    /// The frames below `parse`.
    pub callers: &'static [&'static str],
}

pub enum Given<'a> {
    /// With what follows `:` or `=`.
    Switch(&'static str, String),
    Option(&'static str, &'a str),
}

const PARSE: &str = "edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:";

impl CommandLine {
    /// Returns the files. An exception of `handle` has the frames down to the handler.
    pub fn parse<'a>(
        &self,
        run: &Run,
        args: &'a [String],
        mut handle: impl FnMut(Given<'a>) -> Result<(), Stop>,
    ) -> Result<&'a [String], Stop> {
        match self.split(args, &mut handle) {
            Ok(Some(files)) if self.files.contains(&files.len()) => Ok(files),
            Ok(Some(files)) => {
                let (min, max) = (self.files.start(), self.files.end());
                let found = files.len();
                Err(self.explain(&format!("Expected {min}...{max} file arguments, found {found}{LINE_END}")))
            }
            Ok(None) => Err(self.explain("")),
            Err(Stop::Uncaught(exception)) => {
                let exception =
                    exception.called_by(&[&format!("{PARSE}266)")]).called_by(self.callers);
                eprint!("{}", run.trace(exception));
                Err(self.explain(""))
            }
            Err(stop) => Err(stop),
        }
    }

    /// `None` if there is a request for help.
    fn split<'a>(
        &self,
        args: &'a [String],
        handle: &mut impl FnMut(Given<'a>) -> Result<(), Stop>,
    ) -> Result<Option<&'a [String]>, Stop> {
        let mut index = 0;
        while let Some(arg) = args.get(index).filter(|arg| arg.starts_with('-')) {
            if arg == "-help" || arg == "-h" {
                return Ok(None);
            }
            let (name, part) = split_option(arg);
            let Some(option) = self.options.iter().find(|option| option.name == name) else {
                return Err(illegal(format!("Unknown option: {name}"), 324));
            };
            let (given, line) = if let Form::WithArgument(_) = option.form {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(illegal(format!("Option {name} requires an argument"), 330));
                };
                (Given::Option(option.name, value), 334)
            } else {
                (Given::Switch(option.name, part), 339)
            };
            handle(given).map_err(|stop| below_parse(stop, line))?;
            index += 1;
        }
        Ok(Some(&args[index..]))
    }

    /// Prints the usage.
    fn explain(&self, reason: &str) -> Stop {
        let options = usage_of(self.options, self.unlisted);
        print!("{}{LINE_END}{reason}Options:{LINE_END}{options}", self.usage);
        Stop::Exit(1, String::new())
    }
}

fn illegal(message: String, line: u32) -> Stop {
    let exception = JavaException::new("java.lang.IllegalArgumentException", &message, &[]);
    below_parse(Stop::Uncaught(exception), line)
}

fn below_parse(stop: Stop, line: u32) -> Stop {
    stop.called_by(&[&format!("{PARSE}{line})"), &format!("{PARSE}301)")])
}

/// `Integer.parseInt` in a frame of the program.
pub fn parse_int(text: &str, caller: &str) -> Result<i32, Stop> {
    parse_with(text, caller, ["Integer", "parseInt", "652", "770"])
}

fn parse_with<T: std::str::FromStr>(text: &str, caller: &str, method: [&str; 4]) -> Result<T, Stop> {
    let [class, name, inner, outer] = method;
    text.parse().map_err(|_| {
        let first = text.trim_start_matches(['+', '-']);
        if text.is_empty() || first.is_empty() || first.bytes().all(|b| b.is_ascii_digit()) {
            let reason = format!("the frames of the exception for the number \"{text}\" are not ported");
            return Stop::Unsupported(reason);
        }
        let frames = [
            "java.base/java.lang.NumberFormatException.forInputString(NumberFormatException.java:65)",
            &format!("java.base/java.lang.{class}.{name}({class}.java:{inner})"),
            &format!("java.base/java.lang.{class}.{name}({class}.java:{outer})"),
            caller,
        ];
        let message = format!("For input string: \"{text}\"");
        Stop::Uncaught(JavaException::new("java.lang.NumberFormatException", &message, &frames))
    })
}
