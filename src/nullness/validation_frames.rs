//! Who calls the validators in the original, for the stack traces of their exceptions.

use crate::report::{DETECTOR_CALLERS, EXECUTE_CALLERS, MAIN_CALLERS};

/// The instruction that pushes a constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstantSource {
    Null,
    Ldc,
    /// `ldc2_w`
    WideLdc,
    /// `BCEL`'s `ConstantPushInstruction`
    Push,
}

/// `Class.newInstance`, called by the detector that usually sees a qualifier first.
// TODO: other callers of `TypeQualifierValue.getValue`.
const CONSTRUCTION: [&str; 19] = [
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue.getValidator(TypeQualifierValue.java:188)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue.<init>(TypeQualifierValue.java:156)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue.getValue(TypeQualifierValue.java:278)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierApplications.constructTypeQualifierAnnotation(TypeQualifierApplications.java:256)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierApplications.constructTypeQualifierAnnotation(TypeQualifierApplications.java:271)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierApplications.getDirectApplications(TypeQualifierApplications.java:217)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierApplications.getApplicableScopedApplications(TypeQualifierApplications.java:329)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierApplications.getApplicableApplications(TypeQualifierApplications.java:374)",
    "edu.umd.cs.findbugs.ba.jsr305.Analysis.addKnownTypeQualifiersForParameters(Analysis.java:219)",
    "edu.umd.cs.findbugs.detect.NoteDirectlyRelevantTypeQualifiers.updateApplicableAnnotations(NoteDirectlyRelevantTypeQualifiers.java:132)",
    "edu.umd.cs.findbugs.detect.NoteDirectlyRelevantTypeQualifiers.visit(NoteDirectlyRelevantTypeQualifiers.java:77)",
    "edu.umd.cs.findbugs.visitclass.BetterVisitor.visitCode(BetterVisitor.java:218)",
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.visitCode(PreorderVisitor.java:252)",
    "org.apache.bcel.classfile.Code.accept(Code.java:156)",
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.doVisitMethod(PreorderVisitor.java:324)",
    "edu.umd.cs.findbugs.visitclass.PreorderVisitor.visitJavaClass(PreorderVisitor.java:407)",
    "org.apache.bcel.classfile.JavaClass.accept(JavaClass.java:264)",
    "edu.umd.cs.findbugs.detect.NoteDirectlyRelevantTypeQualifiers.visitClassContext(NoteDirectlyRelevantTypeQualifiers.java:65)",
    "edu.umd.cs.findbugs.DetectorToDetector2Adapter.visitClass(DetectorToDetector2Adapter.java:76)",
];

const REFLECTION: [&str; 5] = [
    "java.base/jdk.internal.reflect.NativeConstructorAccessorImpl.newInstance0(Native Method)",
    "java.base/jdk.internal.reflect.NativeConstructorAccessorImpl.newInstance(NativeConstructorAccessorImpl.java:62)",
    "java.base/jdk.internal.reflect.DelegatingConstructorAccessorImpl.newInstance(DelegatingConstructorAccessorImpl.java:45)",
    "java.base/java.lang.reflect.Constructor.newInstance(Constructor.java:490)",
    "java.base/java.lang.Class.newInstance(Class.java:584)",
];

const ILLEGAL_ACCESS: [&str; 3] = [
    "java.base/jdk.internal.reflect.Reflection.newIllegalAccessException(Reflection.java:361)",
    "java.base/jdk.internal.reflect.Reflection.ensureMemberAccess(Reflection.java:99)",
    "java.base/java.lang.Class.newInstance(Class.java:579)",
];

/// From `registerSourceSinkLocations` on.
const DATAFLOW: [&str; 9] = [
    "edu.umd.cs.findbugs.ba.jsr305.ForwardTypeQualifierDataflowAnalysis.registerSourceSinkLocations(ForwardTypeQualifierDataflowAnalysis.java:99)",
    "edu.umd.cs.findbugs.ba.jsr305.ForwardTypeQualifierDataflowFactory.getDataflow(ForwardTypeQualifierDataflowFactory.java:72)",
    "edu.umd.cs.findbugs.ba.jsr305.ForwardTypeQualifierDataflowFactory.getDataflow(ForwardTypeQualifierDataflowFactory.java:52)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierDataflowFactory.compute(TypeQualifierDataflowFactory.java:93)",
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierDataflowFactory.getDataflow(TypeQualifierDataflowFactory.java:75)",
    "edu.umd.cs.findbugs.detect.CheckTypeQualifiers.checkQualifier(CheckTypeQualifiers.java:235)",
    "edu.umd.cs.findbugs.detect.CheckTypeQualifiers.visitMethodCFG(CheckTypeQualifiers.java:183)",
    "edu.umd.cs.findbugs.bcel.CFGDetector.visitClass(CFGDetector.java:84)",
    "edu.umd.cs.findbugs.detect.CheckTypeQualifiers.visitClass(CheckTypeQualifiers.java:137)",
];

fn with_callers(lists: &[&[&str]]) -> Vec<String> {
    let callers: [&[&str]; 3] = [&DETECTOR_CALLERS,&EXECUTE_CALLERS, &MAIN_CALLERS];
    let all = lists.iter().chain(&callers).copied().flatten();
    all.map(|frame| (*frame).to_owned()).collect()
}

/// `is_constructor` tells whether the constructor itself failed, and not the access to it.
pub(super) fn frames_of_construction(is_constructor: bool) -> Vec<String> {
    let reflection: &[&str] = if is_constructor { &REFLECTION } else { &ILLEGAL_ACCESS };
    with_callers(&[reflection, &CONSTRUCTION])
}

pub(super) fn frames_of_validation(source: ConstantSource) -> Vec<String> {
    const ANALYSIS: &str = "ForwardTypeQualifierDataflowAnalysis";
    let (method, line, caller_line) = match source {
        ConstantSource::Null => ("registerPushNullSource", 150, 126),
        ConstantSource::Ldc => ("registerLDCValueSource", 139, 117),
        ConstantSource::WideLdc => ("registerLDC2ValueSource", 146, 120),
        ConstantSource::Push => ("registerConstantPushSource", 176, 123),
    };
    let frame = |method: &str, line: i32| {
        format!("edu.umd.cs.findbugs.ba.jsr305.{ANALYSIS}.{method}({ANALYSIS}.java:{line})")
    };
    let mut frames = vec![
        "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue.validate(TypeQualifierValue.java:252)"
            .to_owned(),
        frame("registerConstantSource", 157),
        frame(method, line),
        frame("registerInstructionSources", caller_line),
    ];
    frames.extend(with_callers(&[&DATAFLOW]));
    frames
}
