//! The `OrderingConstraints` of SpotBugs' `findbugs.xml`.

use crate::detect::Detector;

/// `earlier` must run before `later`.
pub struct Constraint {
    pub earlier: Selector,
    pub later: Selector,
}

#[derive(Clone, Copy)]
pub enum Selector {
    Named(&'static str),
    /// `ReportingDetectorFactorySelector`
    Reporting,
}

impl Selector {
    pub fn selects(self, detector: &Detector) -> bool {
        match self {
            Self::Named(name) => detector.name == name,
            Self::Reporting => detector.is_reporting(),
        }
    }
}

const fn named(earlier: &'static str, later: &'static str) -> Constraint {
    Constraint { earlier: Selector::Named(earlier), later: Selector::Named(later) }
}

const fn before_reporting(earlier: &'static str) -> Constraint {
    Constraint { earlier: Selector::Named(earlier), later: Selector::Reporting }
}

/// `SplitPass`: the two sides run in different passes.
pub static BETWEEN_PASSES: &[Constraint] = &[
    before_reporting("FieldItemSummary"),
    before_reporting("NoteSuppressedWarnings"),
    before_reporting("BuildAccessMethodsDatabase"),
    named("OverridingEqualsNotSymmetrical", "FindHEmismatch"),
    named("FunctionsThatMightBeMistakenForProcedures", "MethodReturnCheck"),
    named("NoteSuppressedWarnings", "FindUnrelatedTypesInGenericContainer"),
    named("EqualsOperandShouldHaveClassCompatibleWithThis", "FindRefComparison"),
    named("EqualsOperandShouldHaveClassCompatibleWithThis", "FindUnrelatedTypesInGenericContainer"),
    named("NoteSuppressedWarnings", "FindRefComparison"),
    named("NoteAnnotationRetention", "DumbMethods"),
    named("NoteDirectlyRelevantTypeQualifiers", "CheckTypeQualifiers"),
    named("BuildObligationPolicyDatabase", "FindUnsatisfiedObligation"),
    named("ReflectiveClasses", "UnreadFields"),
    named("ExplicitSerialization", "SerializationIdiom"),
    named("CalledMethods", "UncallableMethodOfAnonymousClass"),
    named("FindNoSideEffectMethods", "MethodReturnCheck"),
    named("FindNoSideEffectMethods", "FindUselessObjects"),
    named("FindNoSideEffectMethods", "FindDoubleCheck"),
    named("FindNoSideEffectMethods", "RepeatedConditionals"),
    named("BuildStringPassthruGraph", "DumbMethodInvocations"),
    named("BuildStringPassthruGraph", "CrossSiteScripting"),
    named("BuildStringPassthruGraph", "FindSqlInjection"),
    named("CalledMethods", "FindNullDeref"),
    named("CalledMethods", "FindReturnRef"),
    named("Methods", "ConfusionBetweenInheritedAndOuterMethod"),
    named("NoteCheckReturnValueAnnotations", "MethodReturnCheck"),
    named("NoteJCIPAnnotation", "FindInconsistentSync2"),
    named("Methods", "NoteUnconditionalParamDerefs"),
    Constraint {
        earlier: Selector::Reporting,
        later: Selector::Named("CheckExpectedWarnings"),
    },
];

/// `WithinPass`: only matters if both sides are in the same pass.
pub static WITHIN_PASS: &[Constraint] = &[
    named("FieldItemSummary", "NoteUnconditionalParamDerefs"),
    named("FieldItemSummary", "BuildUnconditionalParamDerefDatabase"),
    named("FindBugsSummaryStats", "EqualsOperandShouldHaveClassCompatibleWithThis"),
    named("FindBugsSummaryStats", "OverridingEqualsNotSymmetrical"),
    named("NoteSuppressedWarnings", "EqualsOperandShouldHaveClassCompatibleWithThis"),
    named("NoteSuppressedWarnings", "OverridingEqualsNotSymmetrical"),
    named("NoteUnconditionalParamDerefs", "FindNullDeref"),
    named("NoteNonnullReturnValues", "FindNullDeref"),
    named("NoteNonnullReturnValues", "UnreadFields"),
    named("UnreadFields", "DontIgnoreResultOfPutIfAbsent"),
    named("NoteUnconditionalParamDerefs", "UnreadFields"),
    named("UnreadFields", "FindNullDeref"),
    named("UnreadFields", "FindMaskedFields"),
    named("UnreadFields", "FindUninitializedGet"),
    named("FindUseOfNonSerializableValue", "FindNonSerializableStoreIntoSession"),
    named("FindUseOfNonSerializableValue", "FindNonSerializableValuePassedToWriteObject"),
    named("UnreadFields", "ReadOfInstanceFieldInMethodInvokedByConstructorInSuperclass"),
];
