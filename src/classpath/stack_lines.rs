//! The JDK's own methods in stack traces. The port knows the frames of Java 11; other versions have
//! moved or replaced them. A method is always at its call of the frame above, so the class files of
//! the JDK tell the line.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::JImage;
use crate::classfile::instructions::Instructions;
use crate::classfile::{self, Attribute, ClassFile, Code, Member};
use crate::java::{self, JavaException};

/// Which of several calls it is, by the method and the line in Java 11. Gives the index for the
/// number of calls. `tools/call-lines.sh` lists them.
const AMBIGUOUS: [(&str, u16, fn(usize) -> usize); 8] = [
    ("java.lang.Integer.parseInt", 652, invalid_digit),
    ("java.lang.Long.parseLong", 692, invalid_digit),
    ("java.util.zip.ZipFile.<init>", 158, |_| 0),
    ("java.util.zip.ZipFile.<init>", 187, |_| 1),
    ("com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanStartElement", 1397, |count| count - 1),
    ("com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl$PrologDriver.next", 978, |count| count.saturating_sub(3)),
    ("com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl$PrologDriver.next", 1013, |count| count - 1),
    ("com.sun.org.apache.xerces.internal.impl.XMLEntityManager.setupCurrentEntity", 652, |count| count.saturating_sub(2)),
];

/// Newer versions treat an empty text and a lone sign together with it.
fn invalid_digit(count: usize) -> usize {
    count.saturating_sub(2).min(2)
}

/// Since Java 18, one class does what two did: `Direct...HandleAccessor` calls a hidden frame.
const REFLECTION: [(&str, &str); 2] = [("Method", "invoke"), ("Constructor", "newInstance")];

struct Jdk {
    modules: PathBuf,
    image: OnceLock<Option<JImage>>,
    /// By the frame and the one above.
    known: Mutex<HashMap<(String, String), Option<String>>>,
}

static JDK: OnceLock<Jdk> = OnceLock::new();

/// A stack frame such as `java.base/java.nio.file.Files.newOutputStream(Files.java:220)`.
#[derive(Clone, Copy)]
struct Frame<'a> {
    module: &'a str,
    class: &'a str,
    method: &'a str,
    /// The file, and the line if there is one.
    place: &'a str,
}

struct Call {
    owner: String,
    line: u16,
}

/// Notes the JDK that would run the original, and its version.
pub fn use_jdk(java_home: &Path) {
    let release = std::fs::read_to_string(java_home.join("release")).unwrap_or_default();
    if let Some(version) = release.lines().find_map(|line| line.strip_prefix("JAVA_VERSION=\"")) {
        java::set_version(version);
    }
    let jdk = Jdk {
        modules: java_home.join("lib/modules"),
        image: OnceLock::new(),
        known: Mutex::default(),
    };
    // There is only one per run.
    if JDK.set(jdk).is_ok() {
        JavaException::set_locator(locate);
    }
}

/// Corrects the frames of an exception, innermost first.
fn locate(exception: &str, frames: &mut Vec<String>) {
    let Some(jdk) = JDK.get() else { return };
    REFLECTION.iter().for_each(|(kind, method)| jdk.replace_reflection(kind, method, frames));
    let mut above = format!("{exception}.<init>()");
    frames.retain_mut(|frame| {
        let called = if frame.contains("HandleAccessor.") { hidden_above(frame) } else { above.clone() };
        let Some(located) = jdk.located(frame, called) else { return false };
        above = std::mem::replace(frame, located);
        true
    });
}

fn hidden_above(frame: &str) -> String {
    let class = Frame::parse(frame).map_or("", |frame| frame.class);
    format!("{class}.invokeImpl()")
}

impl Jdk {
    fn class(&self, name: &str) -> Option<ClassFile> {
        let image = self.image.get_or_init(|| JImage::open(&self.modules).ok()).as_ref()?;
        classfile::parse(image.class_bytes(&name.replace('.', "/")).ok()??).ok()
    }

    fn replace_reflection(&self, kind: &str, method: &str, frames: &mut Vec<String>) {
        const PACKAGE: &str = "jdk.internal.reflect";
        let old = ["Native", "Delegating"]
            .map(|way| format!("java.base/{PACKAGE}.{way}{kind}AccessorImpl.{method}"));
        let is_old = |frame: &String| old.iter().any(|old| frame.starts_with(old));
        let Some(first) = frames.iter().position(is_old) else { return };
        let class = format!("Direct{kind}HandleAccessor");
        if self.class(&format!("{PACKAGE}.{class}")).is_some() {
            frames.retain(|frame| !is_old(frame));
            // The line is not one of Java 11, which lacks the class, so it is always looked up.
            frames.insert(first, format!("java.base/{PACKAGE}.{class}.{method}({class}.java:0)"));
        }
    }

    /// `None` if this JDK has no such frame.
    fn located(&self, text: &str, above: String) -> Option<String> {
        let Ok(mut known) = self.known.lock() else { return Some(text.to_owned()) };
        let key = (text.to_owned(), above);
        known.entry(key).or_insert_with_key(|(text, above)| self.locate(text, above)).clone()
    }

    fn locate(&self, text: &str, above: &str) -> Option<String> {
        let unchanged = Some(text.to_owned());
        let Some(frame) = Frame::parse(text).filter(|frame| !frame.module.is_empty()) else {
            return unchanged;
        };
        let Some((file, written)) = frame.place.split_once(':') else { return unchanged };
        let (Some(class), Some(above)) = (self.class(frame.class), Frame::parse(above)) else {
            return unchanged;
        };
        if !class.methods.iter().any(|member| member.name == frame.method) {
            return None;
        }
        let line = written.parse().ok().and_then(|written| frame.line(&class, &above, written));
        let Some(line) = line else { return unchanged };
        let Frame { module, class, method, .. } = frame;
        Some(format!("{module}/{class}.{method}({file}:{line})"))
    }
}

/// Keeps only what fits, if anything does.
fn narrow(calls: &mut Vec<Call>, fits: impl Fn(&Call) -> bool) {
    if calls.iter().any(&fits) {
        calls.retain(fits);
    }
}

impl<'a> Frame<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let (name, place) = text.strip_suffix(')')?.split_once('(')?;
        let (module, name) = name.split_once('/').unwrap_or(("", name));
        let (class, method) = name.rsplit_once('.')?;
        Some(Self { module, class, method, place })
    }

    /// `written` is the line in Java 11.
    fn line(&self, class: &ClassFile, above: &Frame, written: u16) -> Option<u16> {
        let mut calls = calls(class, self.method, above);
        let is_known = calls.iter().any(|call| call.line == written);
        narrow(&mut calls, |call| call.owner == above.class);
        narrow(&mut calls, |call| call.owner != self.class);
        let name = format!("{}.{}", self.class, self.method);
        let known = AMBIGUOUS.iter().find(|(method, line, _)| *method == name && *line == written);
        match known {
            Some((_, _, index)) if !calls.is_empty() => Some(calls[index(calls.len())].line),
            _ if is_known => Some(written),
            _ => calls.iter().map(|call| call.line).min_by_key(|line| line.abs_diff(written)),
        }
    }

    /// Whether a call of a method can lead here.
    fn is_reached_by(&self, owner: &str, name: &str) -> bool {
        // The frames of the object that stands for a lambda are hidden.
        let is_functional =
            owner.starts_with("java/util/function/") || owner == "java/util/concurrent/Callable";
        self.method == name || is_functional && self.method.starts_with("lambda$")
    }
}

fn calls(class: &ClassFile, method: &str, target: &Frame) -> Vec<Call> {
    let methods = class.methods.iter().filter(|member| member.name == method);
    methods.filter_map(Member::code).flat_map(|code| calls_in(class, code, target)).collect()
}

fn calls_in<'a>(
    class: &'a ClassFile,
    code: &'a Code,
    target: &'a Frame,
) -> impl Iterator<Item = Call> + 'a {
    let calls = Instructions::new(&code.bytecode).flatten().filter(|found| found.is_call());
    calls.filter_map(move |call| {
        let called = class.constants.member(call.index()).ok()?;
        if !target.is_reached_by(called.class, called.name) {
            return None;
        }
        Some(Call { owner: called.class.replace('/', "."), line: line_at(code, call.pc)? })
    })
}

fn line_at(code: &Code, pc: usize) -> Option<u16> {
    let tables = code.attributes.iter().filter_map(|attribute| match attribute {
        Attribute::LineNumbers(lines) => Some(lines),
        _ => None,
    });
    let before = tables.flatten().filter(|(start, _)| usize::from(*start) <= pc);
    before.max_by_key(|(start, _)| *start).map(|(_, line)| *line)
}
