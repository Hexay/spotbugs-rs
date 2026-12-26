//! Port of `FindRoughConstants`: literals close to pi or e.

use std::f64::consts::{E, PI};
use std::sync::OnceLock;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    bounded_priority, BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY,
    IGNORE_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::Constant;
use crate::java::{double_to_string, float_to_string, BigDecimal};

struct KnownConstant {
    value: f64,
    replacement: &'static str,
    base_priority: i32,
    /// What the constant can look like when written with fewer digits.
    rough_doubles: Vec<f64>,
    rough_floats: Vec<f32>,
}

#[derive(Clone, Copy)]
enum Literal {
    Float(f32),
    Double(f64),
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let literals = class.class.constants.iter().filter_map(Literal::of);
    let is_rough = |literal| {
        known_constants().iter().any(|known| known.priority(literal) < IGNORE_PRIORITY)
    };
    if !literals.into_iter().any(is_rough) {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let mut last: Option<(BugInstance, i32)> = None;
        for instruction in method.instructions() {
            let instruction = instruction?;
            let line = || method.accumulated_line_at(instruction.pc);
            if let Some(index) = instruction.loaded_index() {
                let literal = Literal::of(class.class.constants.get(index)?);
                if let Some(rough) = literal.and_then(|l| describe(&method, l, &instruction)) {
                    found.add(rough.0.clone(), line(), bugs);
                    last = Some(rough);
                }
                continue;
            }
            let Some((mut bug, priority)) = last.take() else { continue };
            if instruction.is_static_call() && is_boxed_for_array(&method, &instruction)? {
                bug.priority = bounded_priority(priority + 1);
                found.forget_last();
                found.add(bug, line(), bugs);
            }
        }
    }
    found.report(bugs);
    Ok(())
}

fn is_boxed_for_array(method: &MethodContext, call: &Instruction) -> Result<bool> {
    let called = method.member(call)?;
    Ok(method.opcode_after(call) == Some(op::AASTORE)
        && called.name == "valueOf"
        && matches!(called.class, "java/lang/Double" | "java/lang/Float"))
}

/// The bug and its priority before any adjustments.
fn describe(
    method: &MethodContext,
    literal: Literal,
    load: &Instruction,
) -> Option<(BugInstance, i32)> {
    if !literal.value().is_finite() {
        return None;
    }
    let is_stored = matches!(method.opcode_after(load), Some(op::FASTORE | op::DASTORE));
    let priority = |known: &KnownConstant| known.priority(literal) + i32::from(is_stored);
    let (known, priority) = known_constants()
        .iter()
        .map(|known| (known, priority(known)))
        .find(|(_, priority)| *priority < IGNORE_PRIORITY)?;
    let mut bug = method.bug("CNT_ROUGH_CONSTANT_VALUE", priority);
    bug.annotations.push(BugAnnotation::string(&literal.to_java_string()));
    bug.annotations.push(BugAnnotation::string(known.replacement));
    Some((bug, priority))
}

fn known_constants() -> &'static [KnownConstant] {
    static KNOWN: OnceLock<Vec<KnownConstant>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        vec![
            KnownConstant::new(PI, 1.0, "Math.PI", HIGH_PRIORITY),
            KnownConstant::new(PI, 1.0 / 2.0, "Math.PI/2", NORMAL_PRIORITY),
            KnownConstant::new(PI, 1.0 / 3.0, "Math.PI/3", LOW_PRIORITY),
            KnownConstant::new(PI, 1.0 / 4.0, "Math.PI/4", LOW_PRIORITY),
            KnownConstant::new(PI, 2.0, "2*Math.PI", NORMAL_PRIORITY),
            KnownConstant::new(E, 1.0, "Math.E", LOW_PRIORITY),
        ]
    })
}

impl KnownConstant {
    fn new(base: f64, factor: f64, replacement: &'static str, base_priority: i32) -> Self {
        let value = base * factor;
        let [exact_value, exact_base, exact_factor] =
            [value, base, factor].map(BigDecimal::value_of);
        let mut known = Self {
            value,
            replacement,
            base_priority,
            rough_doubles: Vec::new(),
            rough_floats: Vec::new(),
        };
        for precision in 0..14 {
            let bases = exact_base.rounded(precision).map(|base| base.times(exact_factor));
            bases.into_iter().chain(exact_value.rounded(precision)).for_each(|n| known.add_rough(n));
        }
        known
    }

    fn add_rough(&mut self, number: BigDecimal) {
        let is_close = |rough: f64| (rough - self.value).abs() / self.value < 0.001;
        let double = number.to_f64();
        if double != self.value && is_close(double) {
            self.rough_doubles.push(double);
        }
        let float = number.to_f32();
        if is_close(float.into()) {
            self.rough_floats.push(float);
            self.rough_doubles.push(float.into());
        }
    }

    fn priority(&self, literal: Literal) -> i32 {
        let is_exact = match literal {
            Literal::Double(value) => value == self.value,
            Literal::Float(value) => value == self.value as f32,
        };
        let difference = (self.value - literal.value()).abs() / self.value;
        if is_exact || difference > 1e-3 {
            return IGNORE_PRIORITY;
        }
        let is_rounded = match literal {
            Literal::Double(value) => self.rough_doubles.contains(&value),
            Literal::Float(value) => self.rough_floats.contains(&value),
        };
        match is_rounded {
            true if difference > 1e-4 => self.base_priority + 1,
            true if difference < 1e-6 => self.base_priority - 1,
            true => self.base_priority,
            false if difference > 1e-7 => IGNORE_PRIORITY,
            false => self.base_priority + 1,
        }
    }
}

impl Literal {
    fn of(constant: &Constant) -> Option<Self> {
        match constant {
            Constant::Float(value) => Some(Self::Float(*value)),
            Constant::Double(value) => Some(Self::Double(*value)),
            _ => None,
        }
    }

    fn value(self) -> f64 {
        match self {
            Self::Float(value) => value.into(),
            Self::Double(value) => value,
        }
    }

    fn to_java_string(self) -> String {
        match self {
            Self::Float(value) => float_to_string(value),
            Self::Double(value) => double_to_string(value),
        }
    }
}
