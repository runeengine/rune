//! Paths in addresses, which are percent-encoded.

use std::fmt::Write;

/// The path in `assets` that the target of a request asks for, if it can be one. Whether there is
/// such a file is not checked, nor that it does not lead out of `assets`: look it up in a list.
pub fn to_path(target: &str) -> Option<String> {
    let path = target.split(['?', '#']).next()?.strip_prefix('/')?;
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            digit(bytes.next()?)? << 4 | digit(bytes.next()?)?
        } else {
            byte
        });
    }
    String::from_utf8(decoded).ok()
}

/// The path of the address where the file at `path` in `assets` is.
pub fn from_path(path: &str) -> String {
    let mut target = "/".to_owned();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            target.push(byte.into());
        } else {
            write!(target, "%{byte:02X}").expect("strings can be written to");
        }
    }
    target
}

fn digit(byte: u8) -> Option<u8> {
    let digit = char::from(byte).to_digit(16)?;
    u8::try_from(digit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_path_can_be_in_an_address() {
        for path in ["a.js", "a b/100%.png", "a?b#c+d", "\u{f6}/\u{3042}.ogg"] {
            assert_eq!(to_path(&from_path(path)).as_deref(), Some(path));
        }
        assert_eq!(from_path("\u{f6} %"), "/%C3%B6%20%25");
        // Not a space, which it only is in forms.
        assert_eq!(to_path("/a+b").as_deref(), Some("a+b"));
    }

    #[test]
    fn what_is_not_encoded_right_is_no_path() {
        for target in ["", "a", "/%", "/%2", "/%+1", "/%zz", "/%ff"] {
            assert_eq!(to_path(target), None, "{target}");
        }
    }
}
