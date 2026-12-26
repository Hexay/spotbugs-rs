//! Port of `TestCaseDetector`.

use super::context::ClassContext;
use crate::classfile::Member;

const JUNIT_TESTS: [&str; 2] = ["Lorg/junit/Test;", "Lorg/junit/jupiter/api/Test;"];

/// `likelyTestCase`
pub fn is_likely_test(class: &ClassContext, method: &Member) -> bool {
    let annotations = class.java_annotations(&method.attributes);
    if annotations.iter().any(|found| JUNIT_TESTS.contains(&found.descriptor.as_str())) {
        return true;
    }
    ["test", "assert"].iter().any(|prefix| method.name.starts_with(prefix))
        && class.shared.classes.is_subtype(&class.class.name, "junit/framework/TestCase")
}
