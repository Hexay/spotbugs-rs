//! Port of `SourceInfoMap`: the lines of classes and members from a file, for `-sourceInfo`.

use std::collections::HashMap;

use crate::java::JavaException;

pub type Lines = (i32, i32);

/// Without any entry, the lines come from the class files.
#[derive(Default)]
pub struct SourceInfo {
    /// By dotted name.
    classes: HashMap<String, Lines>,
    /// By the dotted name of the class and that of the field.
    fields: HashMap<(String, String), Lines>,
    /// By the dotted name of the class, and the name with the descriptor.
    methods: HashMap<(String, String), Lines>,
}

type Tokens<'a> = dyn Iterator<Item = &'a str> + 'a;

impl SourceInfo {
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty() && self.fields.is_empty() && self.methods.is_empty()
    }

    pub fn of_class(&self, class: &str) -> Option<Lines> {
        self.classes.get(class).copied()
    }

    pub fn of_field(&self, class: &str, name: &str) -> Option<Lines> {
        self.fields.get(&(class.to_owned(), name.to_owned())).copied()
    }

    pub fn of_method(&self, class: &str, name: &str, descriptor: &str) -> Option<Lines> {
        self.methods.get(&(class.to_owned(), format!("{name}{descriptor}"))).copied()
    }

    /// The exception has the frames down to `read`.
    pub fn read(text: &str) -> Result<Self, JavaException> {
        let mut info = Self::default();
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines = text.strip_suffix('\n').unwrap_or(&text);
        for (index, line) in lines.split('\n').enumerate().filter(|_| !text.is_empty()) {
            if index == 0 {
                match version(line) {
                    None => {}
                    Some("1.0") => continue,
                    Some(other) => {
                        let message = format!("Unsupported sourceInfo version {other}");
                        return Err(io_exception(&message, 359));
                    }
                }
            }
            info.add(line).map_err(|failure| match failure {
                Failure::NoToken(line) => {
                    let message =
                        format!("Invalid syntax in source info file at line {}", index + 1);
                    io_exception(&message, 408).caused_by(no_such_element(line))
                }
                Failure::NoNumber(text, line) => number_format(text, line),
            })?;
        }
        Ok(info)
    }

    fn add<'a>(&mut self, line: &'a str) -> Result<(), Failure<'a>> {
        let mut tokens = line.split(',').filter(|token| !token.is_empty());
        let class = next(&mut tokens, 369)?.to_owned();
        let member = next(&mut tokens, 370)?;
        if member.bytes().all(|byte| byte.is_ascii_digit()) {
            let lines = range(member, next(&mut tokens, 373)?, 373)?;
            self.classes.insert(class, lines);
        } else if let Some(end) = member.find('(') {
            let (name, descriptor) = member.split_at(end);
            let name = match name {
                "init^" => "<init>",
                "clinit^" => "<clinit>",
                name => name,
            };
            let lines = range(next(&mut tokens, 389)?, next(&mut tokens, 389)?, 389)?;
            self.methods.insert((class, format!("{name}{descriptor}")), lines);
        } else {
            let lines = range(next(&mut tokens, 397)?, next(&mut tokens, 397)?, 397)?;
            self.fields.insert((class, member.to_owned()), lines);
        }
        Ok(())
    }
}

/// With the line of `read` that asks for what is missing.
enum Failure<'a> {
    NoToken(u32),
    NoNumber(&'a str, u32),
}

/// `parseVersionNumber`
fn version(line: &str) -> Option<&str> {
    let mut words = line.split([' ', '\t']).filter(|word| !word.is_empty());
    let is_version = words.next() == Some("sourceInfo") && words.next() == Some("version");
    words.next().filter(|_| is_version)
}

fn next<'a>(tokens: &mut Tokens<'a>, line: u32) -> Result<&'a str, Failure<'a>> {
    tokens.next().ok_or(Failure::NoToken(line))
}

fn range<'a>(start: &'a str, end: &'a str, line: u32) -> Result<Lines, Failure<'a>> {
    let number = |text: &'a str| text.parse().map_err(|_| Failure::NoNumber(text, line));
    Ok((number(start)?, number(end)?))
}

fn read_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.ba.SourceInfoMap.read(SourceInfoMap.java:{line})")
}

fn io_exception(message: &str, line: u32) -> JavaException {
    JavaException::new("java.io.IOException", message, &[&read_frame(line)])
}

fn no_such_element(line: u32) -> JavaException {
    const NEXT: &str = "java.base/java.util.StringTokenizer.nextToken(StringTokenizer.java:349)";
    JavaException::new("java.util.NoSuchElementException", "", &[NEXT, &read_frame(line)])
}

fn number_format(text: &str, line: u32) -> JavaException {
    let frames = [
        "java.base/java.lang.NumberFormatException.forInputString(NumberFormatException.java:65)",
        "java.base/java.lang.Integer.parseInt(Integer.java:652)",
        "java.base/java.lang.Integer.valueOf(Integer.java:983)",
        "edu.umd.cs.findbugs.ba.SourceInfoMap.createRange(SourceInfoMap.java:454)",
        &read_frame(line),
    ];
    let message = format!("For input string: \"{text}\"");
    JavaException::new("java.lang.NumberFormatException", &message, &frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_of_classes_and_members() {
        let text = "sourceInfo version 1.0\r\na.B,1,9\na.B,x,2,2\na.B,init^()V,3,4\n";
        let info = SourceInfo::read(text).unwrap();
        assert_eq!(info.of_class("a.B"), Some((1, 9)));
        assert_eq!(info.of_field("a.B", "x"), Some((2, 2)));
        assert_eq!(info.of_method("a.B", "<init>", "()V"), Some((3, 4)));
        assert_eq!(info.of_method("a.B", "<init>", "(I)V"), None);
    }

    #[test]
    fn rejects_incomplete_lines() {
        let error = SourceInfo::read("a.B,1,9\na.B,x\n").err().unwrap();
        assert_eq!(error.message(), "Invalid syntax in source info file at line 2");
        assert!(SourceInfo::read("").unwrap().is_empty());
    }
}
