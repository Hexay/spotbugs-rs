//! The `StreamFactory` objects of `FindOpenStream`: which instructions create streams.

use super::stream::Stream;
use crate::analysis::Classes;
use crate::cfg::{Instruction, Location, Operand};
use crate::classfile::descriptor::return_type;
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;

const OPEN_STREAM: Option<&str> = Some("OS_OPEN_STREAM");
const OPEN_DATABASE: Option<&str> = Some("ODR_OPEN_DATABASE_RESOURCE");

/// Base class and the subclasses that need not be closed.
const CREATED: [(&str, &[&str]); 5] = [
    (
        "java/io/InputStream",
        &["java/io/ByteArrayInputStream", "java/io/StringBufferInputStream", "java/io/PipedInputStream"],
    ),
    ("java/io/OutputStream", &["java/io/ByteArrayOutputStream", "java/io/PipedOutputStream"]),
    ("java/io/Reader", &["java/io/StringReader", "java/io/CharArrayReader", "java/io/PipedReader"]),
    ("java/io/Writer", &["java/io/StringWriter", "java/io/CharArrayWriter", "java/io/PipedWriter"]),
    ("java/util/zip/ZipFile", &[]),
];

const LOADED: [&str; 4] =
    ["java/io/InputStream", "java/io/Reader", "java/io/OutputStream", "java/io/Writer"];

const PATH: &str = "java/nio/file/Files";
const CONNECTION: &str = "java/sql/Connection";
const MANAGER: &str = "java/sql/DriverManager";

/// Class, name, descriptor and bug type of methods that return a stream. Those without a bug type
/// leave it to someone else to close it.
#[rustfmt::skip]
const RETURNED: [(&str, &str, &str, Option<&str>); 45] = [
    ("java/lang/Class", "getResourceAsStream", "(Ljava/lang/String;)Ljava/io/InputStream;", OPEN_STREAM),
    (PATH, "newInputStream", "(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/io/InputStream;", OPEN_STREAM),
    (PATH, "newOutputStream", "(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/io/OutputStream;", OPEN_STREAM),
    (PATH, "newByteChannel", "(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/nio/channels/SeekableByteChannel;", OPEN_STREAM),
    (PATH, "newByteChannel", "(Ljava/nio/file/Path;Ljava/util/Set;[Ljava/nio/file/attribute/FileAttribute;)Ljava/nio/channels/SeekableByteChannel;", OPEN_STREAM),
    (PATH, "newDirectoryStream", "(Ljava/nio/file/Path;)Ljava/nio/file/DirectoryStream;", OPEN_STREAM),
    (PATH, "newDirectoryStream", "(Ljava/nio/file/Path;Ljava/nio/file/DirectoryStream$Filter;)Ljava/nio/file/DirectoryStream;", OPEN_STREAM),
    (PATH, "newDirectoryStream", "(Ljava/nio/file/Path;Ljava/lang/String;)Ljava/nio/file/DirectoryStream;", OPEN_STREAM),
    (PATH, "newBufferedReader", "(Ljava/nio/file/Path;Ljava/nio/charset/Charset;)Ljava/io/BufferedReader;", OPEN_STREAM),
    (PATH, "newBufferedWriter", "(Ljava/nio/file/Path;Ljava/nio/charset/Charset;[Ljava/nio/file/OpenOption;)Ljava/io/BufferedWriter;", OPEN_STREAM),
    (PATH, "newBufferedReader", "(Ljava/nio/file/Path;)Ljava/io/BufferedReader;", OPEN_STREAM),
    (PATH, "newBufferedWriter", "(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/io/BufferedWriter;", OPEN_STREAM),
    ("java/net/Socket", "getInputStream", "()Ljava/io/InputStream;", None),
    ("java/net/Socket", "getOutputStream", "()Ljava/io/OutputStream;", None),
    ("javax/servlet/ServletRequest", "getInputStream", "()Ljavax/servlet/ServletInputStream;", None),
    ("javax/servlet/ServletRequest", "getReader", "()Ljava/io/BufferedReader;", None),
    ("javax/servlet/ServletResponse", "getOutputStream", "()Ljavax/servlet/ServletOutputStream;", None),
    ("javax/servlet/ServletResponse", "getWriter", "()Ljava/io/PrintWriter;", None),
    ("jakarta/servlet/ServletRequest", "getInputStream", "()Ljakarta/servlet/ServletInputStream;", None),
    ("jakarta/servlet/ServletRequest", "getReader", "()Ljava/io/BufferedReader;", None),
    ("jakarta/servlet/ServletResponse", "getOutputStream", "()Ljakarta/servlet/ServletOutputStream;", None),
    ("jakarta/servlet/ServletResponse", "getWriter", "()Ljava/io/PrintWriter;", None),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;I)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;[I)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;II)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;III)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareStatement", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareCall", "(Ljava/lang/String;)Ljava/sql/CallableStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareCall", "(Ljava/lang/String;II)Ljava/sql/CallableStatement;", OPEN_DATABASE),
    (CONNECTION, "prepareCall", "(Ljava/lang/String;III)Ljava/sql/CallableStatement;", OPEN_DATABASE),
    (MANAGER, "getConnection", "(Ljava/lang/String;)Ljava/sql/Connection;", OPEN_DATABASE),
    (MANAGER, "getConnection", "(Ljava/lang/String;Ljava/util/Properties;)Ljava/sql/Connection;", OPEN_DATABASE),
    (MANAGER, "getConnection", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/sql/Connection;", OPEN_DATABASE),
    ("javax/sql/DataSource", "getConnection", "()Ljava/sql/Connection;", OPEN_DATABASE),
    ("javax/sql/DataSource", "getConnection", "(Ljava/lang/String;Ljava/lang/String;)Ljava/sql/Connection;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "()Ljava/sql/Statement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(II)Ljava/sql/Statement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(III)Ljava/sql/Statement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;I)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;II)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;III)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;[I)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
    (CONNECTION, "createStatement", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/sql/PreparedStatement;", OPEN_DATABASE),
];

/// `isResourceCreation`. A class that cannot be found is no stream.
pub fn created_by(instruction: &Instruction, at: Location, classes: &Classes) -> Option<Stream> {
    let is_a = |class: &str, base: &str| classes.is_known_subtype(class, base).unwrap_or(false);
    match (instruction.opcode, &instruction.operand) {
        (op::NEW, Operand::Class { name, .. }) => {
            let (base, harmless) = CREATED.iter().find(|(base, _)| is_a(name, base))?;
            let mut is_harmless = false;
            for class in harmless.iter() {
                is_harmless = is_harmless || classes.is_known_subtype(name, class).ok()?;
            }
            let bug_type = OPEN_STREAM.filter(|_| !is_harmless);
            Some(Stream {
                bug_type,
                ignores_implicit_exceptions: true,
                ..Stream::new(at, name, base)
            })
        }
        (op::INVOKEVIRTUAL..=op::INVOKEINTERFACE, _) => {
            let called = instruction.member()?;
            let (.., bug_type) = RETURNED.iter().find(|(class, name, descriptor, _)| {
                called.name == *name
                    && called.descriptor == *descriptor
                    && !called.class.starts_with('[')
                    && is_a(&called.class, class)
            })?;
            let class = match class_of(return_type(&called.descriptor))? {
                "java/sql/CallableStatement" => "java/sql/PreparedStatement",
                class => class,
            };
            Some(Stream {
                bug_type: *bug_type,
                ignores_implicit_exceptions: true,
                is_open_on_creation: true,
                ..Stream::new(at, class, class)
            })
        }
        (op::GETSTATIC, _) => {
            let MemberRef { class, name, descriptor } = instruction.reference()?;
            let base = match (class, name, descriptor) {
                ("java/lang/System", "in", "Ljava/io/InputStream;") => "java/io/InputStream",
                ("java/lang/System", "out" | "err", "Ljava/io/PrintStream;") => {
                    "java/io/OutputStream"
                }
                _ => return None,
            };
            Some(Stream {
                ignores_implicit_exceptions: true,
                is_open_on_creation: true,
                ..Stream::new(at, class_of(descriptor)?, base)
            })
        }
        (op::GETFIELD, _) => {
            let class = class_of(instruction.reference()?.descriptor)?;
            let base = LOADED.iter().find(|base| is_a(class, base))?;
            let opened = Some(at).into();
            Some(Stream { is_open_on_creation: true, opened, ..Stream::new(at, class, base) })
        }
        _ => None,
    }
}

pub fn class_of(descriptor: &str) -> Option<&str> {
    descriptor.strip_prefix('L')?.strip_suffix(';')
}
