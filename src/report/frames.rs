//! Stack frames that many exceptions share, innermost first.

/// Below the method of a detector that visits a class.
pub const DETECTOR_CALLERS: [&str; 6] = [
    "edu.umd.cs.findbugs.FindBugs2.lambda$analyzeApplication$1(FindBugs2.java:1109)",
    "java.base/java.util.concurrent.FutureTask.run(FutureTask.java:264)",
    "edu.umd.cs.findbugs.CurrentThreadExecutorService.execute(CurrentThreadExecutorService.java:86)",
    "java.base/java.util.concurrent.AbstractExecutorService.invokeAll(AbstractExecutorService.java:242)",
    "edu.umd.cs.findbugs.FindBugs2.analyzeApplication(FindBugs2.java:1119)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:309)",
];

/// Below `FindBugs2.execute`.
pub const EXECUTE_CALLERS: [&str; 2] = [
    "edu.umd.cs.findbugs.FindBugs.runMain(FindBugs.java:390)",
    "edu.umd.cs.findbugs.FindBugs2.main(FindBugs2.java:1232)",
];

/// Below `FindBugs2.main`.
pub const MAIN_CALLERS: [&str; 2] = [
    "edu.umd.cs.findbugs.LaunchAppropriateUI.launch(LaunchAppropriateUI.java:102)",
    "edu.umd.cs.findbugs.LaunchAppropriateUI.main(LaunchAppropriateUI.java:194)",
];
