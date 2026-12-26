//! The other end of `java/edu/umd/cs/findbugs/NativePort.java`, with which the jar of the original
//! starts the port.

use super::stop::Result;
use super::{parse_launch, Launch, Settings, Stop};
use crate::classpath::JImage;
use crate::installation;
use crate::report::{is_reliable, Format};

const OPTION: &str = "--run-by-java";
/// The original does the work then.
const REFUSED: i32 = 113;

/// Runs an analysis if the arguments are those of `NativePort`.
pub fn run_by_java(args: &[String], run: impl Fn(Settings) -> Result<i32>) -> Option<i32> {
    let [option, file] = args else { return None };
    if option != OPTION {
        return None;
    }
    let settings = std::fs::read_to_string(file).ok().and_then(|request| read(&request));
    Some(match settings {
        None | Some(Err(Stop::Unsupported(_))) => REFUSED,
        Some(Ok(settings)) if !can_finish(&settings) => REFUSED,
        Some(settings) => settings.and_then(run).unwrap_or_else(Stop::report),
    })
}

/// Nothing if the request is malformed.
fn read(request: &str) -> Option<Result<Settings>> {
    let mut parts = request.split('\0').map(str::to_owned);
    let (jar, class, count) = (parts.next()?, parts.next()?, parts.next()?.parse().ok()?);
    installation::set_starter(&jar, &class);
    let properties: Vec<String> = parts.by_ref().take(count).collect();
    let mut args: Vec<String> = parts.collect();
    if class == "FindBugs2" {
        args.insert(0, "-textui".to_owned());
    }
    Some(Launch::of_jar(args, &properties).and_then(|launch| parse_launch(&launch)))
}

/// Finds what would only fail during the analysis, when it is too late for the original.
fn can_finish(settings: &Settings) -> bool {
    let has_reliable_reports = settings.reports.iter().all(|report| match &report.format {
        Format::Html(stylesheet) => is_reliable(stylesheet),
        _ => true,
    });
    let image = settings.java_home.as_ref().map(|home| JImage::open(&home.join("lib/modules")));
    has_reliable_reports && matches!(image, Some(Ok(image)) if !image.is_compressed())
}
