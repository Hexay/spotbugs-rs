//! Ports of `LaunchAppropriateUI`, `CommandLine` and `TextUICommandLine`.
//! An option that is not ported yet is an error, never ignored.

mod arguments;
mod configure;
mod from_java;
mod launch;
mod launcher;
pub mod options;
mod outputs;
mod preferences;
mod settings;
mod stop;
mod switches;

pub use from_java::run_by_java;
pub use launch::{commands_text, version_text};
pub use launcher::Launch;
pub use preferences::Preferences;
pub use settings::Settings;
pub use stop::Stop;

use crate::classpath::use_jdk;
use crate::installation;
use crate::java::JavaException;
use options::Form;
use stop::{Result, DRY_RUN_CALLERS};

enum Argument<'a> {
    /// With what follows `:` or `=`.
    Switch(&'static str, String),
    Option(&'static str, &'a str),
}

/// Files are created here already, as the original creates them while it parses.
pub fn parse(args: &[String]) -> Result<Settings> {
    let launch = Launch::new(args)?;
    if let Some(plugin) = installation::plugin() {
        let message = format!("Java plugins cannot be loaded, such as {}", plugin.display());
        return Err(Stop::Unsupported(message));
    }
    parse_launch(&launch)
}

fn parse_launch(launch: &Launch) -> Result<Settings> {
    let java_home = launch.java_home();
    java_home.iter().for_each(|home| use_jdk(home));
    let args = launch::text_arguments(&launch.args, launch.interface.as_deref())?;
    let (arguments, files) = split(args)?;
    let mut settings = Settings { java_home, ..Settings::default() };
    for argument in arguments {
        match argument {
            Argument::Switch(name, part) => settings.switch(name, &part)?,
            Argument::Option(name, value) => settings.argument(name, value)?,
        }
    }
    files.iter().for_each(|file| settings.project().add_file(file));
    if settings.reads_files_from_input {
        for file in settings.input_lines()? {
            settings.project().add_file(&file);
        }
    }
    settings.configure()?;
    if settings.prints_configuration || settings.prints_version {
        return Err(Stop::Done(launch::version_text(settings.prints_configuration)));
    }
    if settings.project().files.is_empty() {
        return Err(Stop::Help(Some(("WARNING", "No files to be analyzed".to_owned()))));
    }
    Ok(settings)
}

/// The dry run of `expandOptionFiles`. It stops at an option file such as `@options.txt`, because
/// that does not start with `-`, so the original never reads one and takes it for a jar file.
fn split(args: &[String]) -> Result<(Vec<Argument<'_>>, &[String])> {
    let mut arguments = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index).filter(|arg| arg.starts_with('-')) {
        if arg == "-help" || arg == "-h" {
            return Err(Stop::Help(None));
        }
        let (name, part) = split_option(arg);
        let Some(option) = options::find(name) else {
            return Err(illegal_argument(format!("Unknown option: {name}"), 324));
        };
        if let Form::WithArgument(_) = option.form {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(illegal_argument(format!("Option {name} requires an argument"), 330));
            };
            arguments.push(Argument::Option(option.name, value));
        } else {
            arguments.push(Argument::Switch(option.name, part));
        }
        index += 1;
    }
    Ok((arguments, &args[index..]))
}

fn illegal_argument(message: String, line: u32) -> Stop {
    let thrown =
        format!("edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:{line})");
    let exception =
        JavaException::new("java.lang.IllegalArgumentException", &message, &[&thrown]);
    Stop::Uncaught(exception.called_by(&DRY_RUN_CALLERS))
}

/// `CommandLine.splitOption`: a part after `=` keeps the `=`.
pub fn split_option(option: &str) -> (&str, String) {
    let (option, part) = option.split_once(':').unwrap_or((option, ""));
    match option.find('=') {
        Some(i) if part.is_empty() => (&option[..i], option[i..].to_owned()),
        Some(i) => (&option[..i], format!("{}:{part}", &option[i..])),
        None => (option, part.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_all(args: &[&str]) -> Result<Settings> {
        parse(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn splits_options_like_the_original() {
        assert_eq!(split_option("-xml:withMessages=a.xml"), ("-xml", "withMessages=a.xml".into()));
        assert_eq!(split_option("-xml=C:/a.xml"), ("-xml", "=C:/a.xml".into()));
        assert_eq!(split_option("-low"), ("-low", String::new()));
    }

    #[test]
    fn rejects_what_is_not_ported() {
        for args in [&["-gui"][..], &[]] {
            assert!(matches!(parse_all(args), Err(Stop::Unsupported(_))), "{args:?}");
        }
    }

    #[test]
    fn asks_for_help() {
        assert!(matches!(parse_all(&["-textui", "-low"]), Err(Stop::Help(Some(_)))));
        assert!(matches!(parse_all(&["-textui", "-low", "-h"]), Err(Stop::Help(None))));
        for wrong in ["-visitors=x", "-effort:huge", "-xml:x"] {
            let stop = parse_all(&["-textui", wrong, "Nothing", "a.jar"]);
            assert!(matches!(stop, Err(Stop::Help(Some(("SEVERE", _))))), "{wrong}");
        }
    }

    #[test]
    fn handles_options_in_order() {
        let args =
            ["-textui", "-visitors", "FindFloatMath", "-chooseVisitors", "+MutableLock,-FindFloatMath", "a"];
        let names: Vec<_> = parse_all(&args).unwrap().detectors.iter().map(|d| d.name).collect();
        assert_eq!(names, ["MutableLock"]);
    }
}
