//! `Pattern.RemoveQEQuoting`: replaces `\Q...\E` by escapes.

/// The code points of the pattern, without the zeros that end them.
pub fn without_quotes(pattern: &str) -> Vec<char> {
    let old: Vec<char> = pattern.chars().collect();
    let at = |i: usize| old.get(i).copied().unwrap_or('\0');
    let mut i = 0;
    while i + 1 < old.len() && (at(i), at(i + 1)) != ('\\', 'Q') {
        i += if at(i) == '\\' { 2 } else { 1 };
    }
    if i + 1 >= old.len() {
        return old;
    }
    let mut new = old[..i].to_vec();
    i += 2;
    let [mut in_quote, mut begins] = [true; 2];
    while i < old.len() {
        let ch = at(i);
        i += 1;
        if !ch.is_ascii() || ch.is_ascii_alphabetic() {
            new.push(ch);
        } else if ch.is_ascii_digit() {
            if begins {
                new.extend(['\\', 'x', '3']);
            }
            new.push(ch);
        } else if ch != '\\' {
            if in_quote {
                new.push('\\');
            }
            new.push(ch);
        } else if in_quote {
            if at(i) == 'E' {
                i += 1;
                in_quote = false;
            } else {
                new.extend(['\\', '\\']);
            }
        } else if at(i) == 'Q' {
            i += 1;
            [in_quote, begins] = [true; 2];
            continue;
        } else {
            new.push(ch);
            if i != old.len() {
                new.push(at(i));
                i += 1;
            }
        }
        begins = false;
    }
    new
}
