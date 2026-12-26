use std::cmp::Ordering;

use super::JavaHash;

/// `java.math.BigInteger`, as the shortest big-endian bytes in two's complement.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BigInteger(Vec<u8>);

impl BigInteger {
    pub fn from_bytes(mut bytes: Vec<u8>) -> Self {
        let is_redundant = |bytes: &[u8]| {
            matches!(bytes, [0, second, ..] if *second < 0x80)
                || matches!(bytes, [0xFF, second, ..] if *second >= 0x80)
        };
        let redundant = (0..bytes.len()).take_while(|start| is_redundant(&bytes[*start..])).count();
        bytes.drain(..redundant);
        Self(bytes)
    }

    fn is_negative(&self) -> bool {
        self.0.first().is_some_and(|first| *first >= 0x80)
    }

    fn magnitude(&self) -> Vec<u8> {
        let mut bytes = self.0.clone();
        if self.is_negative() {
            let mut carry = true;
            for byte in bytes.iter_mut().rev() {
                (*byte, carry) = (!*byte).overflowing_add(u8::from(carry));
            }
        }
        bytes
    }
}

impl JavaHash for BigInteger {
    fn java_hash(&self) -> i32 {
        let words = self.magnitude();
        let hash = words.rchunks(4).rev().fold(0i32, |hash, word| {
            let word = word.iter().fold(0i32, |word, byte| word << 8 | i32::from(*byte));
            hash.wrapping_mul(31).wrapping_add(word)
        });
        if self.is_negative() { hash.wrapping_neg() } else { hash }
    }

    fn compare_equal_hashes(&self, other: &Self) -> Ordering {
        let sizes = (self.magnitude(), other.magnitude());
        let order = sizes.0.len().cmp(&sizes.1.len()).then_with(|| sizes.0.cmp(&sizes.1));
        match (self.is_negative(), other.is_negative()) {
            (false, false) => order,
            (true, true) => order.reverse(),
            (is_negative, _) => if is_negative { Ordering::Less } else { Ordering::Greater },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8]) -> i32 {
        BigInteger::from_bytes(bytes.to_vec()).java_hash()
    }

    #[test]
    fn hashes_like_the_jdk() {
        assert_eq!(hash(&[]), 0);
        assert_eq!(hash(&[0, 0]), 0);
        assert_eq!(hash(&[0, 0, 5]), 5);
        assert_eq!(hash(&[0xFF, 0xFF]), -1);
        assert_eq!(hash(&[1, 0, 0, 0, 2]), 33);
        assert_eq!(hash(&[0xFF, 0, 0, 0, 0]), -31);
    }

    #[test]
    fn ignores_redundant_bytes() {
        let short = BigInteger::from_bytes(vec![0x7F, 1]);
        assert_eq!(BigInteger::from_bytes(vec![0, 0, 0x7F, 1]), short);
        assert_ne!(BigInteger::from_bytes(vec![0xFF, 0x7F, 1]), short);
    }
}
