//! Port of `OpcodeStack`, the simulation of the operand stack that most detectors build on.

mod arrivals;
mod branches;
mod calls;
mod constant;
mod constructor_calls;
mod execute;
mod factories;
mod field_summary;
mod fields;
mod injection;
mod item;
mod jumps;
mod kind;
mod machine;
mod math;
mod merge;
mod operands;
mod scan;
mod shuffle;
mod stack_maps;
mod strings;
mod trace;

pub use constant::{Constant, WrongConstant};
pub use field_summary::FieldSummary;
pub use injection::HttpParameterInjection;
pub use item::{Item, ItemRef, Source};
pub use jumps::StackKnowledge;
pub use kind::SpecialKind;
pub use machine::OpcodeStack;
pub use operands::{argument_count, argument_types, return_type, At, StackError, Subject};
pub use scan::StackScan;
