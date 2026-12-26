//! Port of `ProgramPoint`.

use std::rc::Rc;

use super::MemberId;
use crate::java::{hash_all, JavaHash, JavaHashMap};

/// An instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramPoint {
    pub method: Rc<MemberId>,
    pub pc: i32,
}

/// A `HashSet`.
pub type ProgramPoints = JavaHashMap<ProgramPoint, ()>;

impl JavaHash for ProgramPoint {
    fn java_hash(&self) -> i32 {
        hash_all(&[self.method.java_hash(), self.pc])
    }
}
