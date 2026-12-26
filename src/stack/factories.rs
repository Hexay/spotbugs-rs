//! Calls whose results `OpcodeStack` knows without looking at the method: servlet requests and
//! collection factories.

use std::rc::Rc;

use super::constant::Constant;
use super::injection::HttpParameterInjection;
use super::item::{Item, Source};
use super::kind::SpecialKind::ServletRequestTainted;
use super::machine::OpcodeStack;
use super::operands::{argument_count, At, Result};
use crate::classfile::MemberRef;

const ARRAY_LIST_OF_ARRAYS: &str = "Ljava/util/Arrays$ArrayList;";

impl OpcodeStack {
    /// Calls that return tainted data from an HTTP request.
    pub(super) fn reads_request(&mut self, at: &At, called: MemberRef) -> Result<bool> {
        let is_reader = matches!(called.name, "getParameter" | "getQueryString" | "getHeader");
        if !is_reader || !is_servlet_type(called.class, &["HttpServletRequest", "ServletRequest"]) {
            return Ok(false);
        }
        let mut result = Item::new("Ljava/lang/String;").of_kind(ServletRequestTainted);
        let argument = self.pop()?;
        if called.name != "getQueryString" {
            self.pop()?;
        }
        if called.name == "getParameter" {
            let parameter = match &argument.borrow().constant {
                Some(Constant::String(name)) => Some(name.clone()),
                _ => None,
            };
            result.injection = Some(Rc::new(HttpParameterInjection { parameter, pc: at.pc() }));
        }
        result.source = Some(Source::Method(at.called_method()?));
        self.push(result.at_pc(at.pc()));
        Ok(true)
    }

    /// Static methods that return collections of a known class.
    pub(super) fn call_factory(&mut self, called: MemberRef) -> Result<bool> {
        if (called.class, called.name) == ("java/util/Arrays", "asList") {
            self.pop()?;
            self.push(Item::new(ARRAY_LIST_OF_ARRAYS));
            return Ok(true);
        }
        let wraps_list = called.class == "java/util/Collections"
            && called.descriptor == "(Ljava/util/List;)Ljava/util/List;";
        let list = if wraps_list { self.pop().map(Some)? } else { None };
        let wraps_array =
            list.as_ref().is_some_and(|list| *list.borrow().signature == *ARRAY_LIST_OF_ARRAYS);
        if let Some(returned) = immutable_type(called.class, called.name) {
            self.pop_many(argument_count(called.descriptor) - usize::from(wraps_list))?;
            self.push(Item::new(if wraps_array {
                "Ljava/util/Collections$UnmodifiableRandomAccessList;"
            } else {
                returned
            }));
            return Ok(true);
        }
        match list {
            Some(_) if wraps_array => self.push(Item::new(ARRAY_LIST_OF_ARRAYS)),
            Some(list) => self.push_shared(list),
            None => {}
        }
        Ok(wraps_array)
    }
}

/// The original looks for `ServletRequest` in the wrong package, and so does this.
pub(super) fn is_servlet_type(class: &str, names: &[&str]) -> bool {
    let name = class.strip_prefix("javax/").or_else(|| class.strip_prefix("jakarta/"));
    let name = name.and_then(|name| name.strip_prefix("servlet/http/"));
    name.is_some_and(|name| names.contains(&name))
}

fn immutable_type(class: &str, method: &str) -> Option<&'static str> {
    Some(match (class, method) {
        ("java/util/Collections", method) => match method {
            "emptyList" => "Ljava/util/Collections$EmptyList;",
            "emptyMap" => "Ljava/util/Collections$EmptyMap;",
            "emptyNavigableMap" | "emptySortedMap" => {
                "Ljava/util/Collections$UnmodifiableNavigableMap$EmptyNavigableMap;"
            }
            "emptySet" => "Ljava/util/Collections$EmptySet;",
            "emptyNavigableSet" | "emptySortedSet" => {
                "Ljava/util/Collections$UnmodifiableNavigableSet$EmptyNavigableSet;"
            }
            "singletonList" => "Ljava/util/Collections$SingletonList;",
            "singletonMap" => "Ljava/util/Collections$SingletonMap;",
            "singleton" => "Ljava/util/Collections$SingletonSet;",
            "unmodifiableList" => "Ljava/util/Collections$UnmodifiableList;",
            "unmodifiableMap" => "Ljava/util/Collections$UnmodifiableMap;",
            "unmodifiableNavigableMap" => "Ljava/util/Collections$UnmodifiableNavigableMap;",
            "unmodifiableSortedMap" => "Ljava/util/Collections$UnmodifiableSortedMap;",
            "unmodifiableSet" => "Ljava/util/Collections$UnmodifiableSet;",
            "unmodifiableNavigableSet" => "Ljava/util/Collections$UnmodifiableNavigableSet;",
            "unmodifiableSortedSet" => "Ljava/util/Collections$UnmodifiableSortedSet;",
            _ => return None,
        },
        ("java/util/List", "of" | "copyOf") => {
            "Ljava/util/ImmutableCollections$AbstractImmutableList;"
        }
        ("java/util/Map", "of" | "copyOf") => {
            "Ljava/util/ImmutableCollections$AbstractImmutableMap;"
        }
        ("java/util/Set", "of" | "copyOf") => {
            "Ljava/util/ImmutableCollections$AbstractImmutableSet;"
        }
        _ => return None,
    })
}
