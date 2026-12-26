//! Port of `ClassScreener`: which classes `-onlyAnalyze` lets through.

use fancy_regex::Regex;

const SEPARATOR: &str = r"[/\\]";
const START: &str = r"(?:^|[/\\])";

/// Lets everything through as long as nothing was added.
#[derive(Default)]
pub struct ClassScreener {
    included: Vec<Regex>,
    excluded: Vec<Regex>,
}

impl ClassScreener {
    /// Adds a class, all classes of a package (`a.b.*`) or below one (`a.b.-`); `!` excludes them.
    pub fn add(&mut self, item: &str) -> Result<(), String> {
        let (item, list) = match item.strip_prefix('!') {
            Some(item) => (item, &mut self.excluded),
            None => (item, &mut self.included),
        };
        let regex = if let Some(prefix) = item.strip_suffix(".-") {
            format!("{START}{}{SEPARATOR}", dots_to_regex(prefix))
        } else if let Some(package) = item.strip_suffix(".*") {
            format!(r"{START}{}{SEPARATOR}[^./\\]+.class$", dots_to_regex(package))
        } else {
            format!("{START}{}.class$", dots_to_regex(item))
        };
        list.push(Regex::new(&regex).map_err(|e| format!("{item}: {e}"))?);
        Ok(())
    }

    pub fn is_vacuous(&self) -> bool {
        self.included.is_empty() && self.excluded.is_empty()
    }

    /// `name` is slashed or dotted.
    pub fn matches(&self, name: &str) -> bool {
        let resource = format!("{}.class", name.replace('.', "/"));
        let finds = |regex: &Regex| regex.is_match(&resource).unwrap_or(false);
        !self.excluded.iter().any(finds)
            && (self.included.is_empty() || self.included.iter().any(finds))
    }
}

fn dots_to_regex(name: &str) -> String {
    name.replace('$', "\\$").replace('.', SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::ClassScreener;

    #[test]
    fn screens_classes_packages_and_prefixes() {
        let screener = |items: &[&str]| {
            let mut screener = ClassScreener::default();
            items.iter().for_each(|item| screener.add(item).unwrap());
            screener
        };
        assert!(screener(&[]).is_vacuous());
        assert!(screener(&["A"]).matches("p/A"));
        assert!(!screener(&["p.A"]).matches("p/A$B"));
        assert!(screener(&["p.*"]).matches("p.A") && !screener(&["p.*"]).matches("p.q.A"));
        assert!(!screener(&["p.-", "!p.q.*"]).matches("p.q.A"));
    }
}
