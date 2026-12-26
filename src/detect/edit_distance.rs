//! Port of `EditDistance`: how similar two names are.

const INSERT_OR_DELETE: usize = 2;

/// 0 for equal names. Letters that differ only in case count half.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 6 {
        return INSERT_OR_DELETE * a.len().max(b.len());
    }
    let mut last: Vec<usize> = (0..=b.len()).map(|j| INSERT_OR_DELETE * j).collect();
    for (i, x) in a.iter().enumerate() {
        let mut row = vec![INSERT_OR_DELETE * (i + 1)];
        for (j, y) in b.iter().enumerate() {
            let shifted = last[j + 1].min(row[j]) + INSERT_OR_DELETE;
            row.push(shifted.min(last[j] + substitution(*x, *y)));
        }
        last = row;
    }
    last[b.len()]
}

/// Relative to the length of the names, but at most a quarter of the distance.
pub fn edit_distance_ratio(a: &str, b: &str) -> f64 {
    let distance = edit_distance(a, b) as f64;
    let longest = a.chars().count().max(b.chars().count());
    (distance / (INSERT_OR_DELETE * longest) as f64).min(distance / 4.0)
}

fn substitution(a: char, b: char) -> usize {
    if a == b {
        0
    } else if a.to_uppercase().eq(b.to_uppercase()) || a.to_lowercase().eq(b.to_lowercase()) {
        1
    } else {
        2
    }
}
