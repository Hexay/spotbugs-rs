//! Port of `workflow/TreemapVisualization`: `treemapVisualization`.

use std::collections::{BTreeMap, HashSet};

use super::collection::Collection;
use super::package_stats::PackageStats;
use super::Run;
use crate::cli::Stop;
use crate::java::{substring_out_of_range, LINE_END};

/// The original cuts off as many characters as `com.google.` has.
const PREFIX_LENGTH: usize = 11;

fn frame(method: &str, line: u32) -> String {
    let class = "edu.umd.cs.findbugs.workflow.TreemapVisualization";
    format!("{class}.{method}(TreemapVisualization.java:{line})")
}

#[derive(Default)]
struct Treemap {
    buggy: HashSet<String>,
    interior: HashSet<String>,
    /// Size and number of classes.
    good: BTreeMap<String, (i64, usize)>,
}

fn superpackage(package: &str) -> &str {
    package.rsplit_once('.').map_or("", |(superpackage, _)| superpackage)
}

impl Treemap {
    fn add_interior(&mut self, package: &str) {
        let mut package = superpackage(package);
        while !package.is_empty() {
            self.interior.insert(package.to_owned());
            package = superpackage(package);
        }
    }

    fn add_clean(&mut self, mut package: &str, size: i64, classes: usize) {
        let above = loop {
            let above = superpackage(package);
            if above.is_empty() || self.buggy.contains(above) || self.interior.contains(above) {
                break above;
            }
            package = above;
        };
        let good = self.good.entry(package.to_owned()).or_default();
        good.0 += size;
        good.1 += classes;
        if !above.is_empty() {
            self.interior.insert(above.to_owned());
        }
    }
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let line = if args.is_empty() { 123 } else { 121 };
    let collection = Collection::load(run, args.first().map(String::as_str))
        .map_err(|error| error.uncaught(&frame("main", line)))?;
    let packages = collection.stats.packages.borrow();
    let mut treemap = Treemap::default();
    for (name, _) in packages.iter().filter(|(_, package)| package.borrow().bugs.total() > 0) {
        treemap.buggy.insert(name.clone());
        treemap.add_interior(name);
    }
    for (name, package) in packages.iter() {
        let package = package.borrow();
        if package.bugs.total() == 0 {
            treemap.add_clean(name, package.size, package.classes.len());
        }
    }
    print!("LOC\tTypes\tH\tHM\tDensity{LINE_END}INTEGER\tINTEGER\tINTEGER\tINTEGER\tFLOAT{LINE_END}");
    for (name, package) in packages.iter() {
        let package = package.borrow();
        if package.bugs.total() > 0 {
            let mark = if treemap.interior.contains(name) { "\t*" } else { "" };
            print!("{}{mark}{LINE_END}", buggy_row(&package, name)?);
        }
    }
    for (name, (size, classes)) in &treemap.good {
        print!("{size}\t{classes}\t0\t0\t0.00000\t\t{}{LINE_END}", columns(name, 108)?);
    }
    Ok(0)
}

fn buggy_row(package: &PackageStats, name: &str) -> Result<String, Stop> {
    let high = package.bugs.of_priority(1);
    let normal = high + package.bugs.of_priority(2);
    let density = general(normal as f64 * 1000.0 / package.size as f64);
    let (size, classes) = (package.size, package.classes.len());
    Ok(format!("{size}\t{classes}\t{high}\t{normal}\t{density}\t\t{}", columns(name, 99)?))
}

/// The packages below the prefix.
fn columns(package: &str, line: u32) -> Result<String, Stop> {
    let rest = package.get(PREFIX_LENGTH..).ok_or_else(|| {
        let exception = substring_out_of_range(PREFIX_LENGTH, package.len());
        Stop::Uncaught(exception.called_by(&[&frame("generateTreeMap", line), &frame("main", 126)]))
    })?;
    Ok(rest.replace('.', "\t"))
}

/// `%g`: six significant digits, half rounded up.
fn general(value: f64) -> String {
    const DIGITS: usize = 6;
    if !value.is_finite() {
        return if value.is_nan() { "NaN" } else { "Infinity" }.to_owned();
    }
    if value == 0.0 {
        return "0.00000".to_owned();
    }
    let text = format!("{value:e}");
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let mut digits: Vec<u8> = digits.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let mut exponent: i32 = exponent.parse().unwrap_or(0);
    digits.resize(digits.len().max(DIGITS + 1), 0);
    let mut number = digits[..DIGITS].iter().fold(0, |number, &digit| number * 10 + u64::from(digit));
    number += u64::from(digits[DIGITS] >= 5);
    if number == 10_u64.pow(DIGITS as u32) {
        number /= 10;
        exponent += 1;
    }
    let mut out = number.to_string();
    match exponent {
        0..=5 => {
            let point = exponent as usize + 1;
            if point < DIGITS {
                out.insert(point, '.');
            }
            out
        }
        -4..=-1 => format!("0.{}{out}", "0".repeat((-exponent - 1) as usize)),
        _ => {
            out.insert(1, '.');
            let sign = if exponent < 0 { '-' } else { '+' };
            format!("{out}e{sign}{:02}", exponent.abs())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::general;

    #[test]
    fn writes_six_digits() {
        assert_eq!(general(0.9765625), "0.976563");
        assert_eq!(general(1000.0 / 24.0), "41.6667");
        assert_eq!(general(0.05), "0.0500000");
        assert_eq!(general(999_999.6), "1.00000e+06");
    }
}
