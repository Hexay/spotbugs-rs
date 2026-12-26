//! Emulation of JDK behaviour that leaks into SpotBugs output.

mod big_decimal;
mod big_integer;
mod bucket;
pub mod character;
mod date;
mod date_text;
mod deflate;
mod decimal;
mod exception;
mod file;
mod gzip;
mod hash_map;
mod intern;
mod locale;
mod number;
mod properties;
pub mod regex;
mod sha1;
mod system_out;
mod tree;
mod unchecked;
mod unescape;
mod tree_map;
mod uri;
mod version;
mod version_errors;
mod time_zone;
mod xml;
mod zip_extra;
mod zip_output;

use std::cmp::Ordering;

pub use big_decimal::BigDecimal;
pub use big_integer::BigInteger;
pub use date::parse_date;
pub use date_text::date_to_string;
pub use time_zone::{local_millis, local_zone};
pub use exception::{JavaException, FRAMES_OF_READ, FRAMES_OF_WRITE};
pub use file::{absolute_path, java_path};
pub use gzip::gzip_output;
pub use hash_map::{hash_all, string_hash, table_order, JavaHash, JavaHashMap};
pub use intern::intern;
pub use locale::language;
pub use number::{double_to_string, exact_decimal, float_to_string};
pub use properties::read_properties;
pub use sha1::sha1;
pub use system_out::{print_hiding_errors, system_out};
pub use tree_map::TreeMap;
pub use unchecked::{catch, silence_caught_panics, throw};
pub use unescape::unescape_xml;
pub use uri::{file_uri, file_uri_hash, is_relative_uri, quote};
pub use version::{capacity_for, set_version};
pub use version_errors::{no_first_character, null_pointer_exception, substring_out_of_range};
pub use xml::parse_xml;
pub use zip_extra::times_in;
pub use zip_output::{NewEntry, ZipOutput};

/// `System.lineSeparator()`, which `println` and `%n` write.
pub const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// Whether the text looks like a Java identifier; unusual characters are not told apart.
pub fn is_identifier(name: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    name.chars().all(is_part) && name.starts_with(|c: char| !c.is_numeric())
}

/// `StandardCharsets.UTF_8.encode(s).array()`: the encoder's whole buffer, with trailing zeros.
pub fn utf8_encoder_buffer(s: &str) -> Vec<u8> {
    const AVERAGE_BYTES_PER_CHAR: f32 = 1.1;
    let mut capacity = (s.encode_utf16().count() as f32 * AVERAGE_BYTES_PER_CHAR) as usize;
    while capacity < s.len() {
        capacity = 2 * capacity + 1;
    }
    let mut buffer = s.as_bytes().to_vec();
    buffer.resize(capacity, 0);
    buffer
}

/// `String.compareTo`: UTF-16 order, which differs from UTF-8 order for surrogate pairs.
pub fn compare_strings(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
