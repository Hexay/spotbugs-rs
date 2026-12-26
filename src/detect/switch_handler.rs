//! Port of `SwitchHandler`: the switches around an instruction.

/// Where the original puts the default case of a switch that covers all constants of an enum.
const NO_DEFAULT: i64 = i16::MIN as i64;

/// Innermost last. Asking for the next case also drops the switches that are over.
#[derive(Default)]
pub struct Switches(Vec<Switch>);

pub struct Switch {
    pub pc: i64,
    /// The target furthest back in the code, including the default one.
    pub last_target: i64,
    default_case: i64,
    /// Ascending.
    cases: Vec<i64>,
    next: usize,
}

impl Switches {
    /// `targets` are sorted; `enum_size` is that of the enum whose ordinal is tested.
    pub fn enter(
        &mut self,
        pc: i64,
        default_case: i64,
        targets: Vec<i64>,
        enum_size: Option<usize>,
    ) {
        let is_exhaustive = enum_size == Some(targets.len()) && !targets.contains(&default_case);
        let last_target = targets.last().map_or(default_case, |last| default_case.max(*last));
        let mut cases = targets;
        cases.dedup();
        self.0.retain(|outer| pc <= outer.last_case());
        self.0.push(Switch {
            pc,
            last_target,
            default_case: if is_exhaustive { NO_DEFAULT } else { default_case },
            cases,
            next: 0,
        });
    }

    pub fn innermost(&self) -> Option<&Switch> {
        self.0.last()
    }

    pub fn default_case(&self) -> Option<i64> {
        self.innermost().map(|switch| switch.default_case)
    }

    pub fn last_case(&self) -> Option<i64> {
        self.innermost().map(Switch::last_case)
    }

    pub fn is_on_case(&mut self, pc: i64) -> bool {
        self.default_case() != Some(pc) && self.next_case(pc) == Some(pc)
    }

    /// The first case of the innermost switch that does not start before `pc`.
    pub fn next_case(&mut self, pc: i64) -> Option<i64> {
        while let Some(switch) = self.0.last_mut() {
            let next = switch.next_case(pc);
            if next.is_some() || pc <= switch.default_case {
                return next;
            }
            self.0.pop();
        }
        None
    }
}

impl Switch {
    fn next_case(&mut self, pc: i64) -> Option<i64> {
        while self.cases.get(self.next).is_some_and(|case| pc > *case) {
            self.next += 1;
        }
        self.cases.get(self.next).copied()
    }

    fn last_case(&self) -> i64 {
        self.cases.last().copied().unwrap_or(self.pc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_switches_that_are_over() {
        let mut switches = Switches::default();
        switches.enter(0, 40, vec![10, 10, 30], None);
        switches.enter(12, 28, vec![20, 24], None);
        assert!(switches.is_on_case(20));
        assert_eq!(switches.next_case(26), None);
        assert_eq!(switches.next_case(29), Some(30));
        assert_eq!(switches.innermost().map(|switch| switch.pc), Some(0));
    }

    #[test]
    fn has_no_default_after_all_constants() {
        let mut switches = Switches::default();
        switches.enter(0, 40, vec![10, 30], Some(2));
        assert_eq!(switches.default_case(), Some(NO_DEFAULT));
    }
}
