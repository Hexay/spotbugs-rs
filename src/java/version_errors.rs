//! Exceptions of the JDK whose text or frames have changed since Java 11.
//! Compared with Java 11, 17 and 25; where the change is in between comes from the JDK's history.

use super::version::feature;
use super::JavaException;

/// The first version that explains what was null without being asked to.
const HELPFUL_NULLS: u32 = 15;
const CHAR_AT_CHECKED: u32 = 21;
const RANGE_NAMED: u32 = 17;
const RANGE_CHECKED: u32 = 22;

const OUT_OF_BOUNDS: &str = "java.lang.StringIndexOutOfBoundsException";

macro_rules! frames_of_check {
    ($($caller:literal),*) => {
        &[
            "java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java:55)",
            "java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java:52)",
            "java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java:213)",
            "java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java:210)",
            "java.base/jdk.internal.util.Preconditions.outOfBounds(Preconditions.java:98)",
            $($caller),*
        ]
    };
}

/// `reason` is what newer versions tell.
pub fn null_pointer_exception(reason: &str, frames: &[&str]) -> JavaException {
    let message = if feature() >= HELPFUL_NULLS { reason } else { "" };
    JavaException::new("java.lang.NullPointerException", message, frames)
}

/// `"".charAt(0)`
pub fn no_first_character() -> JavaException {
    const OLD: &[&str] = &[
        "java.base/java.lang.StringLatin1.charAt(StringLatin1.java:47)",
        "java.base/java.lang.String.charAt(String.java:693)",
    ];
    const NEW: &[&str] = frames_of_check![
        "java.base/jdk.internal.util.Preconditions.outOfBoundsCheckIndex(Preconditions.java:106)",
        "java.base/jdk.internal.util.Preconditions.checkIndex(Preconditions.java:302)",
        "java.base/java.lang.String.checkIndex(String.java:4904)",
        "java.base/java.lang.StringLatin1.charAt(StringLatin1.java:45)",
        "java.base/java.lang.String.charAt(String.java:1555)"
    ];
    if feature() >= CHAR_AT_CHECKED {
        JavaException::new(OUT_OF_BOUNDS, "Index 0 out of bounds for length 0", NEW)
    } else {
        JavaException::new(OUT_OF_BOUNDS, "String index out of range: 0", OLD)
    }
}

/// `substring(begin)` of a shorter text.
pub fn substring_out_of_range(begin: usize, length: usize) -> JavaException {
    const OLD: &[&str] = &["java.base/java.lang.String.substring(String.java:1841)"];
    const NAMED: &[&str] = &[
        "java.base/java.lang.String.checkBoundsBeginEnd(String.java:4606)",
        "java.base/java.lang.String.substring(String.java:2709)",
        "java.base/java.lang.String.substring(String.java:2682)",
    ];
    const CHECKED: &[&str] = frames_of_check![
        "java.base/jdk.internal.util.Preconditions.outOfBoundsCheckFromToIndex(Preconditions.java:112)",
        "java.base/jdk.internal.util.Preconditions.checkFromToIndex(Preconditions.java:349)",
        "java.base/java.lang.String.checkBoundsBeginEnd(String.java:4937)",
        "java.base/java.lang.String.substring(String.java:2899)",
        "java.base/java.lang.String.substring(String.java:2872)"
    ];
    let (message, frames) = if feature() >= RANGE_CHECKED {
        (format!("Range [{begin}, {length}) out of bounds for length {length}"), CHECKED)
    } else if feature() >= RANGE_NAMED {
        (format!("begin {begin}, end {length}, length {length}"), NAMED)
    } else {
        (format!("String index out of range: {}", length as i64 - begin as i64), OLD)
    };
    JavaException::new(OUT_OF_BOUNDS, &message, frames)
}
