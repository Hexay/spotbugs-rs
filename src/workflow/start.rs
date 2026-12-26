//! Ports of the scripts in `bin`, as far as they start other programs than SpotBugs itself, and of
//! `workflow/FB`.

use std::path::PathBuf;

use super::dispatch::{class_of_command, class_of_flag, class_of_script, program, Program};
use super::Run;
use crate::cli::{commands_text, version_text, Launch, Stop};
use crate::java::{JavaException, LINE_END};

const PACKAGE: &str = "edu.umd.cs.findbugs";
const FB: &str = "workflow.FB";

/// Options that `spotbugs.bat` keeps for itself, although they only make sense for SpotBugs.
const SWALLOWED: [&str; 5] = ["-textui", "-gui", "-gui1", "-help", "-version"];

/// Below the `main` method that `fb` calls.
const FB_CALLERS: [&str; 6] = [
    "java.base/jdk.internal.reflect.NativeMethodAccessorImpl.invoke0(Native Method)",
    "java.base/jdk.internal.reflect.NativeMethodAccessorImpl.invoke(NativeMethodAccessorImpl.java:62)",
    "java.base/jdk.internal.reflect.DelegatingMethodAccessorImpl.invoke(DelegatingMethodAccessorImpl.java:43)",
    "java.base/java.lang.reflect.Method.invoke(Method.java:566)",
    "edu.umd.cs.findbugs.FindBugsMain.invoke(FindBugsMain.java:59)",
    "edu.umd.cs.findbugs.workflow.FB.main(FB.java:49)",
];

pub enum Start {
    /// It has ended with this exit code.
    Done(i32),
    /// The arguments are for SpotBugs itself.
    Analysis(Vec<String>),
}

/// The name of the executable or an option decides.
pub fn start(args: Vec<String>) -> Start {
    let program = std::env::current_exe().ok().and_then(|path: PathBuf| {
        path.file_stem().map(|stem| stem.to_string_lossy().into_owned())
    });
    let result = match program.as_deref().and_then(class_of_script) {
        Some(FB) => return start_fb(args),
        Some(class) => Launch::new(&[]).and_then(|launch| run(class, &launch, &args)),
        None => match class_of_arguments(&args) {
            Some(class) => start_with_flags(class, &args),
            None => return Start::Analysis(args),
        },
    };
    Start::Done(result.unwrap_or_else(Stop::report))
}

/// The last one counts.
fn class_of_arguments(args: &[String]) -> Option<&'static str> {
    args.iter().filter_map(|arg| class_of_flag(arg)).last()
}

fn start_with_flags(class: &str, args: &[String]) -> Result<i32, Stop> {
    let args: Vec<String> = args.iter().filter(|arg| class_of_flag(arg).is_none()).cloned().collect();
    let mut launch = Launch::new(&args)?;
    let mut args = std::mem::take(&mut launch.args);
    args.retain(|arg| !SWALLOWED.contains(&arg.as_str()));
    run(class, &launch, &args)
}

/// The script `fb`.
fn start_fb(args: Vec<String>) -> Start {
    let launch = match Launch::new(&args) {
        Ok(launch) => launch,
        Err(stop) => return Start::Done(stop.report()),
    };
    let args = &launch.args;
    let first_of_script = args.iter().find(|arg| ["-version", "-help"].contains(&arg.as_str()));
    let command = match first_of_script.map(String::as_str) {
        Some("-version") => return Start::Done(print_version(&["-release".to_owned()])),
        Some(_) => "help",
        None => args.first().map_or("help", String::as_str),
    };
    let rest = args.get(1..).unwrap_or_default();
    Start::Done(match command {
        "-textui" => return Start::Analysis(args.clone()),
        "analyze" => {
            let args = std::iter::once("-textui".to_owned()).chain(rest.iter().cloned());
            return Start::Analysis(args.collect());
        }
        "gui" => return Start::Analysis(vec!["-gui".to_owned()]),
        "help" => Stop::Done(commands_text()).report(),
        "version" => print_version(rest),
        command => match class_of_command(command) {
            Some(class) => {
                run_below(class, &launch, rest, &FB_CALLERS).unwrap_or_else(Stop::report)
            }
            None => {
                let message = format!("Unable to find FindBugs main for {command}");
                let frames = ["edu.umd.cs.findbugs.workflow.FB.main(FB.java:58)"];
                let exception =
                    JavaException::new("java.lang.IllegalArgumentException", &message, &frames);
                eprint!("Exception in thread \"main\" {}", exception.stack_trace());
                1
            }
        },
    })
}

fn run(class: &str, launch: &Launch, args: &[String]) -> Result<i32, Stop> {
    run_below(class, launch, args, &[])
}

fn run_below(
    class: &str,
    launch: &Launch,
    args: &[String],
    callers: &'static [&'static str],
) -> Result<i32, Stop> {
    match program(class) {
        Program::Ported(main) => {
            let run = Run::new(launch, callers)?;
            let result = main(&run, args);
            Ok(run.finish(result))
        }
        Program::Unported => Err(Stop::Unsupported(format!("{class} is not ported"))),
        Program::Missing => {
            let class = format!("{PACKAGE}.{class}");
            // The first line comes from the launcher, which always writes a plain line feed.
            eprintln!("Error: Could not find or load main class {class}");
            eprint!("Caused by: java.lang.ClassNotFoundException: {class}{LINE_END}");
            Ok(1)
        }
    }
}

/// `Version.main`
fn print_version(args: &[String]) -> i32 {
    let text = match args.first().map(String::as_str) {
        None => version_text(false),
        Some("-configuration") => version_text(true),
        Some("-release") => version_text(false).replacen("SpotBugs ", "", 1),
        Some("-plugins") => {
            return Stop::Unsupported("the option -plugins is not ported".to_owned()).report()
        }
        Some(_) => {
            print!("Usage: {PACKAGE}.Version [(-release|-date|-props|-configuration)]{LINE_END}");
            return 1;
        }
    };
    Stop::Done(text).report()
}
