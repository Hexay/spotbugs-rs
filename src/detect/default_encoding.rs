//! Port of `DefaultEncodingDetector`.

use super::context::ClassContext;
use crate::analysis::called_classes;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

/// Whose default encoding is always UTF-8.
const JAVA_18: u16 = 62;

/// Class, name and descriptors of methods that use the default encoding.
const METHODS: &[(&str, &str, &[&str])] = &[
    ("java/lang/String", "getBytes", &["()[B"]),
    ("java/lang/String", "<init>", &["([B)V", "([BII)V"]),
    ("java/io/ByteArrayOutputStream", "toString", &["()Ljava/lang/String;"]),
    (
        "java/io/FileReader",
        "<init>",
        &["(Ljava/lang/String;)V", "(Ljava/io/File;)V", "(Ljava/io/FileDescriptor;)V"],
    ),
    (
        "java/io/FileWriter",
        "<init>",
        &[
            "(Ljava/lang/String;)V",
            "(Ljava/lang/String;Z)V",
            "(Ljava/io/File;)V",
            "(Ljava/io/File;Z)V",
            "(Ljava/io/FileDescriptor;)V",
        ],
    ),
    ("java/io/InputStreamReader", "<init>", &["(Ljava/io/InputStream;)V"]),
    ("java/io/OutputStreamWriter", "<init>", &["(Ljava/io/OutputStream;)V"]),
    ("java/io/PrintStream", "<init>", PRINTER),
    ("java/io/PrintWriter", "<init>", PRINTER),
    (
        "java/util/Scanner",
        "<init>",
        &[
            "(Ljava/io/File;)V",
            "(Ljava/io/InputStream;)V",
            "(Ljava/nio/channels/ReadableByteChannel;)V",
        ],
    ),
    (
        "java/util/Formatter",
        "<init>",
        &["(Ljava/lang/String;)V", "(Ljava/io/File;)V", "(Ljava/io/OutputStream;)V"],
    ),
];

const PRINTER: &[&str] = &[
    "(Ljava/io/File;)V",
    "(Ljava/io/OutputStream;)V",
    "(Ljava/io/OutputStream;Z)V",
    "(Ljava/lang/String;)V",
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.major >= JAVA_18 {
        return Ok(());
    }
    let shared = class.shared;
    let called = called_classes(class.class)?;
    let may_fail = shared.classes.has_broken();
    if !METHODS.iter().any(|(owner, _, _)| called.contains(*owner)) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKEVIRTUAL | op::INVOKESPECIAL)
                && !(may_fail && at.opcode() == op::INVOKESTATIC)
            {
                continue;
            }
            let BugAnnotation::Method(called) = method.called_method(&at, &scan.stack)? else {
                continue;
            };
            let owner = called.class_name.replace('.', "/");
            let reference =
                MemberRef { class: &owner, name: &called.name, descriptor: &called.signature };
            let declared =
                shared.stack.members.method(&shared.classes, reference, called.is_static);
            if uses_default_encoding(declared.as_ref().as_ref()) {
                let mut bug = method.bug("DM_DEFAULT_ENCODING", HIGH_PRIORITY);
                bug.annotations.push(BugAnnotation::Method(called));
                found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn uses_default_encoding(method: MemberRef) -> bool {
    METHODS.iter().any(|(class, name, descriptors)| {
        *class == method.class
            && *name == method.name
            && descriptors.contains(&method.descriptor)
    })
}
