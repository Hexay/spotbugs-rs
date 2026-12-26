//! The part of `ClassContext` that keeps the analyses of methods while a class is visited.
//!
//! This is more than a way to save time. The analyses use databases that detectors fill, and in the
//! original a detector gets the facts from before an earlier one of the same pass added to them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::transmute;
use std::rc::Rc;

use crate::classfile::{ClassFile, Member};
use crate::dataflow::{Knowledge, MethodAnalyses, Result};
use crate::java::{self, JavaException};

type Kept<'a> = Result<Rc<MethodAnalyses<'a>>>;

/// What an analysis has thrown is thrown again. `'static` stands for the lifetime of the class and
/// the knowledge that every call gets.
#[derive(Default)]
pub struct AnalysisCache(RefCell<HashMap<*const Member, Outcome>>);

type Outcome = std::result::Result<Kept<'static>, JavaException>;

impl AnalysisCache {
    /// # Safety
    /// All calls must get the same class and knowledge, and these must outlive the cache.
    pub unsafe fn analyses<'a>(
        &self,
        class: &'a ClassFile,
        method: &'a Member,
        knowledge: Knowledge<'a>,
    ) -> Kept<'a> {
        let key = std::ptr::from_ref(method);
        let known = self.0.borrow().get(&key).cloned();
        let outcome = known.unwrap_or_else(|| {
            let new = || MethodAnalyses::new(class, method, knowledge).map(Rc::new);
            // SAFETY: it only leaves the cache through the line below.
            let keep = |new| unsafe { transmute::<Kept<'a>, Kept<'static>>(new) };
            let outcome = java::catch(new).map(keep).map_err(JavaException::kept);
            self.0.borrow_mut().insert(key, outcome.clone());
            outcome
        });
        let kept = outcome.unwrap_or_else(|exception| java::throw(exception));
        // SAFETY: only the lifetime changes, back to one that the caller vouches for.
        unsafe { transmute::<Kept<'static>, Kept<'a>>(kept) }
    }
}
