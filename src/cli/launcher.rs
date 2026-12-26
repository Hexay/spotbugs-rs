//! The options of the scripts `bin/spotbugs` and `bin/spotbugs.bat`, which start the original.
//!
//! They may stand anywhere, even after files. The jar alone knows none of them. Where the scripts
//! and the jar disagree about an option that both know, such as `-help`, this follows the jar.

use std::path::{Path, PathBuf};

use super::stop::Result;
use super::Stop;
use crate::project::canonical_path;

/// Names of all system properties that the original reads, a line for each.
const PROPERTIES: &str = include_str!("../../resources/properties.txt");
const LAUNCH_UI: &str = "findbugs.launchUI";

/// What is left for the original, and what the scripts tell the JVM.
#[derive(Default, Debug)]
pub struct Launch {
    pub args: Vec<String>,
    java_home: Option<PathBuf>,
    /// `findbugs.launchUI`
    pub interface: Option<String>,
    /// `GraphicsEnvironment.isHeadless`, as far as the caller tells.
    pub is_headless: bool,
}

impl Launch {
    pub fn new(args: &[String]) -> Result<Self> {
        let mut launch = Self::default();
        let mut is_text = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            // The scripts take a missing argument as an empty one.
            let mut value = || args.next().map_or("", String::as_str);
            match arg.as_str() {
                "-maxHeap" | "-home" => drop(value()),
                "-ea" | "-workHard" => {}
                "-javahome" => launch.java_home = Some(value().into()),
                "-jvmArgs" => {
                    for arg in value().split_whitespace() {
                        launch.virtual_machine_argument(arg)?;
                    }
                }
                "-property" => launch.property(value())?,
                "-debug" => launch.property("findbugs.debug=true")?,
                "-textui" => is_text = true,
                arg if is_definition(arg) => launch.virtual_machine_argument(arg)?,
                arg => launch.args.push(arg.to_owned()),
            }
        }
        if is_text {
            launch.args.insert(0, "-textui".to_owned());
        }
        Ok(launch)
    }

    /// Without the scripts: the jar gets all arguments, and `properties` like `name=value`.
    /// Its own check has found no plugins in `findbugs.home`.
    pub fn of_jar(args: Vec<String>, properties: &[String]) -> Result<Self> {
        let mut launch = Self { args, ..Self::default() };
        let relevant = properties.iter().filter(|property| !property.starts_with("findbugs.home="));
        relevant.into_iter().try_for_each(|property| launch.property(property))?;
        Ok(launch)
    }

    /// Settings of the memory and the like have no effect on what is printed.
    fn virtual_machine_argument(&mut self, arg: &str) -> Result<()> {
        arg.strip_prefix("-D").map_or(Ok(()), |property| self.property(property))
    }

    fn property(&mut self, property: &str) -> Result<()> {
        let (name, value) = property.split_once('=').unwrap_or((property, ""));
        match name {
            LAUNCH_UI => self.interface = Some(value.to_owned()),
            "java.awt.headless" => self.is_headless = value.eq_ignore_ascii_case("true"),
            _ if PROPERTIES.lines().any(|known| known == name) => {
                let message = format!("the system property {name} is not supported");
                return Err(Stop::Unsupported(message));
            }
            _ => {}
        }
        Ok(())
    }

    /// The JDK that would run the original: the one of `-javahome`, of `JAVA_HOME` or of `PATH`.
    pub fn java_home(&self) -> Option<PathBuf> {
        let given = self.java_home.clone();
        given.or_else(|| std::env::var_os("JAVA_HOME").map(PathBuf::from).filter(|home| is_java(home)))
            .or_else(|| {
                let path = std::env::var_os("PATH")?;
                std::env::split_paths(&path).find_map(|directory| java_of(&directory))
            })
    }
}

fn is_definition(arg: &str) -> bool {
    arg.starts_with("-D") && arg.contains('=')
}

fn is_java(home: &Path) -> bool {
    home.join("lib/modules").is_file()
}

/// The JDK whose program, or a link to it, is in a directory.
fn java_of(directory: &Path) -> Option<PathBuf> {
    let program = directory.join(format!("java{}", std::env::consts::EXE_SUFFIX));
    let program = PathBuf::from(canonical_path(&program));
    let home = program.parent()?.parent()?;
    is_java(home).then(|| home.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(args: &[&str]) -> Result<Launch> {
        Launch::new(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn leaves_out_what_is_for_the_virtual_machine() {
        let args = ["-maxHeap", "1500", "-low", "a.jar", "-textui", "-jvmArgs", "-Xss8m -Dx=y", "-ea"];
        assert_eq!(launch(&args).unwrap().args, ["-textui", "-low", "a.jar"]);
        let launch = launch(&["-property", "findbugs.launchUI=textui", "-javahome", "C:/j"]).unwrap();
        assert_eq!(launch.interface.as_deref(), Some("textui"));
        assert_eq!(launch.java_home(), Some("C:/j".into()));
    }

    #[test]
    fn refuses_properties_that_would_change_something() {
        for args in [&["-debug"][..], &["-Dfindbugs.openworld=true"], &["-jvmArgs", "-Dba.verifyIntegrity"]] {
            assert!(matches!(launch(args), Err(Stop::Unsupported(_))), "{args:?}");
        }
        assert!(launch(&["-Dfile.encoding=UTF-8"]).unwrap().args.is_empty());
    }
}
