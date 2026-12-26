//! Port of `DumbMethodInvocations`: constant passwords, file names and offsets as arguments.

use super::analyzed_method::argument;
use super::context::ClassContext;
use super::method_context::MethodContext;
use super::string_passthru::LinkedMethods;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::cfg::Loadable;
use crate::classfile::instructions::op;
use crate::classfile::{reader, MemberRef};
use crate::dataflow::Result;

const GET_CONNECTION: MemberRef = MemberRef {
    class: "java/sql/DriverManager",
    name: "getConnection",
    descriptor: "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/sql/Connection;",
};

#[derive(Default)]
pub struct ConstantArguments(Option<Methods>);

struct Methods {
    file_names: LinkedMethods,
    passwords: LinkedMethods,
}

pub fn visit(
    this: &mut ConstantArguments,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> reader::Result<()> {
    let methods = this.0.get_or_insert_with(|| {
        let passthru = &class.shared.string_passthru;
        let connect = MemberId::unresolved(GET_CONNECTION, true);
        Methods {
            file_names: passthru.file_name_methods(),
            passwords: passthru.linked_methods([(connect, 2)]),
        }
    });
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        // TODO: log errors other than skipped methods.
        if methods.analyze(&method, &mut found, bugs).is_ok() {
            std::mem::take(&mut found).report(bugs);
        }
    }
    found.report(bugs);
    Ok(())
}

impl Methods {
    fn analyze(
        &self,
        method: &MethodContext,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let analyses = method.analyses()?;
        let cfg = &analyses.cfg;
        let constants = analyses.constants()?;
        for at in cfg.locations() {
            let instruction = cfg.code.instruction(at.handle);
            let Some(called) = instruction.reference().filter(|_| instruction.is_call()) else {
                continue;
            };
            let frame = constants.at(at)?;
            if !frame.is_valid() {
                continue;
            }
            let line = method.source_line_of(cfg, at);
            let mut report = |bug: BugInstance| found.add(bug, line.clone(), bugs);
            let bug = |kind, priority| method.method_gen_bug(kind, priority, cfg);

            let id = MemberId::unresolved(called, instruction.opcode == op::INVOKESTATIC);
            for index in self.passwords.get(&id).into_iter().flatten() {
                if let Some(Loadable::String(password)) = argument(&frame, called, *index)? {
                    let is_empty = password.is_empty();
                    let kind =
                        if is_empty { "DMI_EMPTY_DB_PASSWORD" } else { "DMI_CONSTANT_DB_PASSWORD" };
                    report(bug(kind, NORMAL_PRIORITY));
                }
            }
            if let Some(kind) = kind_of_substring(called).filter(|_| !id.is_static) {
                if let Some(Loadable::Int(0)) = frame.peek()? {
                    report(bug(kind, NORMAL_PRIORITY));
                }
                continue;
            }
            for index in self.file_names.get(&id).into_iter().flatten() {
                let Some(Loadable::String(name)) = argument(&frame, called, *index)? else {
                    continue;
                };
                if !is_absolute(name) || ["/etc/", "/proc"].iter().any(|p| name.starts_with(p)) {
                    continue;
                }
                let priority = match name {
                    _ if name.starts_with("/tmp") => LOW_PRIORITY,
                    _ if name.contains("/home") => HIGH_PRIORITY,
                    _ => NORMAL_PRIORITY,
                };
                let mut bug = bug("DMI_HARDCODED_ABSOLUTE_FILENAME", priority);
                bug.annotations.push(BugAnnotation::string_with_role(name, "FILE_NAME"));
                report(bug);
            }
        }
        Ok(())
    }
}

fn kind_of_substring(called: MemberRef) -> Option<&'static str> {
    if (called.name, called.descriptor) != ("substring", "(I)Ljava/lang/String;") {
        return None;
    }
    match called.class {
        "java/lang/String" => Some("DMI_USELESS_SUBSTRING"),
        "java/lang/StringBuilder" | "java/lang/StringBuffer" => Some("DMI_MISLEADING_SUBSTRING"),
        _ => None,
    }
}

/// `isAbsoluteFileName`, with `File.isAbsolute` as on Windows.
// TODO: elsewhere a name that starts with `\/` is relative.
fn is_absolute(name: &str) -> bool {
    match name.as_bytes() {
        [b'/', ..] => !name.starts_with("/dev/"),
        [b'\\', b'\\' | b'/', ..] => true,
        [drive, b':', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_absolute;

    #[test]
    fn recognizes_absolute_names() {
        for name in ["/", "/tmp/a", "\\\\server\\share", "c:a"] {
            assert!(is_absolute(name), "{name}");
        }
        for name in ["", "a", "a/b", "\\a", "/dev/null", "1:"] {
            assert!(!is_absolute(name), "{name}");
        }
    }
}
