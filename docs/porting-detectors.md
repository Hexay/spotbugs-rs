# Porting a detector

The port must print the same bytes as Java SpotBugs 4.10.5. When Java looks wrong, copy the bug and
say so in one comment. Never "fix" the original.

## Where things are

- Java source: `upstream/spotbugs/src/main/java/edu/umd/cs/findbugs/`, detectors in `detect/`.
  Read the source itself, not a version with comments filtered out by a line pattern: some lines
  have code after a leading comment.
- One file per detector in `src/detect/`, named after what it finds. Register it in
  `src/detect/registry.rs`, in alphabetical order, with `reporting(...)`, or `stateful(...)` if a Java
  field survives from one class to the next. That happens by accident in some detectors and counts.
- `ClassContext` (`context.rs`, `foreign.rs`): the visited class, bug annotations.
- `MethodContext` (`method_context.rs`, `value_source.rs`): `bug`, `bug_at`, `called_method`,
  `accumulated_line_at`, `value_source`, `optional_local`.
- `shared.classes`: class lookups and hierarchy. `at.found_field()` is `getXFieldOperand`,
  `at.called_method()` is `getXMethodOperand`.
- `method.stack_scan()`: instructions with the operand stack, for `OpcodeStackDetector`. For
  `BytecodeScanningDetector` use `Instructions`. `stack.item(0)` is `getStackItem(0)`.

- `MethodAnalyses::new(class, method, shared.knowledge())` (`src/dataflow/method.rs`): the pruned
  control flow graph as `cfg`, and `types()`, `value_numbers()`, `live_stores()`,
  `return_paths()`. `dataflow.at(location)` is `getFactAtLocation`. `Err(Skipped)` stands for a
  method that the original does not analyze. `src/cfg/` has the graph and its instructions.
- A new analysis implements `dataflow::Analysis`, gets a method in `MethodAnalyses` and a line in
  `describe` of `test_dataflow.rs`. Compare all its facts with
  `tools/dataflow-parity.sh <full Java class of the Dataflow> <jar> [-effort:min]`.

Good examples: `comparator_problems.rs`, `url_problems.rs`, `field_lock.rs` (stack),
`naked_notify.rs` (no stack), `instance_lock.rs` (stateful).

## Easy to miss

- `BugAccumulator` with `accumulateBug(bug, this)` is `found.add(bug, method.accumulated_line_at(pc), bugs)`.
  Where the original calls `reportAccumulatedBugs` (per method or per class) matters.
- `MethodAnnotation.fromCalledMethod` differs for detectors with a stack: use
  `method.called_method(&at, &scan.stack)` there and `class.called_method(...)` elsewhere.
- `addClassAndMethod` lowers the priority in synthetic methods and names the callers of access
  methods; `MethodContext::bug` does that.
- An instruction that Java's `sawOpcode` does not get to see (unreachable) is skipped by
  `StackScan::next` as well. Don't leave a scan early: later instructions fill shared caches.
- `hasInterestingMethod`/`hasInterestingClass` look at the constant pool, not at the code.
- HashMap and HashSet order shows in the output sometimes; `java::JavaHashMap` reproduces it.

## Checking

    tools/parity.sh -textui -low -visitors A,B -xml:withMessages <oracle>/testcases/testcases.jar

compares stdout, stderr and exit code. A match only counts for bug types that occurred; look for
them in `target/parity/actual/stdout`. `tools/parity-all.sh -textui -low -visitors A,B
-xml:withMessages` does all jars. Add `-experimental` for experimental bug types.
For an unexpected stack, `tools/trace-parity.sh <detector> <jar>`.

## Style

Comments only for gotchas, TODOs and really complex logic, one line each. Files stay under 300
lines. Doc comments name the original. No warnings. Extract what repeats.
