use crate::java::JavaHashMap;

/// Interned class names. Iteration order feeds the analysis order, so it follows `java.util.HashMap`.
#[derive(Default)]
pub struct DescriptorFactory {
    classes: JavaHashMap<String, ()>,
}

impl DescriptorFactory {
    pub fn intern(&mut self, name: &str) {
        if name != "module-info" {
            self.classes.insert(name.to_owned(), ());
        }
    }

    /// Port of `createClassDescriptorFromSignature`: `Lfoo/Bar;` and `foo/Bar` both name `foo/Bar`.
    pub fn intern_signature(&mut self, signature: &str) {
        let name = signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        self.intern(name.unwrap_or(signature));
    }

    pub fn purge(&mut self, name: &String) {
        self.classes.remove(name);
    }

    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.classes.keys()
    }
}
