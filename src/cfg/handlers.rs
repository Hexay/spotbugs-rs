//! Port of `ExceptionHandlerMap`.

use std::collections::HashMap;

use super::graph::CatchType;
use super::instruction::Handle;
use super::method_code::{Handler, MethodCode};
use crate::types::{Type, THROWABLE};

pub(super) struct HandlerMap {
    handlers: Vec<Handler>,
    /// By the first instruction of the handler.
    catch_types: HashMap<Handle, CatchType>,
}

impl HandlerMap {
    /// `merge` gives the type of what either of two entries for the same handler catches.
    pub fn new(code: &MethodCode, mut merge: impl FnMut(&Type, &Type) -> Type) -> Self {
        let mut catch_types: HashMap<Handle, CatchType> = HashMap::new();
        for handler in &code.handlers {
            let new = handler.catches.as_deref().map(Type::of_constant);
            let merged = match (catch_types.remove(&handler.handler), new) {
                (Some(Some(known)), Some(new)) => Some(merge(&known, &new)),
                // Merging with a handler for everything keeps the other type, as in the original.
                (Some(Some(known)), None) => Some(known),
                (_, new) => new,
            };
            catch_types.insert(handler.handler, merged);
        }
        Self { handlers: code.handlers.clone(), catch_types }
    }

    pub fn catch_type(&self, start: Handle) -> Option<CatchType> {
        self.catch_types.get(&start).cloned()
    }

    /// The handlers for an instruction, up to the first one that catches everything.
    pub fn around(&self, handle: Handle) -> impl Iterator<Item = &Handler> {
        let mut is_done = false;
        self.handlers.iter().filter(move |handler| {
            let covers = !is_done && (handler.start..=handler.end).contains(&handle);
            is_done |= covers && catches_all(handler);
            covers
        })
    }
}

pub(super) fn catches_all(handler: &Handler) -> bool {
    handler.catches.as_deref().is_none_or(|name| name.replace('/', ".") == THROWABLE)
}
