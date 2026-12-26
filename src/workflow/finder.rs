//! `java.util.regex.Pattern`, as the options of the programs use it.

use crate::cli::Stop;
use crate::java::regex::{Pattern, Subject};

pub struct Finder(Pattern);

impl Finder {
    // TODO: the frames of a PatternSyntaxException.
    pub fn new(pattern: &str) -> Result<Self, Stop> {
        let compiled = Pattern::compile(pattern, 0);
        compiled.map(Self).map_err(|_| {
            Stop::Unsupported(format!("cannot use the regular expression {pattern}"))
        })
    }

    /// A list of alternatives with commas.
    pub fn of_list(patterns: &str) -> Result<Self, Stop> {
        Self::new(&patterns.replace(',', "|"))
    }

    /// `Matcher.find`
    pub fn finds(&self, text: &str) -> bool {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.0.search(&Subject::new(&text), 0).is_ok_and(|groups| groups.is_some())
    }

    /// `Matcher.lookingAt`
    pub fn starts(&self, text: &str) -> bool {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.0.match_at_start(&Subject::new(&text), false).is_ok_and(|groups| groups.is_some())
    }
}
