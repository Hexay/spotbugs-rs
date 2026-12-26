//! Port of `TestDataflowAnalysis`, which prints the facts of a dataflow analysis for each method.
//! `SPOTBUGS_DATAFLOW` stands for the system property `dataflow.classname`, and the graph is always
//! printed.

use super::context::ClassContext;
use crate::bugs::{method_source_form, BugReporter};
use crate::cfg::print;
use crate::classfile::reader::{ParseError, Result};
use crate::dataflow::{self, Analysis, AnalysisError, Dataflow, MethodAnalyses};

pub fn visit(class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let Ok(analysis) = std::env::var("SPOTBUGS_DATAFLOW") else { return Ok(()) };
    let line = "-".repeat(65);
    for method in &class.class.methods {
        let name = method_source_form(&class.class_name, &method.name, &method.descriptor);
        println!("{line}\nMethod: {name}\n{line}");
        let text = class.analyses(method).and_then(|analyses| describe(&analyses, &analysis));
        match text {
            Ok(text) => print!("{text}"),
            // Like the original, this ends at the first method that cannot be analyzed.
            Err(AnalysisError::Skipped | AnalysisError::InLoop) => return Ok(()),
            Err(AnalysisError::Failed(message)) => {
                eprintln!("{name}: {message}");
                return Ok(());
            }
            Err(AnalysisError::Thrown(e)) => return Err(ParseError::Thrown(e)),
        }
    }
    Ok(())
}

fn describe(analyses: &MethodAnalyses, analysis: &str) -> dataflow::Result<String> {
    match analysis.rsplit('.').next().unwrap_or_default() {
        "ConstantDataflow" => Ok(describe_facts(analyses.constants()?)),
        "IsNullValueDataflow" => Ok(describe_facts(analyses.null_values()?)),
        "LiveLocalStoreDataflow" => Ok(describe_facts(analyses.live_stores()?)),
        "LockDataflow" => Ok(describe_facts(analyses.locks()?)),
        "ReturnPathDataflow" => Ok(describe_facts(analyses.return_paths()?)),
        "ReturnPathTypeDataflow" => Ok(describe_facts(analyses.return_path_types()?)),
        "TypeDataflow" => Ok(describe_facts(analyses.types()?)),
        "ValueNumberDataflow" => Ok(describe_facts(analyses.value_numbers()?)),
        "UnconditionalValueDerefDataflow" => Ok(describe_facts(analyses.dereferences()?)),
        _ => Err(AnalysisError::Failed(format!("{analysis} is not ported yet"))),
    }
}

fn describe_facts<A: Analysis>(dataflow: &Dataflow<A>) -> String {
    let mut text = format!("Dataflow finished after {}\n", dataflow.iterations);
    print(dataflow.cfg(), dataflow, &mut text).expect("strings accept all text");
    text
}
