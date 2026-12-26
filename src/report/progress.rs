//! Port of `TextUIProgressCallback`, which writes to stdout even between the lines of a report.

use crate::java::{JavaException, LINE_END};

const MAX_LENGTH: usize = 79;

const DIVISION: [&str; 3] = [
    "edu.umd.cs.findbugs.TextUIProgressCallback.analyzingClasses(TextUIProgressCallback.java:95)",
    "edu.umd.cs.findbugs.TextUIProgressCallback.startAnalysis(TextUIProgressCallback.java:72)",
    "edu.umd.cs.findbugs.FindBugs2.analyzeApplication(FindBugs2.java:1064)",
];

pub struct Progress {
    is_shown: bool,
    goal: usize,
    count: usize,
    pass: usize,
    pass_count: usize,
}

impl Progress {
    pub fn new(is_shown: bool) -> Self {
        Self { is_shown, goal: 0, count: 0, pass: 0, pass_count: 0 }
    }

    pub fn start_archives(&mut self, count: usize) {
        (self.goal, self.count) = (count, 0);
        self.show_archives();
    }

    pub fn finish_archive(&mut self) {
        self.count += 1;
        self.show_archives();
    }

    pub fn start_passes(&mut self, count: usize) {
        self.pass_count = count;
        self.end_line();
        self.show(&format!("{count} analysis passes to perform"));
    }

    /// Fails without classes, for which the original cannot calculate a percentage.
    pub fn start_pass(&mut self, classes: usize) -> Result<(), JavaException> {
        if self.pass == 0 {
            self.end_line();
        }
        (self.goal, self.count) = (classes, 0);
        if self.is_shown && classes == 0 {
            return Err(JavaException::new("java.lang.ArithmeticException", "/ by zero", &DIVISION));
        }
        self.show_classes();
        Ok(())
    }

    pub fn finish_class(&mut self) {
        self.count += 1;
        self.show_classes();
    }

    pub fn finish_pass(&mut self) {
        self.end_line();
        self.pass += 1;
        if self.pass == self.pass_count && self.is_shown {
            print!("Done with analysis{LINE_END}");
        }
    }

    fn show_archives(&self) {
        self.show(&format!("Scanning archives ({} / {})", self.count, self.goal));
    }

    fn show_classes(&self) {
        let (count, goal) = (self.count, self.goal);
        let percent = count * 100 / goal.max(1);
        let pass = self.pass + 1;
        self.show(&format!("Pass {pass}: Analyzing classes ({count} / {goal}) - {percent:02}% complete"));
    }

    fn show(&self, message: &str) {
        if self.is_shown {
            print!("\r{}", &message[..message.len().min(MAX_LENGTH)]);
        }
    }

    fn end_line(&self) {
        if self.is_shown {
            print!("{LINE_END}");
        }
    }
}
