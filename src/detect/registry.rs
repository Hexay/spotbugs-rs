//! The table of ported detectors.

use super::detector::*;
use super::*;

pub static DETECTORS: &[Detector] = &[
    reporting("AppendingToAnObjectOutputStream", object_stream_append::visit),
    reporting("AtomicityProblem", concurrent_map_sequence::visit),
    reporting("BadAppletConstructor", applet_constructor::visit),
    stateful("BadlyOverriddenAdapter", || remembering(overridden_adapter::visit)),
    reporting("BadResultSetAccess", result_set_access::visit),
    reporting("BadSyntaxForRegularExpression", regex_syntax::visit),
    reporting("BadUseOfReturnValue", misused_return_value::visit),
    reporting("BooleanReturnNull", null_results::boolean),
    non_reporting("BuildAccessMethodsDatabase", || {
        noting(access_methods::visit, |found, shared| shared.access_methods = found)
    }),
    non_reporting("BuildInterproceduralCallGraph", idle),
    non_reporting("BuildObligationPolicyDatabase", || {
        noting(obligation_policy::visit, |found, shared| shared.obligations = found)
    }),
    non_reporting("BuildStringPassthruGraph", || {
        noting(string_passthru::visit, |found, shared| shared.string_passthru = found)
    }),
    // It looks for methods that are never recognized: see `isUnsupported` in `MethodInfo`.
    reporting("CallToUnsupportedMethod", |_, _| Ok(())),
    non_reporting("CalledMethods", || {
        noting(called_methods::visit, |calls, shared| shared.called_methods = calls.finish())
    }),
    non_reporting("CheckCalls", || Box::new(call_listing::visit as Visit)),
    non_reporting("CheckExpectedWarnings", || remembering(expected_warnings::visit)),
    reporting("CheckImmutableAnnotation", immutable_annotation::visit),
    stateful("CheckTypeQualifiers", || remembering(type_qualifiers::visit)),
    reporting("CheckRelaxingNullnessAnnotation", relaxed_nullness::visit),
    reporting("CloneIdiom", clone_idiom::visit),
    reporting("ComparatorIdiom", serializable_comparators::visit),
    reporting("ConfusedInheritance", confused_inheritance::visit),
    reporting("ConfusionBetweenInheritedAndOuterMethod", inherited_or_outer_method::visit),
    reporting("ConstructorThrow", constructor_throw::visit),
    reporting("CovariantArrayAssignment", covariant_arrays::visit),
    stateful("CrossSiteScripting", || remembering(request_parameters::visit)),
    reporting("DateFormatStringChecker", date_formats::visit),
    reporting("DefaultEncodingDetector", default_encoding::visit),
    reporting("DoInsideDoPrivileged", privileged_actions::visit),
    reporting("DontAssertInstanceofInTests", assert_instanceof::visit),
    reporting("DontCatchIllegalMonitorStateException", caught_exceptions::illegal_monitor_state),
    reporting("DontCatchNullPointerException", caught_exceptions::null_pointer),
    stateful("DontIgnoreResultOfPutIfAbsent", || remembering(put_if_absent::visit)),
    reporting("DontReusePublicIdentifiers", public_identifiers::visit),
    reporting("DontUseEnum", dont_use_enum::visit),
    reporting("DontUseFloatsAsLoopCounters", float_loop_counters::visit),
    reporting("DroppedException", dropped_exception::visit),
    stateful("DumbMethodInvocations", || remembering(constant_arguments::visit)),
    reporting("DumbMethods", dumb_methods::visit),
    reporting("DuplicateBranches", duplicate_branches::visit),
    reporting("EmptyZipFileEntry", empty_zip_file_entry::visit),
    non_reporting("ExplicitSerialization", || Box::new(explicit_serialization::visit as Visit)),
    first_pass("EqualsOperandShouldHaveClassCompatibleWithThis", || {
        Box::new(equality::visit_operands as Visit)
    }),
    non_reporting("FieldItemSummary", || {
        noting(field_item_summary::visit, field_item_summary::complete)
    }),
    reporting("FinalizerNullsFields", finalizer_nulling::visit),
    reporting("FindArgumentAssertions", argument_assertions::visit),
    reporting("FindAssertionsWithSideEffects", assertion_side_effects::visit),
    reporting("FindBadCast2", bad_casts::visit),
    stateful("FindBadEndOfStreamCheck", || remembering(end_of_stream_check::visit)),
    reporting("FindBadForLoop", bad_for_loop::visit),
    non_reporting("FindBugsSummaryStats", || {
        noting(summary_stats::visit, |stats, shared| shared.stats = stats)
    }),
    stateful("FindCircularDependencies", || {
        collecting(circular_dependencies::visit, circular_dependencies::report)
    }),
    reporting("FindComparatorProblems", comparator_problems::visit),
    stateful("FindMaskedFields", || collecting(masked_fields::visit, masked_fields::report)),
    reporting("FindDeadLocalStores", dead_stores::visit),
    reporting("FindDoubleCheck", double_check::visit),
    reporting("FindEmptySynchronizedBlock", empty_synchronized_block::visit),
    stateful("FindFieldSelfAssignment", || remembering(self_assignments::visit)),
    reporting("FindFinalizeInvocations", finalizers::visit),
    reporting("FindFloatEquality", float_equality::visit),
    reporting("FindFloatMath", find_float_math::visit),
    stateful("FindHEmismatch", || {
        collecting(equality::visit_contract, equality::report_unhashable)
    }),
    reporting("FindHiddenMethod", hidden_methods::visit),
    stateful("FindImproperSynchronization", || remembering(improper_synchronization::visit)),
    reporting("FindIncreasedAccessibilityOfMethods", increased_accessibility::visit),
    stateful("FindInconsistentSync2", || {
        collecting(inconsistent_sync::visit, inconsistent_sync::report)
    }),
    stateful("FindInstanceLockOnSharedStaticData",|| remembering(instance_lock::visit)),
    reporting("FindJSR166LockMonitorenter", concurrent_monitors::visit),
    reporting("FindLocalSelfAssignment2", local_self_assignment::visit),
    reporting("FindMismatchedWaitOrNotify", mismatched_wait::visit),
    reporting("FindNakedNotify", naked_notify::visit),
    non_reporting("FindNoSideEffectMethods", || {
        noting(side_effects::visit, |found, shared| shared.effects = found.finish(&shared.classes))
    }),
    reporting("FindNonSerializableStoreIntoSession", unserializable_values::stored_in_session),
    reporting("FindNonSerializableValuePassedToWriteObject", unserializable_values::written),
    reporting("FindNonShortCircuit", non_short_circuit::visit),
    reporting("FindNullDeref", null_derefs::visit),
    reporting("FindNullDerefsInvolvingNonShortCircuitEvaluation", null_despite_test::visit),
    reporting("FindOpenStream", open_streams::visit),
    reporting("FindOverridableMethodCall", overridable_calls::visit),
    stateful("FindPotentialSecurityCheckBasedOnUntrustedSource", || {
        remembering(untrusted_checks::visit)
    }),
    stateful("FindPublicAttributes", || remembering(public_attributes::visit)),
    reporting("FindPuzzlers", puzzlers::visit),
    reporting("FindRefComparison", ref_comparisons::visit),
    stateful("FindReturnRef",|| remembering(exposed_state::visit)),
    reporting("FindRoughConstants", rough_constants::visit),
    reporting("FindRunInvocations", run_invocations::visit),
    stateful("FindSelfComparison", || remembering(self_comparisons::visit)),
    reporting("FindSelfComparison2", value_self_comparisons::visit),
    reporting("FindSleepWithLockHeld", sleep_with_lock::visit),
    reporting("FindSpinLoop", spin_loop::visit),
    stateful("FindSqlInjection", || remembering(sql_injection::visit)),
    reporting("FindTwoLockWait", two_lock_wait::visit),
    reporting("FindUncalledPrivateMethods", uncalled_private_methods::visit),
    reporting("FindUnconditionalWait", unconditional_wait::visit),
    reporting("FindUnsatisfiedObligation", unsatisfied_obligations::visit),
    reporting("FindUnreleasedLock", unreleased_lock::visit),
    reporting("FindUninitializedGet", uninitialized_reads::visit),
    reporting("FindUnrelatedTypesInGenericContainer", generic_containers::visit),
    stateful("FindUnsyncGet", || collecting(unsync_getters::visit, unsync_getters::report)),
    reporting("FindUseOfNonSerializableValue", unserializable_values::any_use),
    reporting("FindUselessControlFlow", useless_control_flow::visit),
    reporting("FindUselessObjects", useless_objects::visit),
    reporting("FindVulnerableSecurityCheckMethods", overridable_security_checks::visit),
    stateful("FormatStringChecker", || remembering(format_newlines::visit)),
    first_pass("FunctionsThatMightBeMistakenForProcedures", || {
        noting(mistaken_functions::visit, |found, shared| shared.mistaken_functions = found)
    }),
    stateful("HugeSharedStringConstants", || {
        collecting(shared_strings::visit, shared_strings::report)
    }),
    reporting("IDivResultCastToDouble", idiv_result_cast::visit),
    reporting("IncompatMask", incompatible_masks::visit),
    reporting("InconsistentAnnotations", contradicted_nullable::visit),
    reporting("InefficientIndexOf", inefficient_index_of::visit),
    reporting("InefficientInitializationInsideLoop", initialization_in_loop::visit),
    reporting("InefficientMemberAccess", access_method_calls::visit),
    reporting("InefficientToArray", inefficient_to_array::visit),
    reporting("InfiniteLoop", infinite_loops::visit),
    reporting("InfiniteRecursiveLoop", infinite_recursion::visit),
    reporting("InheritanceUnsafeGetResource", resource_lookup::visit),
    stateful("InitializeNonnullFieldsInConstructor", || remembering(uninitialized_nonnull::visit)),
    stateful("InitializationChain", || {
        collecting(initialization_chain::visit, initialization_chain::report)
    }),
    reporting("InstantiateStaticClass", static_class_instances::visit),
    reporting("IntCast2LongAsInstant", long_instants::visit),
    reporting("InvalidJUnitTest", junit_tests::visit),
    reporting("IteratorIdioms", iterator_next::visit),
    reporting("LazyInit", static_lazy_init::visit),
    reporting("LoadOfKnownNullValue", known_null_loads::visit),
    reporting("LostLoggerDueToWeakReference", lost_loggers::visit),
    stateful("MethodReturnCheck", || remembering(ignored_results::visit)),
    non_reporting("Methods", idle),
    reporting("MultithreadedInstanceAccess", servlet_fields::visit),
    reporting("MultipleInstantiationsOfSingletons", singletons::visit),
    reporting("MutableEnum", mutable_enum::visit),
    reporting("MutableLock", mutable_lock::visit),
    stateful("MutableStaticFields", || {
        collecting(mutable_static_fields::visit, mutable_static_fields::report)
    }),
    stateful("Naming", || collecting(naming::visit, confusing_names::report)),
    stateful("Noise", || remembering(noise::visit)),
    // It only looks at values that may be null, but gets those that certainly are.
    reporting("NoiseNullDeref", |_, _| Ok(())),
    non_reporting("NoteAnnotationRetention", || {
        noting(annotation_retention::visit, |found, shared| shared.annotation_retention = found)
    }),
    non_reporting("NoteCheckReturnValueAnnotations", || {
        noting(check_return::visit, |found, shared| shared.check_returns.add(found))
    }),
    non_reporting("NoteDirectlyRelevantTypeQualifiers", || {
        noting(type_qualifiers::note, |found, shared| shared.relevant_qualifiers = found)
    }),
    non_reporting("NoteJCIPAnnotation", || {
        noting(jcip_annotations::visit, |found, shared| shared.jcip_annotations = found)
    }),
    // It has no database to fill.
    non_reporting("NoteNonNullAnnotations", idle),
    interprocedural("NoteNonnullReturnValues", null_facts::note_nonnull_returns),
    non_reporting("NoteSuppressedWarnings", || remembering(suppressed_warnings::visit)),
    interprocedural("NoteUnconditionalParamDerefs", null_facts::note_dereferences),
    reporting("NumberConstructor", number_constructor::visit),
    reporting("OptionalReturnNull", null_results::optional),
    first_pass("OverridingEqualsNotSymmetrical", || {
        collecting(equality::visit_asymmetric, equality::report_asymmetric)
    }),
    reporting("OverridingMethodsMustInvokeSuperDetector", must_invoke_super::visit),
    reporting("PermissionsSuper", permissions_super::visit),
    reporting("PreferZeroLengthArrays", null_arrays::visit),
    reporting("PublicSemaphores", public_semaphores::visit),
    reporting("QuestionableBooleanAssignment", boolean_assignment::visit),
    reporting(
        "ReadOfInstanceFieldInMethodInvokedByConstructorInSuperclass",
        early_reads::visit,
    ),
    reporting("ReadReturnShouldBeChecked", ignored_read_results::visit),
    reporting("RedundantConditions", redundant_conditions::visit),
    reporting("RedundantInterfaces", redundant_interfaces::visit),
    stateful("ReflectionIncreaseAccessibility", || remembering(reflective_access::visit)),
    non_reporting("ReflectiveClasses", || Box::new(reflective_classes::visit as Visit)),
    stateful("ResolveAllReferences", || remembering(unresolvable_references::visit)),
    reporting("RepeatedConditionals", repeated_conditionals::visit),
    stateful("ResourceInMultipleThreadsDetector", || remembering(thread_resources::visit)),
    reporting("RuntimeExceptionCapture", needless_catches::visit),
    stateful("SerializableIdiom", || remembering(serializable_idiom::visit)),
    stateful("SharedVariableAtomicityDetector", || {
        collecting(shared_variables::visit, shared_variables::report)
    }),
    reporting("StartInConstructor", start_in_constructor::visit),
    stateful("StaticCalendarDetector", || {
        collecting(static_calendars::visit, static_calendars::report)
    }),
    reporting("StringConcatenation", string_concatenation::visit),
    reporting("SuperfluousInstanceOf", superfluous_instanceof::visit),
    reporting("SuspiciousThreadInterrupted", thread_interrupted::visit),
    reporting("SwitchFallthrough", switch_fallthrough::visit),
    reporting("SynchronizationOnSharedBuiltinConstant", builtin_constant_lock::visit),
    stateful("SynchronizeOnClassLiteralNotGetClass", || remembering(get_class_lock::visit)),
    reporting("SynchronizeAndNullCheckField", lock_null_check::visit),
    reporting("SynchronizingOnContentsOfFieldToProtectField", field_lock::visit),
    reporting("TestASM", naming_conventions::visit),
    non_reporting("TestDataflowAnalysis", || Box::new(test_dataflow::visit as Visit)),
    reporting("TestingGround", testing_ground::print_stacks),
    reporting("TestingGround2", testing_ground::run_stacks),
    reporting("ThrowingExceptions", thrown_exceptions::visit),
    training("TrainFieldStoreTypes", || {
        noting(training::note_stored_types, training::store_stored_types)
    }),
    training("TrainLongInstantfParams", || {
        noting(training::note_long_instants, training::store_long_instants)
    }),
    // It stores nothing since annotations are kept in another way.
    training("TrainNonNullAnnotations", idle),
    training("TrainUnconditionalDerefParams", || {
        noting(training::note_dereferences, training::store_dereferences)
    }),
    reporting("URLProblems", url_problems::visit),
    reporting("UncallableMethodOfAnonymousClass", uncallable_methods::visit),
    reporting("UnnecessaryEnvUsage", env_usage::visit),
    reporting("UnnecessaryMath", constant_math::visit),
    stateful("UnreadFields", || Box::new(unread_fields::UnreadFields::default())),
    reporting("UnsafeDetector", unsafe_calls::visit),
    reporting("UselessSubclassMethod", useless_subclass_method::visit),
    // Its bugs are reported after the analysis, whether it runs or not.
    stateful("UselessSuppressionDetector", idle),
    reporting("VarArgsProblems", primitive_varargs::visit),
    stateful("ViewCFG", || collecting(graph_files::visit, graph_files::finish)),
    stateful("VolatileUsage", || collecting(volatile_usage::visit, volatile_usage::report)),
    reporting("WaitInLoop", wait_in_loop::visit),
    reporting("WrongMapIterator", key_set_lookups::visit),
    stateful("XMLFactoryBypass", || remembering(xml_factory_bypass::visit)),
];
