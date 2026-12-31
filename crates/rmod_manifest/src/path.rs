//! Paths of files in mods and projects, which mean the same on every system.

/// Checks that `path` can be that of a file in a package, and says why not. It has to be relative,
/// with its parts joined with `/` and written in one way only: no `.`, `..` or empty parts. It has no
/// `\` or `:`, which are part of a name on some systems, and on Windows a separator and the end of
/// a drive, and no control characters.
///
/// As a path, a valid one stays inside the directory it is joined to.
pub fn check_path(path: &str) -> Result<(), &'static str> {
    if path.chars().any(char::is_control) {
        return Err("must not contain control characters");
    }
    if path.contains(['\\', ':']) {
        return Err("must not contain `\\` or `:`; directories are separated with `/`");
    }
    if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err("must be a relative path, without `.`, `..` or empty parts");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_written_in_one_way() {
        for path in ["a", "a/b.c", ".hidden/..a", "a b/\u{f6}"] {
            assert_eq!(check_path(path), Ok(()), "{path:?}");
        }
        for (path, expected) in [
            ("", "relative"),
            ("/a", "relative"),
            ("a/", "relative"),
            ("a//b", "relative"),
            ("./a", "relative"),
            ("a/./b", "relative"),
            ("a/../b", "relative"),
            ("..", "relative"),
            ("a\\b", "separated with"),
            ("C:/a", "separated with"),
            ("a\nb", "control"),
        ] {
            let error = check_path(path).unwrap_err();
            assert!(error.contains(expected), "{path:?}: {error}");
        }
    }
}
