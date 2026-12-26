//! The parts of the port. The macros replace those of Rust, which panic if nobody reads the output;
//! a Java `PrintStream` hides that.

macro_rules! print {
    ($($argument:tt)*) => { crate::java::print_hiding_errors(std::io::stdout(), format_args!($($argument)*)) };
}
macro_rules! println {
    ($($argument:tt)*) => { print!("{}\n", format_args!($($argument)*)) };
}
macro_rules! eprint {
    ($($argument:tt)*) => { crate::java::print_hiding_errors(std::io::stderr(), format_args!($($argument)*)) };
}
macro_rules! eprintln {
    ($($argument:tt)*) => { eprint!("{}\n", format_args!($($argument)*)) };
}

pub mod analysis;
pub mod asm;
pub mod bcel;
pub mod bugs;
pub mod cfg;
pub mod classfile;
pub mod classpath;
pub mod cli;
pub mod dataflow;
pub mod detect;
pub mod engine;
mod fast_hash;
pub mod filter;
mod installation;
pub mod interpreter;
pub mod java;
pub mod nullness;
pub mod plan;
pub mod project;
pub mod report;
pub mod stack;
pub mod training;
pub mod types;
pub mod workflow;
pub mod xslt;
