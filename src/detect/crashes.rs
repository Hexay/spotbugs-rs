//! Exceptions that detectors of the original don't catch. They end the visit of a class.

use crate::classfile::reader::{self, ParseError};
use crate::dataflow::{AnalysisError, Result};
use crate::java::JavaException;

/// Below `BetterVisitor.visitCode` in a `BytecodeScanningDetector`.
const CODE_CALLERS: [&str; 7] = [
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.visitCode(PreorderVisitor.java:252)",
    "edu.umd.cs.findbugs.bcel.OpcodeStackDetector.visitCode(OpcodeStackDetector.java:65)",
    "org.apache.bcel.classfile.Code.accept(Code.java:156)",
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.doVisitMethod(PreorderVisitor.java:324)",
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.visitJavaClass(PreorderVisitor.java:407)",
    "org.apache.bcel.classfile.JavaClass.accept(JavaClass.java:264)",
    "edu.umd.cs.findbugs.BytecodeScanningDetector.visitClassContext(BytecodeScanningDetector.java:38)",
];
const ADAPTER: &str =
    "edu.umd.cs.findbugs.DetectorToDetector2Adapter.visitClass(DetectorToDetector2Adapter.java:76)";

/// The frames of a detector's own methods, given as name and line.
fn frames(detector: &str, methods: &[(&str, u32)]) -> Vec<String> {
    let frame = |(method, line): &(&str, u32)| {
        format!("edu.umd.cs.findbugs.detect.{detector}.{method}({detector}.java:{line})")
    };
    methods.iter().map(frame).collect()
}

fn add(e: JavaException, frames: &[String]) -> JavaException {
    e.called_by(&frames.iter().map(String::as_str).collect::<Vec<_>>())
}

/// For a detector with a `visitClassContext` of its own, which comes last in `methods`.
pub fn thrown_in(e: JavaException, detector: &str, methods: &[(&str, u32)]) -> JavaException {
    add(e, &frames(detector, methods)).called_by(&[ADAPTER])
}

/// For an `OpcodeStackDetector`. `sawOpcode` comes last in `methods`; `visit_line` is for one that
/// overrides `visit(Code)`.
pub fn thrown_at_opcode(
    e: JavaException,
    detector: &str,
    methods: &[(&str, u32)],
    visit_line: Option<u32>,
) -> JavaException {
    let visit: Vec<_> = visit_line.map(|line| ("visit", line)).into_iter().collect();
    let e = add(e, &frames(detector, methods))
        .called_by(&["edu.umd.cs.findbugs.visitclass.DismantleBytecode.visit(DismantleBytecode.java:917)"]);
    add(e, &frames(detector, &visit))
        .called_by(&["edu.umd.cs.findbugs.visitclass.BetterVisitor.visitCode(BetterVisitor.java:218)"])
        .called_by(&CODE_CALLERS)
        .called_by(&[ADAPTER])
}

/// Drops the errors that the original catches for each method.
pub fn uncaught<T>(result: Result<T>) -> reader::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(AnalysisError::Thrown(e)) => Err(ParseError::Thrown(e)),
        Err(_) => Ok(None),
    }
}
