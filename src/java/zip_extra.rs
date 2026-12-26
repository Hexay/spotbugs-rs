//! The extra fields of `java.util.zip.ZipEntry`.

pub const ZIP64: u16 = 0x0001;
pub const EXTENDED_TIMES: u16 = 0x5455;
const NTFS: u16 = 0x000A;

const NTFS_TIMES_SIZE: usize = 32;
/// Before the attribute's tag and size, there are four reserved bytes.
const NTFS_TIMES_HEAD: [u8; 4] = [1, 0, 24, 0];
const NTFS_TIMES_START: usize = 8;
/// 1601 in microseconds of the epoch.
const NTFS_EPOCH: i64 = -11_644_473_600_000_000;
const MICROS_PER_SECOND: i64 = 1_000_000;

/// `setExtra0`: the time of modification, last access and creation in epoch microseconds.
pub fn times_in(extra: &[u8]) -> [Option<i64>; 3] {
    let mut times = [None; 3];
    for (tag, data) in fields(extra) {
        if tag == EXTENDED_TIMES {
            let Some((flags, data)) = data.split_first() else { continue };
            let given = (0..3).filter(|i| flags & 1 << i != 0);
            for (i, seconds) in given.zip(data.as_chunks().0) {
                times[i] = Some(i64::from(i32::from_le_bytes(*seconds)) * MICROS_PER_SECOND);
            }
        } else if tag == NTFS && data.len() >= NTFS_TIMES_SIZE && data[4..8] == NTFS_TIMES_HEAD {
            let given = data[NTFS_TIMES_START..].as_chunks().0;
            for (time, value) in times.iter_mut().zip(given) {
                let value = i64::from_le_bytes(*value);
                if value != i64::MIN {
                    *time = Some(value / 10 + NTFS_EPOCH);
                }
            }
        }
    }
    times
}

/// What is left of extra fields, with an incomplete end.
pub fn without(extra: &[u8], tags: &[u16]) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut read = 0;
    for (tag, data) in fields(extra) {
        let end = read + 4 + data.len();
        if !tags.contains(&tag) {
            kept.extend_from_slice(&extra[read..end]);
        }
        read = end;
    }
    kept.extend_from_slice(&extra[read..]);
    kept
}

/// Tags and contents, up to the first field that is incomplete.
fn fields(mut extra: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let (head, rest) = extra.split_at_checked(4)?;
        let size = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let (data, rest) = rest.split_at_checked(size)?;
        extra = rest;
        Some((u16::from_le_bytes([head[0], head[1]]), data))
    })
}

#[cfg(test)]
mod tests {
    use super::{times_in, without, EXTENDED_TIMES};

    const EXTENDED: [u8; 9] = [0x55, 0x54, 5, 0, 1, 2, 0, 0, 0];

    fn ntfs(seconds: i64) -> Vec<u8> {
        let time = (seconds + 11_644_473_600) * 10_000_000;
        let mut field = vec![10, 0, 32, 0, 0, 0, 0, 0, 1, 0, 24, 0];
        for time in [time, i64::MIN, time + 10] {
            field.extend(time.to_le_bytes());
        }
        field
    }

    #[test]
    fn reads_both_kinds_of_times() {
        assert_eq!(times_in(&EXTENDED), [Some(2_000_000), None, None]);
        assert_eq!(times_in(&ntfs(7)), [Some(7_000_000), None, Some(7_000_001)]);
        assert_eq!(times_in(&[ntfs(7), EXTENDED.to_vec()].concat())[0], Some(2_000_000));
    }

    #[test]
    fn keeps_other_fields_and_an_incomplete_end() {
        let extra = [&EXTENDED[..], &[0xFE, 0xCA, 0, 0, 9]].concat();
        assert_eq!(without(&extra, &[EXTENDED_TIMES]), [0xFE, 0xCA, 0, 0, 9]);
    }
}
