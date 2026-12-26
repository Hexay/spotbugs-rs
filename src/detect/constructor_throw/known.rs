//! `knownMethodsToThrownExceptions`, with its wrong descriptors.

const ARGUMENT: &str = "java/lang/IllegalArgumentException";
const BOUNDS: &str = "java/lang/IndexOutOfBoundsException";
const STATE: &str = "java/lang/IllegalStateException";
const NULL: &str = "java/lang/NullPointerException";

/// Exceptions and descriptors, where `O` is `Object`, `S` is `String` and `Q` is `CharSequence`.
type Entry = (&'static str, &'static [&'static str], &'static [&'static str]);

const OBJECTS: &[Entry] = &[
    ("requireNonNull", &[NULL], &["(O)O", "(OS)O", "(OLjava.util.function.Supplier;)O"]),
    ("requireNonNullElse", &[NULL], &["(OO)O"]),
    ("requireNonNullElseGet", &[NULL], &["(OLjava.util.function.Supplier;)O"]),
    ("toIdentityString", &[NULL], &["(O)S"]),
    ("checkIndex", &[BOUNDS], &["(II)I"]),
    ("checkFromIndexSize", &[BOUNDS], &["(JJ)J", "(III)I", "(JJJ)J"]),
    ("checkFromToIndex", &[BOUNDS], &["(III)I", "(JJJ)J"]),
];

const PRECONDITIONS: &[Entry] = &[
    ("checkElementIndex", &[ARGUMENT, BOUNDS], &["(II)I", "(IIS)I"]),
    ("checkPositionIndex", &[ARGUMENT, BOUNDS], &["(II)I", "(IIS)I"]),
    ("checkPositionIndexes", &[ARGUMENT, BOUNDS], &["(II)I"]),
];

const VALIDATE: &[Entry] = &[
    ("exclusiveBetween", &[ARGUMENT], BETWEEN),
    ("finite", &[ARGUMENT], &["(D)V", "(DS[O)V"]),
    ("inclusiveBetween", &[ARGUMENT], BETWEEN),
    (
        "isAssignableFrom",
        &[ARGUMENT],
        &["(Ljava.lang.Class;Ljava.lang.Class;)V", "(Ljava.lang.Class;Ljava.lang.Class;S[O)V"],
    ),
    ("isInstanceOf", &[ARGUMENT], &["(Ljava.lang.Class;O)V", "(Ljava.lang.Class;OS[O)V"]),
    (
        "isTrue",
        &[ARGUMENT],
        &["(Z)V", "(ZSD)V", "(ZSL)V", "(ZS[O)V", "(ZLjava.util.function.Supplier;)V"],
    ),
    ("matchesPattern", &[ARGUMENT], &["(QS)V", "(QSS[O)V"]),
    (
        "noNullElements",
        &[ARGUMENT, NULL],
        &[
            "(Ljava.lang.Iterable;)Ljava.lang.Iterable;",
            "(Ljava.lang.Iterable;S[O)Ljava.lang.Iterable;",
            "([O)[O",
            "([OS[O)[O",
        ],
    ),
    ("notBlank", &[ARGUMENT, NULL], &["(Q)[Q", "(QS[O)[Q"]),
    (
        "notEmpty",
        &[ARGUMENT, NULL],
        &[
            "(Ljava.util.Collection;)Ljava.util.Collection;",
            "(Ljava.util.Map;)Ljava.util.Map;",
            "(Q)Q",
            "(Ljava.util.Collection;S[O)Ljava.util.Collection;",
            "(Ljava.util.Map;S[O)Ljava.util.Map;",
            "(QS[O)Q",
            "([OS[O)[O",
        ],
    ),
    ("notNaN", &[ARGUMENT], &["(D)V", "(DS[O)V"]),
    ("notNull", &[NULL], &["(O)O", "(OS[O)O"]),
    (
        "validIndex",
        &[BOUNDS, NULL],
        &[
            "(Ljava.util.Collection;I)Ljava.util.Collection;",
            "(QI)Q",
            "(Ljava.util.Collection;IS[O)Ljava.util.Collection;",
            "(QIS[O)Q",
            "([OI)[O",
            "([OIS[O)[O",
        ],
    ),
    ("validState", &[STATE], &["(Z)V", "(ZS[O)V"]),
];

const BETWEEN: &[&str] = &["(DDD)V", "(DDDS)V", "(JJJ)V", "(JJJS)V", "(OOO)V", "(OOOS[O)V"];

/// `method` is a name from `qualified_name`.
pub fn known_exceptions(method: &str) -> &'static [&'static str] {
    let Some((qualified_name, descriptor)) = method.split_once(" : ") else { return &[] };
    let Some((class, name)) = qualified_name.rsplit_once('.') else { return &[] };
    let descriptor = descriptor
        .replace("Ljava.lang.Object;", "O")
        .replace("Ljava.lang.String;", "S")
        .replace("Ljava.lang.CharSequence;", "Q");
    let table = match class {
        "java.util.Objects" => OBJECTS,
        "com.google.common.base.Preconditions" => match name {
            "checkArgument" if is_check(&descriptor, "(Z", ")V") => return &[ARGUMENT],
            "checkState" if is_check(&descriptor, "(Z", ")V") => return &[STATE],
            "checkNotNull" if is_check(&descriptor, "(O", ")O") => return &[NULL],
            _ => PRECONDITIONS,
        },
        "org.apache.commons.lang3.Validate" => VALIDATE,
        _ => return &[],
    };
    let found = table.iter().find(|(known, _, descriptors)| {
        *known == name && descriptors.contains(&descriptor.as_str())
    });
    found.map_or(&[], |(_, exceptions, _)| exceptions)
}

/// Whether the parameters after the first one are a message with up to four arguments.
fn is_check(descriptor: &str, start: &str, end: &str) -> bool {
    let message = descriptor.strip_prefix(start).and_then(|rest| rest.strip_suffix(end));
    message.is_some_and(|message| {
        matches!(message, "" | "O" | "S[O" | "SOOO" | "SOOOO")
            || message.strip_prefix('S').is_some_and(|arguments| {
                matches!(arguments.len(), 1 | 2)
                    && arguments.chars().all(|argument| "CIJO".contains(argument))
            })
    })
}
