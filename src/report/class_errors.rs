//! The callers of what fails at a class file that cannot be read.

use super::frames::{EXECUTE_CALLERS, MAIN_CALLERS};
use crate::classpath::BrokenFile;
use crate::java::JavaException;

/// Below `ClassParser.parse`.
const SCAN_CALLERS: [&str; 6] = [
    "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.parseClassName(ClassPathBuilder.java:716)",
    "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.scanCodebase(ClassPathBuilder.java:684)",
    "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.processWorkList(ClassPathBuilder.java:631)",
    "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.build(ClassPathBuilder.java:228)",
    "edu.umd.cs.findbugs.FindBugs2.buildClassPath(FindBugs2.java:703)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:245)",
];

/// Below `ClassParser.parse`, for a class file that was given itself.
const SINGLE_FILE_CALLERS: [&str; 5] = [
    "edu.umd.cs.findbugs.classfile.impl.SingleFileCodeBase.getClassDescriptor(SingleFileCodeBase.java:266)",
    "edu.umd.cs.findbugs.classfile.impl.SingleFileCodeBaseEntry.getClassDescriptor(SingleFileCodeBaseEntry.java:82)",
    "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.build(ClassPathBuilder.java:257)",
    "edu.umd.cs.findbugs.FindBugs2.buildClassPath(FindBugs2.java:703)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:245)",
];

/// Below `ClassInfoAnalysisEngine.analyze`.
const REFERENCE_CALLERS: [&str; 4] = [
    "edu.umd.cs.findbugs.classfile.engine.ClassInfoAnalysisEngine.analyze(ClassInfoAnalysisEngine.java:38)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
    "edu.umd.cs.findbugs.FindBugs2.buildReferencedClassSet(FindBugs2.java:801)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:249)",
];

/// The same for a class that only becomes known with the application classes.
// TODO: the frames for a supertype of such a class.
const RELATIVE_CALLERS: [&str; 6] = [
    "edu.umd.cs.findbugs.classfile.engine.ClassInfoAnalysisEngine.analyze(ClassInfoAnalysisEngine.java:38)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
    "edu.umd.cs.findbugs.ba.XFactory.getXClass(XFactory.java:663)",
    "edu.umd.cs.findbugs.ba.AnalysisContext.setAppClassList(AnalysisContext.java:973)",
    "edu.umd.cs.findbugs.FindBugs2.setAppClassList(FindBugs2.java:904)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:252)",
];

/// Below `AnalysisCache.getClassAnalysis`, for a class that is about to be visited.
pub const VISIT_CALLERS: [&str; 10] = [
    "edu.umd.cs.findbugs.classfile.engine.bcel.ClassContextClassAnalysisEngine.analyze(ClassContextClassAnalysisEngine.java:49)",
    "edu.umd.cs.findbugs.classfile.engine.bcel.ClassContextClassAnalysisEngine.analyze(ClassContextClassAnalysisEngine.java:37)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
    "edu.umd.cs.findbugs.ba.AnalysisContext.isTooBig(AnalysisContext.java:486)",
    "edu.umd.cs.findbugs.FindBugs2.analyzeApplication(FindBugs2.java:1088)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:309)",
    EXECUTE_CALLERS[0],
    EXECUTE_CALLERS[1],
    MAIN_CALLERS[0],
    MAIN_CALLERS[1],
];

/// Of `ClassParser`, while the code bases are scanned.
pub fn scan_exception(exception: JavaException) -> JavaException {
    down_to_main(exception.called_by(&SCAN_CALLERS))
}

/// With the frames down to `FindBugs2.execute`.
pub fn single_file_exception(file: &BrokenFile) -> JavaException {
    file.exception.clone().called_by(&SINGLE_FILE_CALLERS)
}

/// Of ASM, while the references are followed.
pub fn reference_exception(exception: JavaException) -> JavaException {
    down_to_main(exception.called_by(&REFERENCE_CALLERS))
}

/// Of ASM, while the application classes are linked.
pub fn relative_exception(exception: JavaException) -> JavaException {
    down_to_main(exception.called_by(&RELATIVE_CALLERS))
}

fn down_to_main(exception: JavaException) -> JavaException {
    exception.called_by(&EXECUTE_CALLERS).called_by(&MAIN_CALLERS)
}
