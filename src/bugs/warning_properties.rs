//! Port of `WarningPropertySet`: observations that decide about the priority of a bug.

use super::{BugInstance, EXP_PRIORITY, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjustment {
    None,
    Raise,
    RaiseToAtLeastNormal,
    RaiseToHigh,
    Lower,
    LittleHigher,
    LittleLower,
    AtMostLow,
    AtMostMedium,
    /// Unlike `RaiseToHigh`, not for a false positive.
    PeggedHigh,
    FalsePositive,
}

/// Different properties can have the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarningProperty {
    pub name: &'static str,
    pub adjustment: Adjustment,
}

/// Defines the constants of a Java class with warning properties.
macro_rules! warning_properties {
    ($class:literal; $($id:ident $name:literal $adjustment:ident)*) => {
        $(pub const $id: $crate::bugs::WarningProperty = $crate::bugs::WarningProperty {
            name: concat!($class, ".", $name),
            adjustment: $crate::bugs::Adjustment::$adjustment,
        };)*
    };
}
pub(crate) use warning_properties;

#[derive(Debug, Default)]
pub struct WarningProperties(Vec<(WarningProperty, String)>);

impl WarningProperties {
    pub fn add(&mut self, property: WarningProperty) {
        self.set(property, "true");
    }

    pub fn set(&mut self, property: WarningProperty, value: &str) {
        self.remove(property);
        self.0.push((property, value.to_owned()));
    }

    pub fn remove(&mut self, property: WarningProperty) {
        self.0.retain(|(known, _)| *known != property);
    }

    pub fn contains(&self, property: WarningProperty) -> bool {
        self.0.iter().any(|(known, _)| *known == property)
    }

    fn count(&self, adjustment: Adjustment) -> i32 {
        self.0.iter().filter(|(known, _)| known.adjustment == adjustment).count() as i32
    }

    /// `computePriority`
    fn priority(&self, base: i32) -> i32 {
        let has = |adjustment| self.count(adjustment) > 0;
        let is_false_positive = has(Adjustment::FalsePositive);
        if has(Adjustment::RaiseToHigh) || has(Adjustment::PeggedHigh) && !is_false_positive {
            return HIGH_PRIORITY;
        }
        let mut priority = base + self.count(Adjustment::Lower) + self.count(Adjustment::AtMostLow)
            - self.count(Adjustment::Raise)
            - self.count(Adjustment::RaiseToAtLeastNormal)
            - self.count(Adjustment::PeggedHigh);
        let little = self.count(Adjustment::LittleLower) - self.count(Adjustment::LittleHigher);
        if little >= 3 || priority == HIGH_PRIORITY && little == 2 {
            priority += 1;
        } else if little <= -2 {
            priority -= 1;
        }
        if has(Adjustment::AtMostMedium) {
            priority = priority.max(NORMAL_PRIORITY);
        }
        let is_at_least_normal = has(Adjustment::RaiseToAtLeastNormal);
        if is_false_positive && !is_at_least_normal {
            return EXP_PRIORITY + 1;
        }
        if is_false_positive || has(Adjustment::AtMostLow) {
            return priority.clamp(LOW_PRIORITY, EXP_PRIORITY);
        }
        if is_at_least_normal {
            priority = priority.min(NORMAL_PRIORITY);
        }
        priority.clamp(HIGH_PRIORITY, EXP_PRIORITY)
    }

    /// `decorateBugInstance`. With `-relaxed` the properties don't change the priority.
    pub fn decorate(self, bug: &mut BugInstance, is_relaxed: bool) {
        if !is_relaxed {
            bug.priority = self.priority(bug.priority);
        }
        bug.properties.extend(self.0.into_iter().map(|(property, value)| (property.name, value)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn priority_with(adjustments: &[Adjustment]) -> i32 {
        const NAMES: [&str; 4] = ["a", "b", "c", "d"];
        let mut properties = WarningProperties::default();
        for (name, adjustment) in NAMES.into_iter().zip(adjustments) {
            properties.add(WarningProperty { name, adjustment: *adjustment });
        }
        properties.priority(NORMAL_PRIORITY)
    }

    #[test]
    fn adjusts_priorities() {
        assert_eq!(priority_with(&[]), NORMAL_PRIORITY);
        assert_eq!(priority_with(&[Adjustment::LittleLower; 2]), NORMAL_PRIORITY);
        assert_eq!(priority_with(&[Adjustment::LittleLower; 3]), LOW_PRIORITY);
        assert_eq!(priority_with(&[Adjustment::Raise; 3]), HIGH_PRIORITY);
        assert_eq!(priority_with(&[Adjustment::FalsePositive]), EXP_PRIORITY + 1);
        let pegged = [Adjustment::FalsePositive, Adjustment::RaiseToHigh];
        assert_eq!(priority_with(&pegged), HIGH_PRIORITY);
        let database = [Adjustment::FalsePositive, Adjustment::RaiseToAtLeastNormal];
        assert_eq!(priority_with(&database), LOW_PRIORITY);
    }
}
