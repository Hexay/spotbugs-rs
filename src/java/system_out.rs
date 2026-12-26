//! `System.out.print`

use std::fmt::Arguments;
use std::io::{stdout, IsTerminal, Write};

/// A `PrintStream` hides its errors.
pub fn print_hiding_errors(mut stream: impl Write, text: Arguments) {
    let _ = stream.write_all(text.to_string().as_bytes());
}

/// Prints in the code page of the system, or as it is on a console.
pub fn system_out(text: &str) {
    let mut out = stdout().lock();
    let written = if text.is_ascii() || out.is_terminal() {
        out.write_all(text.as_bytes())
    } else {
        out.write_all(&text.chars().flat_map(encode).collect::<Vec<_>>())
    };
    // See `print_hiding_errors`.
    let _ = written;
}

#[cfg(windows)]
fn encode(character: char) -> Vec<u8> {
    #[link(name = "kernel32")]
    extern "system" {
        fn WideCharToMultiByte(
            code_page: u32, flags: u32, wide: *const u16, wide_length: i32, bytes: *mut u8,
            length: i32, default: *const u8, used_default: *mut i32,
        ) -> i32;
    }
    const NO_BEST_FIT: u32 = 0x400;
    if character.is_ascii() {
        return vec![character as u8];
    }
    // Windows encodes the C1 controls that Java has no byte for.
    if ('\u{80}'..='\u{9f}').contains(&character) {
        return vec![b'?'];
    }
    let mut units = [0; 2];
    let wide = character.encode_utf16(&mut units);
    let mut bytes = [0; 8];
    let mut used_default = 0;
    // SAFETY: both buffers are passed with their own lengths, and the default ends with a zero.
    let length = unsafe {
        WideCharToMultiByte(
            0, NO_BEST_FIT, wide.as_ptr(), wide.len() as i32, bytes.as_mut_ptr(),
            bytes.len() as i32, b"?\0".as_ptr(), &mut used_default,
        )
    };
    if used_default != 0 || length <= 0 { vec![b'?'] } else { bytes[..length as usize].to_vec() }
}

#[cfg(not(windows))]
fn encode(character: char) -> Vec<u8> {
    character.to_string().into_bytes()
}
