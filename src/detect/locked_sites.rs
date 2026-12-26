//! Port of `MultiThreadedCodeIdentifierUtils.isLocked`.

use std::collections::HashSet;
use std::rc::Rc;

use super::method_context::MethodContext;
use crate::dataflow::Result;

/// The positions of the instructions that run with a lock held.
pub type LockedSites = Rc<HashSet<i32>>;

impl MethodContext<'_> {
    /// `None` if the method cannot be analyzed, for which the original goes on with the locks of the
    /// method before.
    // TODO: log the error.
    pub fn locked_sites(&self) -> Option<LockedSites> {
        self.find_locked_sites().ok().map(Rc::new)
    }

    fn find_locked_sites(&self) -> Result<HashSet<i32>> {
        let analyses = self.analyses()?;
        let locks = analyses.locks()?;
        let cfg = &analyses.cfg;
        let is_locked = |at| locks.at(at).is_ok_and(|locks| !locks.locks_nothing());
        let sites = cfg.locations().filter(|at| is_locked(*at));
        Ok(sites.map(|at| cfg.code.position(at.handle)).collect())
    }
}
