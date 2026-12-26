use std::io::Write;

use flate2::write::GzEncoder;
use flate2::{Compression, GzBuilder};

/// `new GZIPOutputStream(out)`
pub fn gzip_output<W: Write>(out: W) -> GzEncoder<W> {
    // JDK 16 and later write 255.
    const OPERATING_SYSTEM: u8 = 0;
    GzBuilder::new().operating_system(OPERATING_SYSTEM).write(out, Compression::default())
}
