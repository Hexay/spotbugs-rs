//! Parses every class in the JDK image and the oracle's bundled jars.
//! Needs JAVA_HOME (JDK 9+) and the SpotBugs release unpacked under `oracle/`.

use std::path::{Path, PathBuf};

use spotbugs::classfile;
use spotbugs::classpath::{JImage, Jar};

fn jdk_image() -> JImage {
    let home = PathBuf::from(std::env::var("JAVA_HOME").expect("JAVA_HOME"));
    JImage::open(&home.join("lib/modules")).unwrap()
}

#[test]
fn parses_every_jdk_class() {
    let image = jdk_image();
    let mut count = 0;
    for name in image.class_names() {
        let class = classfile::parse(image.class_bytes(name).unwrap().unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        if !name.ends_with("module-info") {
            assert_eq!(class.name, name);
        }
        count += 1;
    }
    println!("{count} JDK classes parsed");
    assert!(count > 10_000);
}

#[test]
fn reads_object_from_image() {
    let image = jdk_image();
    let object = classfile::parse(image.class_bytes("java/lang/Object").unwrap().unwrap()).unwrap();
    assert_eq!(object.superclass, None);
    assert!(object.methods.iter().any(|m| m.name == "hashCode" && m.descriptor == "()I"));
    assert!(image.class_bytes("no/such/Class").unwrap().is_none());
}

#[test]
fn parses_every_oracle_jar_class() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let oracle = std::env::var_os("ORACLE_DIR").map_or(root.join("oracle"), PathBuf::from);
    let lib = oracle.join("spotbugs-4.10.5/lib");
    let mut count = 0;
    for file in std::fs::read_dir(lib).unwrap() {
        let path = file.unwrap().path();
        if path.extension().map_or(true, |e| e != "jar") {
            continue;
        }
        let mut jar = Jar::open(&path).unwrap();
        for name in jar.entry_names().iter().filter(|n| n.ends_with(".class")) {
            let data = jar.read(name).unwrap().unwrap();
            classfile::parse(&data).unwrap_or_else(|e| panic!("{}!{name}: {e}", path.display()));
            count += 1;
        }
    }
    println!("{count} jar classes parsed");
    assert!(count > 5_000);
}
