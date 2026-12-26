//! Unchecked exceptions, which pass through all callers up to one that catches them.
//! Only for those that the original throws as well.

use std::any::Any;
use std::cell::Cell;
use std::panic::{catch_unwind, resume_unwind, set_hook, take_hook, AssertUnwindSafe};

use super::JavaException;

thread_local! {
    static CATCHERS: Cell<usize> = const { Cell::new(0) };
}

pub fn throw(exception: JavaException) -> ! {
    resume_unwind(Box::new(exception))
}

/// `catch (RuntimeException e)`. What `action` has changed so far stays as it is.
/// Panics count as well: what is out of bounds here mostly is so in the original.
pub fn catch<T>(action: impl FnOnce() -> T) -> Result<T, JavaException> {
    CATCHERS.set(CATCHERS.get() + 1);
    let outcome = catch_unwind(AssertUnwindSafe(action));
    CATCHERS.set(CATCHERS.get() - 1);
    outcome.map_err(|panic| match panic.downcast() {
        Ok(exception) => *exception,
        Err(panic) => of_panic(&*panic),
    })
}

/// Keeps panics quiet that `catch` is going to turn into exceptions.
pub fn silence_caught_panics() {
    let report = take_hook();
    set_hook(Box::new(move |info| {
        if CATCHERS.get() == 0 || std::env::var_os("RUST_BACKTRACE").is_some() {
            report(info);
        }
    }));
}

fn of_panic(panic: &(dyn Any + Send)) -> JavaException {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or_default();
    JavaException::new("java.lang.IndexOutOfBoundsException", text, &[])
}
