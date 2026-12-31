//! The header `Range`, which browsers ask for parts of audio and video with.

/// What to send of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    /// All of it, with status 200.
    Whole,
    /// From the byte `first` to the byte `last`, itself included, with status 206 and
    /// `Content-Range: bytes <first>-<last>/<size>`.
    Part { first: u64, last: u64 },
    /// Nothing, with status 416 and `Content-Range: bytes */<size>`.
    Unsatisfiable,
}

/// What `header`, the value of `Range` in a `GET` request, asks for of a file of `size` bytes. As HTTP
/// allows, one that asks for several parts, or is not understood, gets all of the file.
pub fn range(header: Option<&str>, size: u64) -> Range {
    let Some((first, last)) = header
        .and_then(|header| header.strip_prefix("bytes="))
        .and_then(|range| range.trim().split_once('-'))
    else {
        return Range::Whole;
    };
    let number = |s: &str| {
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse().unwrap_or(u64::MAX))
    };
    let (first, last) = match (number(first), number(last)) {
        // The last bytes, as many as it says.
        (None, Some(count)) if first.is_empty() => {
            if count == 0 {
                return Range::Unsatisfiable;
            }
            (size.saturating_sub(count), u64::MAX)
        }
        (Some(first), None) if last.is_empty() => (first, u64::MAX),
        (Some(first), Some(last)) if first <= last => (first, last),
        _ => return Range::Whole,
    };
    if first >= size {
        return Range::Unsatisfiable;
    }
    Range::Part {
        first,
        last: last.min(size - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_part_can_be_asked_for() {
        let part = |first, last| Range::Part { first, last };
        for (header, expected) in [
            ("bytes=0-", part(0, 9)),
            ("bytes=0-0", part(0, 0)),
            ("bytes=2-5", part(2, 5)),
            ("bytes=2-99", part(2, 9)),
            ("bytes=2-99999999999999999999999", part(2, 9)),
            ("bytes=-3", part(7, 9)),
            ("bytes=-99", part(0, 9)),
            ("bytes=10-", Range::Unsatisfiable),
            ("bytes=-0", Range::Unsatisfiable),
            ("bytes=5-2", Range::Whole),
            ("bytes=0-1,4-5", Range::Whole),
            ("bytes=-", Range::Whole),
            ("bytes=a-b", Range::Whole),
            ("bytes=+1-2", Range::Whole),
            ("lines=0-1", Range::Whole),
        ] {
            assert_eq!(range(Some(header), 10), expected, "{header}");
        }
        assert_eq!(range(None, 10), Range::Whole);
        assert_eq!(range(Some("bytes=0-"), 0), Range::Unsatisfiable);
    }
}
