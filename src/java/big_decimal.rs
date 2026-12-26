//! The little of `java.math.BigDecimal` that detectors calculate with.

use super::double_to_string;

/// A positive number `digits / 10^scale`.
#[derive(Debug, Clone, Copy)]
pub struct BigDecimal {
    digits: u128,
    scale: u32,
}

impl BigDecimal {
    /// `BigDecimal.valueOf(double)` for positive numbers without an exponent in Java's notation.
    pub fn value_of(value: f64) -> Self {
        let text = double_to_string(value);
        let (whole, fraction) = text.split_once('.').expect("Java prints a decimal point");
        let digits = format!("{whole}{fraction}").parse().expect("no sign or exponent");
        Self { digits, scale: fraction.len() as u32 }
    }

    /// The neighbours with a precision of so many digits, rounded down and up.
    pub fn rounded(self, precision: u32) -> [Self; 2] {
        let excess = (self.digits.ilog10() + 1).saturating_sub(precision);
        if precision == 0 || excess == 0 {
            return [self, self];
        }
        let unit = 10u128.pow(excess);
        let scale = self.scale;
        [self.digits / unit, self.digits.div_ceil(unit)]
            .map(|digits| Self { digits: digits * unit, scale })
    }

    pub fn times(self, factor: Self) -> Self {
        Self { digits: self.digits * factor.digits, scale: self.scale + factor.scale }
    }

    pub fn to_f64(self) -> f64 {
        self.to_string().parse().expect("a decimal number")
    }

    pub fn to_f32(self) -> f32 {
        self.to_string().parse().expect("a decimal number")
    }
}

impl std::fmt::Display for BigDecimal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}e-{}", self.digits, self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::BigDecimal;

    #[test]
    fn rounds_to_a_precision() {
        let pi = BigDecimal::value_of(std::f64::consts::PI);
        assert_eq!(pi.rounded(3).map(BigDecimal::to_f64), [3.14, 3.15]);
        assert_eq!(pi.rounded(0)[0].to_f64(), std::f64::consts::PI);
        assert_eq!(pi.times(BigDecimal::value_of(0.5)).to_f32(), std::f32::consts::FRAC_PI_2);
    }
}
