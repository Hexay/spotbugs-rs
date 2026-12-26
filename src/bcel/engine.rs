//! Port of `JavaClassAnalysisEngine`, as far as it can fail.

use super::{check, Failure};
use crate::java::JavaException;

/// Whoever asks for a class gets the exception through this.
const CACHE: [&str; 2] = [
    "edu.umd.cs.findbugs.classfile.engine.bcel.JavaClassAnalysisEngine.analyze(JavaClassAnalysisEngine.java:42)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
];

/// `AnalysisCache.getClassAnalysis(JavaClass.class, name)`; `name` is slashed.
pub fn analyze(data: &[u8], name: &str) -> Result<(), Failure> {
    let resource = format!("{name}.class");
    check(data, &resource).map_err(|Failure { exception: cause, is_io_error }| {
        let (class, message, line) = if is_io_error {
            let class = "edu.umd.cs.findbugs.classfile.ResourceNotFoundException";
            (class, format!("Resource not found: {resource}"), 72)
        } else {
            ("java.lang.RuntimeException", format!("Unable to parse classfile for {name}"), 70)
        };
        let exception = JavaException::new(class, &message, &[&frame(line)]);
        let exception = exception.caused_by(cause.called_by(&[&frame(58)])).called_by(&CACHE);
        Failure { exception: exception.kept(), is_io_error }
    })
}

fn frame(line: u32) -> String {
    const ANALYZE: &str =
        "edu.umd.cs.findbugs.classfile.engine.bcel.JavaClassAnalysisEngine.analyze";
    format!("{ANALYZE}(JavaClassAnalysisEngine.java:{line})")
}
