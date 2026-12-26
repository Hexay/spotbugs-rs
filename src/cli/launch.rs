//! Ports of `LaunchAppropriateUI`, `ShowHelp` and `Version`.

use super::stop::{Result, GENERAL_OPTIONS};
use super::{Launch, Stop};
use crate::bugs::Plugin;
use crate::installation;
use crate::java::{file_uri, LINE_END};

const VERSION: &str = "4.10.5";

/// The first argument can name the user interface; returns the others for the text one.
/// Otherwise `findbugs.launchUI` can. Without a screen the original only has the text one, even for
/// `-version`.
pub fn text_arguments(launch: &Launch) -> Result<&[String]> {
    let args = &launch.args[..];
    let is_text = |arg: &String| {
        arg == "-output" || arg == "-xml" || arg.ends_with(".class") || arg.ends_with(".jar")
    };
    match args.first().map(String::as_str) {
        Some("-textui") => Ok(&args[1..]),
        Some("-version" | "-help") if launch.is_headless => Ok(&args[1..]),
        Some("-version") => Err(release_text()),
        Some("-help") => Err(Stop::Done(commands_text())),
        Some("-gui" | "-gui1" | "-gui2") => Err(no_window()),
        _ if launch.is_headless => Ok(args),
        _ => match launch.interface.as_deref() {
            Some("textui" | "0") => Ok(args),
            Some("version" | "1001") => Err(release_text()),
            Some("help" | "1000") => Err(Stop::Done(commands_text())),
            None if args.iter().any(is_text) => Ok(args),
            _ => Err(no_window()),
        },
    }
}

fn release_text() -> Stop {
    Stop::Done(format!("{VERSION}{LINE_END}"))
}

fn no_window() -> Stop {
    Stop::Unsupported("there is no graphical user interface; use -textui".to_owned())
}

/// `ShowHelp.main`
pub fn commands_text() -> String {
    let mut lines = vec![
        format!("SpotBugs version {VERSION}, https://spotbugs.github.io/"),
        "Command line options".to_owned(),
    ];
    let mut commands: Vec<_> = Plugin::core().commands.iter().collect();
    commands.sort_by_key(|command| (command.kind, command.name));
    for command in commands {
        let (name, kind) = (command.name, command.kind);
        lines.push(format!("fb {name:<12} {kind:<12} {}", command.description));
    }
    lines.push(String::new());
    lines.extend(GENERAL_OPTIONS.map(str::to_owned));
    lines.iter().map(|line| format!("{line}{LINE_END}")).collect()
}

/// `Version.printVersion`
pub fn version_text(shows_configuration: bool) -> String {
    let mut lines = vec![format!("SpotBugs {VERSION}")];
    if shows_configuration {
        let plugin = Plugin::core();
        let place = file_uri(&installation::core_plugin().display().to_string());
        lines.push(format!("Plugin {}, version {VERSION}, loaded from {place}", plugin.id));
        let states =
            ["is core plugin", "is initial plugin", "is enabled by default", "is globally enabled"];
        lines.extend(states.map(|state| format!("  {state}")));
        lines.extend(plugin.detectors.iter().map(|detector| format!("  detector {}", detector.name)));
        lines.push(String::new());
    }
    lines.iter().map(|line| format!("{line}{LINE_END}")).collect()
}
