//! Port of `FindBugsMessageFormat`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{BugAnnotation, ClassAnnotation};

/// `FindBugsDisplayFeatures`, a global setting there too. It affects all reports of a run.
static ABRIDGED: AtomicBool = AtomicBool::new(false);

/// `-xml:withAbridgedMessages`: names of classes, methods and fields omit the package of the bug.
pub fn set_abridged_messages() {
    ABRIDGED.store(true, Ordering::Relaxed);
}

pub fn has_abridged_messages() -> bool {
    ABRIDGED.load(Ordering::Relaxed)
}

/// Replaces `{N}` and `{N.key}` with the formatted N-th annotation.
pub fn format_message(
    pattern: &str,
    args: &[BugAnnotation],
    primary: Option<&ClassAnnotation>,
) -> String {
    format_with_default(pattern, args, primary, "")
}

/// Uses `default_key` for `{N}`.
pub fn format_with_default(
    pattern: &str,
    args: &[BugAnnotation],
    primary: Option<&ClassAnnotation>,
    default_key: &str,
) -> String {
    let mut result = String::new();
    let mut rest = pattern;
    while let Some((before, tail)) = rest.split_once('{') {
        let (field, tail) = tail.split_once('}').expect("bundled message has matching braces");
        let (number, key) = field.split_once('.').unwrap_or((field, default_key));
        let index: usize = number.parse().expect("bundled message has a numeric field");
        result.push_str(before);
        match args.get(index) {
            Some(arg) => {
                let text = arg.format(key, primary);
                result.push_str(&text.unwrap_or_else(|| format!("\u{BF}{index}.(key={key})?")));
            }
            None => result.push_str(&format!("?>?{index}/{}???", args.len())),
        }
        rest = tail;
    }
    result + rest
}
