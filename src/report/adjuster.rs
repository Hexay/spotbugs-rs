//! Ports of `PriorityAdjuster` and `PriorityAdjustment`.

use std::collections::HashMap;

use crate::bugs::{BugInstance, Catalog, Plugin, HIGH_PRIORITY};

/// Lower than all that a report can show.
const IGNORE_PRIORITY: i32 = 5;
const SUPPRESSED: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adjustment {
    By(i32),
    To(i32),
}

/// Changes by short name of a detector or by type of a bug.
#[derive(Debug, Default)]
pub struct PriorityAdjuster(HashMap<String, Adjustment>);

impl PriorityAdjuster {
    /// Parses `name=change,...` and skips parts that are not of this form, as the original does.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts = HashMap::new();
        for part in text.split(',') {
            let Some((name, value)) = part.split_once('=') else { continue };
            let (name, value) = (name.trim(), value.trim());
            if !name.is_empty() && !value.is_empty() {
                parts.insert(name, value);
            }
        }
        let parsed = parts.into_iter().map(|(name, value)| {
            Ok((find_target(name)?.to_owned(), Adjustment::parse(value)?))
        });
        parsed.collect::<Result<_, String>>().map(Self)
    }

    pub fn adjust(&self, bug: &mut BugInstance) {
        let changes = [bug.detector, Some(bug.pattern.kind.as_str())];
        for change in changes.into_iter().flatten().filter_map(|name| self.0.get(name)) {
            bug.priority = match change {
                Adjustment::By(delta) => bug.priority + delta,
                Adjustment::To(priority) => *priority,
            };
        }
        bug.priority = bug.priority.clamp(HIGH_PRIORITY, IGNORE_PRIORITY);
    }
}

fn find_target(name: &str) -> Result<&str, String> {
    let plugin = Plugin::core();
    if let Some(detector) = plugin.detector_of_class(name).or_else(|| plugin.detector(name)) {
        return Ok(detector.name);
    }
    if Catalog::get().has_pattern(name) {
        return Ok(name);
    }
    Err(format!("Unknown detector or bug pattern: {name}"))
}

impl Adjustment {
    fn parse(value: &str) -> Result<Self, String> {
        let number = |digits: &str| {
            let is_number = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            is_number.then(|| {
                digits.parse::<i32>().map_err(|_| format!("For input string: \"{digits}\""))
            })
        };
        let parsed = match value {
            "raise" => Some(Ok(Self::By(-1))),
            "lower" => Some(Ok(Self::By(1))),
            "suppress" => Some(Ok(Self::By(SUPPRESSED))),
            _ => match (value.strip_prefix('+'), value.strip_prefix('-')) {
                (Some(digits), _) => number(digits).map(|n| n.map(Self::By)),
                (_, Some(digits)) => number(digits).map(|n| n.map(|n| Self::By(-n))),
                _ => number(value).map(|n| n.map(Self::To)),
            },
        };
        parsed.unwrap_or_else(|| {
            Err(format!(
                "Invalid priority adjustment value: {value}. Must be +[integer], -[integer], \
                 [integer] or one of raise|lower|suppress"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_changes() {
        assert_eq!(Adjustment::parse("+2"), Ok(Adjustment::By(2)));
        assert_eq!(Adjustment::parse("3"), Ok(Adjustment::To(3)));
        assert!(Adjustment::parse("-x").is_err());
        assert!(PriorityAdjuster::parse("Nothing=raise").is_err());
        assert!(PriorityAdjuster::parse("Nothing,=raise").unwrap().0.is_empty());
    }

    #[test]
    fn adjusts_by_detector_then_by_type() {
        let changes = "FindFloatMath=1,FL_MATH_USING_FLOAT_PRECISION=lower";
        let mut bug = BugInstance::new("FL_MATH_USING_FLOAT_PRECISION", 3);
        bug.detector = Some("FindFloatMath");
        PriorityAdjuster::parse(changes).unwrap().adjust(&mut bug);
        assert_eq!(bug.priority, 2);
    }
}
