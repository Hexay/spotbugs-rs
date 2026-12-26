//! Compares the iteration order of `JavaHashMap` with the real JDK. Needs `java` 11+ on PATH.

mod oracle;

use oracle::run_java;
use spotbugs::classpath::JImage;
use spotbugs::java::{string_hash, JavaHashMap};

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 8) as usize % limit
    }
}

/// Changes a map and a `HashMap` of the JDK in the same way.
#[derive(Default)]
struct Session {
    map: JavaHashMap<String, ()>,
    script: String,
    expected: String,
}

impl Session {
    fn apply(&mut self, command: char, key: &str) {
        self.script += &format!("{command}{key}\n");
        match command {
            '+' => drop(self.map.insert(key.to_owned(), ())),
            '*' => drop(self.map.compute_if_absent(key.to_owned(), || ())),
            '-' => drop(self.map.remove(&key.to_owned())),
            '~' => self.map.retain(|k, _| !k.ends_with(key)),
            '0' => self.map = JavaHashMap::new(),
            _ => {
                let keys: Vec<&str> = self.map.keys().map(String::as_str).collect();
                self.expected += &(keys.join(" ") + "\n");
            }
        }
    }

    fn check(self) {
        let actual = run_java("HashOrder", &self.script);
        for (i, (ours, jdk)) in self.expected.lines().zip(actual.lines()).enumerate() {
            assert!(ours == jdk, "iteration order differs at dump {i}:\n{ours}\n{jdk}");
        }
        assert_eq!(self.expected.len(), actual.len());
    }
}

#[test]
fn matches_jdk_for_class_names() {
    let home = std::env::var("JAVA_HOME").expect("JAVA_HOME");
    let image = JImage::open(&std::path::Path::new(&home).join("lib/modules")).unwrap();
    let mut names: Vec<String> = image.class_names().map(str::to_owned).collect();
    names.sort();
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let mut session = Session::default();
    for step in 0..60_000 {
        let command = if random.below(4) == 0 { '-' } else { '+' };
        session.apply(command, &names[random.below(names.len())]);
        if step < 200 || step % 5_000 == 0 {
            session.apply('?', "");
        }
    }
    session.check();
}

/// Keys that share a bucket of any table up to 1024, some of them with equal hashes.
fn colliding_names() -> Vec<String> {
    const EQUAL: [&str; 3] = ["Aa", "BB", "C#"];
    let spread = |name: &String| {
        let hash = string_hash(name) as u32;
        (hash ^ hash >> 16) & 1023
    };
    let mut names: Vec<String> = (0..81)
        .map(|n| [n / 27, n / 9 % 3, n / 3 % 3, n % 3].map(|digit| EQUAL[digit]).concat())
        .collect();
    let slot = spread(&names[0]);
    let others = (0..).map(|n| format!("k{n}")).filter(|name| spread(name) & !512 == slot & !512);
    names.extend(others.take(150));
    names
}

#[test]
fn matches_jdk_for_crowded_buckets() {
    let names = colliding_names();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut session = Session::default();
    for round in 0..120 {
        session.apply('0', "");
        let is_added_first = round % 2 == 0;
        let keys = 12 + random.below(names.len() - 12);
        let start = random.below(names.len() - keys + 1);
        // Enlarges the table, so that trees can appear early.
        (0..random.below(200)).for_each(|n| session.apply('+', &format!("filler{n}")));
        for step in 0..400 {
            let key = &names[start + random.below(keys)];
            let is_shrinking = step / 100 % 2 == 1;
            match random.below(10) {
                0 | 1 => session.apply('-', key),
                2..=6 if is_shrinking => session.apply('-', key),
                7 if step % 7 == 0 => session.apply('~', &key[key.len() - 1..]),
                _ => session.apply(if is_added_first { '*' } else { '+' }, key),
            }
            if step % 5 == 0 {
                session.apply('?', "");
            }
        }
    }
    session.check();
}
