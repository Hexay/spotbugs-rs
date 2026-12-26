//! Prints how BCEL fails at the classes of jars, to compare that with the original.

use std::error::Error;
use std::fs::File;
use std::io::{Read, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut out = std::io::stdout().lock();
    for path in std::env::args().skip(1) {
        writeln!(out, "== {path}")?;
        let mut jar = zip::ZipArchive::new(File::open(path)?)?;
        for index in 0..jar.len() {
            let mut entry = jar.by_index(index)?;
            let name = entry.name().to_owned();
            if !name.ends_with(".class") {
                continue;
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            match spotbugs::bcel::check(&data, &name) {
                Ok(()) => writeln!(out, "{name}: fine")?,
                Err(failure) => {
                    let trace = failure.exception.stack_trace().replace('\r', "");
                    write!(out, "{name}: io={} {trace}", failure.is_io_error)?;
                }
            }
        }
    }
    Ok(())
}
