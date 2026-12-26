//! Compares `spotbugs::java::regex` and `character` with the real JDK. Needs `java` 11 on PATH.

mod oracle;

use oracle::run_java;
use spotbugs::java::character::{to_lower_case, to_upper_case};
use spotbugs::java::regex::{
    CompileError, Groups, Pattern, Subject, CASE_INSENSITIVE, COMMENTS, DOTALL, LITERAL, MULTILINE,
    UNICODE_CASE, UNIX_LINES,
};

const UNICODE_CLASSES: i32 = 0x100;

const PATTERNS: &str = r#"abc
a|b|ab
(a|ab)(c|bcd)(d*)
(a+|b)*
(a+|b)+?c
(?:(ab)*c)*
((ab)*c)+
(ab)*
(ab){2}
(ab){1,2}?c
(ab)*+a
(a)|(b)|c
(a?)*
(a*)*
(a*)+
(a|b){2,3}
(a|b){2,3}?
(a|b){2,}c?
((a)|b)*
((a)|(b))*c
(a(b)?)+
(a(b)?)*?c
(?>a|ab)c
(?>a*)a
a*+a
a++b
[ab]*?b
a??b
a?+a
(a)?b
(a)??b
(a)?+b
(\w+)\s\1
(a)(b)\2\1
(a|b)*\1
(?<x>a)\k<x>
(?i)(a)\1
\10(a)
(a)(?=b)
(?=(a))a?b
(?=(a))?a
(?!ab)a
(?<=a)b
(?<=ab|c)b
(?<=a{1,2})b
(?<!a)b
(?<=(a))b
^a
a$
^$
^
$
(?m)^
(?m)$
(?m)^b.*$
\Aa
b\Z
b\z
\Ga
\bab\b
\Ba
\b
\w+
\W+
\d+
\D
\s+
\S+
\h\H?
\v
\V+
\R
a\Rb
(\R)+
.
.*
.+?
(?s).*
(?d).*
[a-c]+
[^a-c]+
[a-c&&[^b]]+
[a-c&&b]
[ab&&[bc]d]+
[a-z&&[^m-p]&&[^b]]+
[a[bc]]+
[]a]+
[&a]
[\w&&[^\d]]+
[\\\]]
(?i)abc
(?i)[a-c]+
(?i)[abc]+
(?iu)\u00c9
(?iu)[\u00e0-\u00ff]+
(?iu)k\u212a?
(?i)\u00c9
\p{Lower}+
\p{Upper}
\P{L}+
\p{Lu}
\pL+
\p{IsAlphabetic}+
\p{IsWhite_Space}+
\p{Punct}+
\p{javaLowerCase}+
\p{javaJavaIdentifierStart}+
\p{gc=Nd}+
(\p{javaJavaIdentifierStart}(\p{javaJavaIdentifierPart}|\$)*)(/(\p{javaJavaIdentifierStart}(\p{javaJavaIdentifierPart}|\$)*))*
[a-zA-Z_$][\w$]*(\.[a-zA-Z_$][\w$]*)*
([a-z]+)-([0-9]{2,4})
\Q.*\E+
\x{1F600}
[\x{1F600}a]+
[^a]
\x61\0141
\t|\x20
(?x) a b # comment
(a)|b\1
(((a)|b)*c)*
(?:(a)|(b))+
(?:(?=(a))a|b)*
(?:a(?=(b)?)b?)*
(a|b|ab)*c
(x+x+)+y
((a|b)(a|b))*
(?:(a)|b){2}
(ab|a)(bc)?$
.*(a).*
(.*?)(a)(.*)
((.)(.))*
(?:(.)\1)+
()|a
(|a)+
(a|)+?b
\$\{([^}]+)\}
[
a{2
(?<n
"#;

const TEXTS: [&str; 36] = [
    "", "a", "b", "ab", "abc", "abcd", "aab", "aaaa", "abab", "ababc", "abcabc", "ababcabc",
    "babab", "aa", "abba", "acbc", "a b", "a a", "ab ab", "a\nb", "a\r\nb\n", "\r\n", "b\n",
    "ABC", "aBcK\u{212a}", "é É", "java/util/Map$Entry", "java.util.Map", "abc-123",
    "xxxxxxxxxx", "😀a😀", "a\u{301}b", "a]&\\", ".*.*", "${ab} ${c}", "\t 1٣\u{85}",
];

fn encode(text: &str) -> String {
    text.encode_utf16().map(|unit| format!("{unit:04x}")).collect()
}

fn describe_groups(kind: &str, groups: Option<&Groups>, count: usize) -> String {
    let Some(groups) = groups else { return "-".to_owned() };
    let ranges = groups[..count].iter().map(|[start, end]| format!("[{start},{end}]"));
    format!("{kind}{}", ranges.collect::<String>())
}

fn describe(flags: i32, pattern: &str, text: &str) -> String {
    let pattern = match Pattern::compile(pattern, flags) {
        Ok(pattern) => pattern,
        Err(CompileError::Syntax(_)) => return "invalid".to_owned(),
        Err(CompileError::Unsupported) => return "unsupported".to_owned(),
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut subject = Subject::new(&text);
    let count = pattern.group_count;
    let at_start = |to_end| pattern.match_at_start(&subject, to_end).unwrap();
    let mut parts = vec![
        describe_groups("m", at_start(true).as_ref(), count),
        describe_groups("l", at_start(false).as_ref(), count),
    ];
    let mut start = 0;
    while let Some(groups) = pattern.search(&subject, start).unwrap() {
        parts.push(describe_groups("f", Some(&groups), count));
        let [first, last] = groups[0].map(|at| at as usize);
        subject.previous_end = last;
        start = if first == last { last + 1 } else { last };
    }
    parts.join(" ")
}

#[test]
fn matches_like_the_jdk() {
    let flag_sets = [
        0,
        CASE_INSENSITIVE,
        CASE_INSENSITIVE | UNICODE_CASE,
        MULTILINE | DOTALL,
        UNIX_LINES | MULTILINE,
        UNICODE_CLASSES,
        COMMENTS,
        LITERAL,
    ];
    let mut cases = Vec::new();
    for flags in flag_sets {
        for pattern in PATTERNS.lines() {
            cases.extend(TEXTS.iter().map(|text| (flags, pattern, *text)));
        }
    }
    let input: String = cases
        .iter()
        .map(|(flags, pattern, text)| format!("{flags}\t{}\t{}\n", encode(pattern), encode(text)))
        .collect();
    let jdk = run_java("RegexMatches", &input);
    assert_eq!(jdk.lines().count(), cases.len());
    let differing: Vec<String> = cases
        .iter()
        .zip(jdk.lines())
        .filter_map(|(case, jdk)| {
            let ours = describe(case.0, case.1, case.2);
            (ours != jdk).then(|| format!("{case:?}\n  ours {ours}\n  jdk  {jdk}"))
        })
        .collect();
    let shown = differing.iter().take(25).cloned().collect::<Vec<_>>().join("\n");
    assert!(differing.is_empty(), "{} of {}:\n{shown}", differing.len(), cases.len());
}

#[test]
fn characters_match_the_jdk() {
    let jdk = run_java("Characters", "");
    let (runs, cases) = jdk.split_once("\n\n").unwrap();
    let ours = include_str!("../resources/characters.txt").replace('\r', "");
    assert!(ours.trim_end() == runs, "resources/characters.txt is not up to date");
    let mut changed = Vec::new();
    for ch in 0..=0x10ffff {
        let (upper, lower) = (to_upper_case(ch), to_lower_case(ch));
        if (upper, lower) != (ch, ch) {
            changed.push(format!("{ch} {upper} {lower}"));
        }
    }
    let jdk: std::collections::HashSet<&str> = cases.lines().collect();
    let ours: std::collections::HashSet<&str> = changed.iter().map(String::as_str).collect();
    let mut differing: Vec<_> = jdk.symmetric_difference(&ours).collect();
    differing.sort();
    assert!(differing.is_empty(), "{differing:?}");
}
