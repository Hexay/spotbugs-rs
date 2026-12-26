use std::process::ExitCode;

use spotbugs::cli::{self, Stop};
use spotbugs::workflow::{start, Start};
use spotbugs::{engine, java};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    java::silence_caught_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = cli::run_by_java(&args, engine::run).unwrap_or_else(|| match start(args) {
        Start::Done(code) => code,
        Start::Analysis(args) => {
            cli::parse(&args).and_then(engine::run).unwrap_or_else(Stop::report)
        }
    });
    ExitCode::from(code as u8)
}
