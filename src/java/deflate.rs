//! `java.util.zip.DeflaterOutputStream` around a `Deflater` without a zlib header.

use std::io::{Error, Result};

use flate2::{Compress, Compression, FlushCompress, Status};

const JAVA_BUFFER: usize = 512;
/// What callers write at once. It decides the size of stored blocks, but not of compressed ones.
const JAVA_CHUNK: usize = 4096;

pub fn deflate(data: &[u8], level: Compression) -> Result<Vec<u8>> {
    let mut deflater = Compress::new(level, false);
    let mut packed = Vec::new();
    for chunk in data.chunks(JAVA_CHUNK) {
        let end = deflater.total_in() + chunk.len() as u64;
        while deflater.total_in() < end {
            let rest = &chunk[chunk.len() - (end - deflater.total_in()) as usize..];
            step(&mut deflater, rest, &mut packed, FlushCompress::None)?;
        }
    }
    while step(&mut deflater, &[], &mut packed, FlushCompress::Finish)? != Status::StreamEnd {}
    Ok(packed)
}

fn step(
    deflater: &mut Compress,
    data: &[u8],
    packed: &mut Vec<u8>,
    flush: FlushCompress,
) -> Result<Status> {
    let mut buffer = [0; JAVA_BUFFER];
    let before = deflater.total_out();
    let status = deflater.compress(data, &mut buffer, flush).map_err(Error::other)?;
    packed.extend_from_slice(&buffer[..(deflater.total_out() - before) as usize]);
    Ok(status)
}
