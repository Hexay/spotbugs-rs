use std::rc::Rc;

/// The HTTP request parameter that a tainted value comes from. The original compares these by
/// identity.
#[derive(Debug)]
pub struct HttpParameterInjection {
    pub parameter: Option<Rc<str>>,
    pub pc: i32,
}

pub fn is_same(
    a: &Option<Rc<HttpParameterInjection>>,
    b: &Option<Rc<HttpParameterInjection>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}
