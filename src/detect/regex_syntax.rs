//! Port of `BadSyntaxForRegularExpression`: malformed regular expressions, and those that are
//! probably meant to be plain text.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, StringAnnotation, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::java::regex;
use crate::stack::{At, Constant, OpcodeStack, SpecialKind};

const OPTIONS: [(i32, &str); 8] = [
    (regex::CANON_EQ, "Pattern.CANON_EQ"),
    (regex::CASE_INSENSITIVE, "Pattern.CASE_INSENSITIVE"),
    (regex::COMMENTS, "Pattern.COMMENTS"),
    (regex::DOTALL, "Pattern.DOTALL"),
    (regex::LITERAL, "Pattern.LITERAL"),
    (regex::MULTILINE, "Pattern.MULTILINE"),
    (regex::UNICODE_CASE, "Pattern.UNICODE_CASE"),
    (regex::UNIX_LINES, "Pattern.UNIX_LINES"),
];

/// A call that takes a regular expression.
struct Use<'a> {
    method: &'a MethodContext<'a>,
    at: &'a At<'a>,
    stack: &'a OpcodeStack,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKESTATIC | op::INVOKEVIRTUAL) {
                continue;
            }
            let called = method.member(&at.instruction)?;
            let call = Use { method: &method, at: &at, stack: &scan.stack };
            let descriptor = called.descriptor;
            let found = match (at.opcode(), called.class, called.name) {
                (op::INVOKESTATIC, "java/util/regex/Pattern", "compile")
                    if descriptor.starts_with("(Ljava/lang/String;I)") =>
                {
                    let flags = match call.constant(0) {
                        Some(Constant::Int(flags)) => flags,
                        _ => 0,
                    };
                    [call.check_syntax(1, flags)?, None]
                }
                (op::INVOKESTATIC, "java/util/regex/Pattern", "compile")
                    if descriptor.starts_with("(Ljava/lang/String;)") =>
                {
                    [call.check_syntax(0, 0)?, None]
                }
                (op::INVOKESTATIC, "java/util/regex/Pattern", "matches") => {
                    [call.check_syntax(1, 0)?, None]
                }
                (op::INVOKEVIRTUAL, "java/lang/String", "replaceAll") => {
                    [call.check_syntax(1, 0)?, call.check_plain(1, true)?]
                }
                (op::INVOKEVIRTUAL, "java/lang/String", "replaceFirst") => {
                    [call.check_syntax(1, 0)?, call.check_plain(1, false)?]
                }
                (op::INVOKEVIRTUAL, "java/lang/String", "matches" | "split") => {
                    [call.check_syntax(0, 0)?, call.check_plain(0, false)?]
                }
                _ => continue,
            };
            found.into_iter().flatten().for_each(|bug| bugs.report(bug));
        }
    }
    Ok(())
}

impl Use<'_> {
    fn constant(&self, depth: usize) -> Option<Constant> {
        if self.stack.depth() <= depth {
            return None;
        }
        self.stack.item(depth).borrow().constant.clone()
    }

    fn text(&self, depth: usize) -> Option<String> {
        match self.constant(depth)? {
            Constant::String(text) => Some(text.to_string()),
            _ => None,
        }
    }

    fn bug(
        &self,
        kind: &str,
        priority: i32,
        texts: impl IntoIterator<Item = BugAnnotation>,
    ) -> Result<BugInstance> {
        let mut bug = self.method.bug(kind, priority);
        bug.annotations.push(self.method.called_method(self.at, self.stack)?);
        bug.annotations.extend(texts);
        let line = self.method.source_line_at(self.at.instruction.pc);
        bug.annotations.push(BugAnnotation::SourceLine(line));
        Ok(bug)
    }

    /// `sawRegExPattern`
    fn check_syntax(&self, depth: usize, flags: i32) -> Result<Option<BugInstance>> {
        let is_separator = self.stack.depth() > depth
            && self.stack.item(depth).borrow().special_kind == SpecialKind::FileSeparatorString;
        if is_separator && flags & regex::LITERAL == 0 {
            let kind = "RE_CANT_USE_FILE_SEPARATOR_AS_REGULAR_EXPRESSION";
            return self.bug(kind, HIGH_PRIORITY, []).map(Some);
        }
        let Some(pattern) = self.text(depth) else { return Ok(None) };
        let Some(mut message) = regex::syntax_error(&pattern, flags) else { return Ok(None) };
        // On Windows a carriage return stays, as in the original.
        if let Some(end) = message.find('\n').filter(|end| *end > 0) {
            message.truncate(end);
        }
        let text = BugAnnotation::string_with_role;
        let mut texts = vec![
            text(&message, StringAnnotation::ERROR_MESSAGE_ROLE),
            text(&pattern, StringAnnotation::REGEX_ROLE),
        ];
        let set = OPTIONS.into_iter().filter(|(flag, _)| flags & flag != 0);
        let options: Vec<&str> = set.map(|(_, name)| name).collect();
        if !options.is_empty() {
            let options = format!("Regex flags: {}", options.join(" | "));
            texts.push(text(&options, StringAnnotation::MESSAGE_ROLE));
        }
        self.bug("RE_BAD_SYNTAX_FOR_REGULAR_EXPRESSION", HIGH_PRIORITY, texts).map(Some)
    }

    /// `singleDotPatternWouldBeSilly`
    fn check_plain(&self, depth: usize, can_mask: bool) -> Result<Option<BugInstance>> {
        let Some(pattern) = self.text(depth) else { return Ok(None) };
        let is_dot = pattern == ".";
        if !is_dot && pattern != "|" {
            return Ok(None);
        }
        let mut priority = HIGH_PRIORITY;
        if can_mask && is_dot {
            priority = NORMAL_PRIORITY;
            let replacement = self.text(0).unwrap_or_default();
            if matches!(&*replacement, "x" | "X" | "-" | "*" | " " | "\\*") {
                return Ok(None);
            }
            if replacement.encode_utf16().count() == 1
                && self.method.method.name.to_lowercase().contains("pass")
            {
                priority = LOW_PRIORITY;
            }
        }
        self.bug("RE_POSSIBLE_UNINTENDED_PATTERN", priority, []).map(Some)
    }
}
