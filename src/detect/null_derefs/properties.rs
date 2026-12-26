//! What decides about the priority of a dereference of null.

use super::MethodSearch;
use crate::bugs::{warning_properties, WarningProperties};
use crate::cfg::Location;
use crate::detect::context::ACC_PRIVATE;
use crate::detect::method_context::line_at;

warning_properties! {
    "edu.umd.cs.findbugs.detect.NullDerefProperty";
    LONG_RANGE_NULL_SOURCE "LONG_RANGE_NULL_SOURCE" AtMostMedium
    ALWAYS_ON_EXCEPTION_PATH "ALWAYS_ON_EXCEPTION_PATH" AtMostMedium
    DEREFS_ARE_CLONED "DEREFS_ARE_CLONED" AtMostMedium
    CLOSING_NULL "CLOSING_NULL" PeggedHigh
    DEREFS_ARE_INLINED_FINALLY_BLOCKS "DEREFS_ARE_INLINED_FINALLY_BLOCKS" AtMostMedium
    DEREFS_IN_CATCH_BLOCKS "DEREFS_IN_CATCH_BLOCKS" AtMostMedium
    // Only used with `-relaxed`, which ignores the adjustments.
    CHECKED_VALUE "CHECKED_VALUE" None
    WOULD_HAVE_BEEN_A_KABOOM "WOULD_HAVE_BEEN_A_KABOOM" None
    CREATED_DEAD_CODE "CREATED_DEAD_CODE" None
}

warning_properties! {
    "edu.umd.cs.findbugs.detect.NullArgumentWarningProperty";
    ARG_DEFINITELY_NULL "ARG_DEFINITELY_NULL" None
    MONOMORPHIC_CALL_SITE "MONOMORPHIC_CALL_SITE" None
    ALL_DANGEROUS_TARGETS "ALL_DANGEROUS_TARGETS" None
    ACTUAL_PARAMETER_GUARANTEED_NULL "ACTUAL_PARAMETER_GUARANTEED_NULL" None
}

warning_properties! {
    "edu.umd.cs.findbugs.detect.DoomedCodeWarningProperty";
    DOOMED_CODE "DOOMED_CODE" AtMostMedium
}

warning_properties! {
    "edu.umd.cs.findbugs.props.GeneralWarningProperty";
    ON_EXCEPTION_PATH "ON_EXCEPTION_PATH" None
    IN_UNCALLABLE_METHOD "IN_UNCALLABLE_METHOD" AtMostLow
    FALSE_POSITIVE "FALSE_POSITIVE" FalsePositive
}

impl MethodSearch<'_, '_> {
    /// `addPropertiesForDereferenceLocations`
    pub(super) fn add_location_properties(
        &self,
        properties: &mut WarningProperties,
        locations: &[Location],
        is_consistent: bool,
    ) {
        let method = self.method;
        let pcs = || locations.iter().map(|at| self.position(*at));
        if pcs().all(|pc| method.catches_null_explicitly(pc)) {
            properties.add(FALSE_POSITIVE);
            return;
        }
        if locations.iter().all(|at| self.is_doomed(*at)) {
            properties.add(DOOMED_CODE);
        }
        let is_unique = self.has_unique_line(locations);
        if pcs().all(|pc| method.catches_null_explicitly(pc) || method.catches_null_indirectly(pc)) {
            let is_ignored = !is_unique || self.is_test();
            properties.add(if is_ignored { FALSE_POSITIVE } else { DEREFS_IN_CATCH_BLOCKS });
        }
        if !is_consistent && !is_unique {
            properties.add(DEREFS_ARE_CLONED);
        }
        self.add_method_properties(properties);
    }

    /// `addPropertiesForMethodContainingWarning`
    pub(super) fn add_method_properties(&self, properties: &mut WarningProperties) {
        let called = &self.method.class.shared.called_methods;
        if self.method.method.access & ACC_PRIVATE != 0 && !called.is_called(&self.id) {
            properties.add(IN_UNCALLABLE_METHOD);
        }
    }

    /// Whether the method never returns normally from here.
    // TODO: log errors.
    fn is_doomed(&self, at: Location) -> bool {
        let fact = self.analyses.return_path_types().and_then(|types| types.at(at));
        fact.is_ok_and(|can_return| can_return == Some(false))
    }

    /// Whether one of the locations is on a line that the compiler did not copy.
    fn has_unique_line(&self, locations: &[Location]) -> bool {
        let handlers = &self.method.code.handlers;
        let table = self.method.line_numbers();
        let Some(table) = table.filter(|_| handlers.iter().any(|h| h.catch_type == 0)) else {
            return true;
        };
        let mut lines = locations.iter().map(|at| line_at(table, self.position(*at) as usize));
        lines.any(|line| line > 0 && !self.repeated.contains(&line))
    }

    pub(super) fn is_duplicated(
        &self,
        properties: &mut WarningProperties,
        at: Location,
        is_consistent: bool,
    ) -> bool {
        if is_consistent || properties.contains(DEREFS_ARE_CLONED) {
            return !is_consistent;
        }
        let is_inlined = self.cfg.locations_of(at.handle).count() > 1;
        if is_inlined {
            properties.add(DEREFS_ARE_INLINED_FINALLY_BLOCKS);
        }
        is_inlined
    }
}
