//! What the port stands in for: a script in the `bin` of an installation of the original, or a class
//! of its jar, which has started the port itself.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const CORE_JAR: &str = "spotbugs.jar";

struct Starter {
    jar: PathBuf,
    /// Whether `LaunchAppropriateUI` runs and not `FindBugs2`.
    is_launcher: bool,
}

static STARTER: OnceLock<Starter> = OnceLock::new();

/// Notes that a class of this jar has started the port.
pub fn set_starter(jar: &str, class: &str) {
    let starter = Starter { jar: jar.into(), is_launcher: class == "LaunchAppropriateUI" };
    // Only the first can be right.
    let _ = STARTER.set(starter);
}

/// Whether a frame would be on the stack of the original.
pub fn has_frame(frame: &str) -> bool {
    STARTER.get().map_or(true, |starter| {
        starter.is_launcher || !frame.starts_with("edu.umd.cs.findbugs.LaunchAppropriateUI.")
    })
}

fn home() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let home = program.ancestors().nth(2)?;
    home.join("lib").join(CORE_JAR).is_file().then(|| home.to_owned())
}

/// Where the core plugin is: in the jar of the original, otherwise in the port itself.
pub fn core_plugin() -> PathBuf {
    let jar = STARTER.get().map(|starter| starter.jar.clone());
    jar.or_else(|| home().map(|home| home.join("lib").join(CORE_JAR)))
        .unwrap_or_else(|| std::env::current_exe().unwrap_or_default())
}

/// The jars that the original runs with, its own first.
pub fn jars() -> Vec<PathBuf> {
    let mut jars = home().map(|home| jars_in(&home.join("lib"))).unwrap_or_default();
    jars.sort_by_key(|jar| (!jar.ends_with(CORE_JAR), jar.clone()));
    jars
}

/// A plugin that the original would load without being told to.
pub fn plugin() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let user = std::env::var_os(variable).map(|user| Path::new(&user).join(".findbugs"));
    let places = home().into_iter().chain(user);
    let directories = places.flat_map(|home| ["plugin", "optionalPlugin"].map(|name| home.join(name)));
    directories.flat_map(|directory| jars_in(&directory)).next()
}

fn jars_in(directory: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    let is_jar = |path: &PathBuf| path.extension().is_some_and(|extension| extension == "jar");
    entries.map(|entry| entry.path()).filter(is_jar).collect()
}
