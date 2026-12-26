//! `cargo xtask language`: comments and documentation are in English. Run by CI on every file
//! of the repository, and by the `pre-commit` hook on the staged ones.
//!
//! It goes by the script: Japanese, Chinese, Korean, Cyrillic and the like are found, wherever
//! they are in a file. Only the comments of Rust files are read, since a string can be data,
//! such as the input of a test. Languages in the Latin script are left to review: a word such
//! as a name can have accents in English too.

use crate::Result;
use crate::commit_msg::{Report, git};
use std::io::ErrorKind;
use std::path::Path;

/// Lets the lines from it to the next blank one be in any language, for the reason after it.
const MARKER: &str = "allow-non-english:";

/// Checks every file git tracks in the working tree at `root`.
pub fn language(root: &Path) -> Result<Report> {
    let files = git(&["ls-files", "--full-name", "-z", "--", ":/"])?;
    check(root, files.split_terminator('\0'))
}

/// Checks `paths`, relative to `root`, as they are in the working tree.
pub(crate) fn check<'a>(root: &Path, paths: impl Iterator<Item = &'a str>) -> Result<Report> {
    let mut report = Report::default();
    for path in paths {
        let bytes = match std::fs::read(root.join(path)) {
            Ok(bytes) => bytes,
            // Deleted, but not staged as such.
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{path}: {e}").into()),
        };
        // Anything else is not text.
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let found = check_text(&text, path.ends_with(".rs"));
        if let Some((line, content)) = found.first() {
            let more = match found.len() - 1 {
                0 => String::new(),
                n => format!(" (and {n} more lines of this file)"),
            };
            report.errors.push(format!(
                "{path}:{line}: not in English: `{content}`{more}. Translate it, or, if it has \
                 to be in another language, write `{MARKER} <reason>` in a comment above it"
            ));
        }
    }
    Ok(report)
}

/// The lines of `text` that are not in English, with their numbers from 1.
fn check_text(text: &str, rust: bool) -> Vec<(usize, &str)> {
    // Most files need no more than this.
    if !text.contains(is_foreign) {
        return Vec::new();
    }
    let comments = if rust {
        Some(rust_comments(text))
    } else {
        None
    };
    let checked = comments.as_deref().unwrap_or(text);
    let mut found = Vec::new();
    let mut allowed = false;
    // Inside a Markdown code block, whose blank lines do not end what is allowed.
    let mut fenced = false;
    for (index, (line, checked)) in text.lines().zip(checked.lines()).enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if line.trim().is_empty() && !fenced {
            allowed = false;
        }
        if let Some((_, reason)) = checked.split_once(MARKER) {
            // The end of an HTML comment is no reason.
            allowed |= reason.contains(char::is_alphanumeric);
        }
        if !allowed && checked.contains(is_foreign) {
            found.push((index + 1, line.trim()));
        }
    }
    found
}

/// Whether `c` belongs to a script English is not written in. Greek letters are left out, for
/// formulas and units, and so are symbols, such as arrows and the lines of diagrams.
fn is_foreign(c: char) -> bool {
    match c {
        // Latin and its accents, phonetic letters, and Greek.
        '\0'..='\u{3ff}' | '\u{1d00}'..='\u{1fff}' => false,
        // Letterlike symbols and circled letters.
        '\u{2000}'..='\u{2bff}' => false,
        // Ligatures and mathematical letters.
        '\u{fb00}'..='\u{fb06}' | '\u{1d400}'..='\u{1d7ff}' => false,
        // Punctuation and full-width forms of Chinese and Japanese.
        '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}' => true,
        _ => c.is_alphabetic(),
    }
}

/// `source` with everything but its comments blanked out, on the same lines.
fn rust_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    // The index after the next `quote` from `i` on that is not escaped.
    let end_of_literal = |mut i: usize, quote: char| {
        while let Some(c) = at(i) {
            match c {
                '\\' => i += 2,
                c if c == quote => return i + 1,
                _ => i += 1,
            }
        }
        chars.len()
    };

    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while let Some(c) = at(i) {
        let start = i;
        let mut comment = false;
        i = match (c, at(i + 1)) {
            ('/', Some('/')) => {
                comment = true;
                (i..chars.len())
                    .find(|&end| chars[end] == '\n')
                    .unwrap_or(chars.len())
            }
            ('/', Some('*')) => {
                comment = true;
                end_of_block_comment(&chars, i)
            }
            ('"', _) => {
                let hashes = chars[..i].iter().rev().take_while(|&&c| c == '#').count();
                if chars[..i - hashes].last() == Some(&'r') {
                    // Raw: ends at a quote with as many `#` after it, whatever is escaped.
                    (i + 1..chars.len())
                        .find(|&end| {
                            chars[end] == '"'
                                && (1..=hashes).all(|offset| at(end + offset) == Some('#'))
                        })
                        .map_or(chars.len(), |end| end + 1 + hashes)
                } else {
                    end_of_literal(i + 1, '"')
                }
            }
            // A character, not a lifetime.
            ('\'', Some('\\')) => end_of_literal(i + 1, '\''),
            ('\'', _) if at(i + 2) == Some('\'') => i + 3,
            _ => i + 1,
        };
        i = i.min(chars.len());
        out.extend(
            chars[start..i]
                .iter()
                .map(|&c| if comment || c == '\n' { c } else { ' ' }),
        );
    }
    out
}

/// The index after the block comment that starts at `start`; they nest.
fn end_of_block_comment(chars: &[char], start: usize) -> usize {
    let mut depth = 0;
    let mut i = start;
    while i < chars.len() {
        match (chars[i], chars.get(i + 1)) {
            ('/', Some('*')) => {
                depth += 1;
                i += 2;
            }
            ('*', Some('/')) => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    chars.len()
}

#[cfg(test)]
#[expect(clippy::non_ascii_literal, reason = "the text the check is for")]
mod tests {
    use super::*;

    fn lines(text: &str, rust: bool) -> Vec<usize> {
        let found = check_text(text, rust);
        found.into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn other_scripts_are_found() {
        for text in [
            "日本語",
            "カナ",
            "中文",
            "한국어",
            "Привет",
            "עברית",
            "ไทย",
            "Ａ、",
        ] {
            assert_eq!(
                lines(&format!("# English\n# {text}\n"), false),
                [2],
                "{text}"
            );
        }
        let english = "naïve café, José Müller, 5 µs, π ≈ 3.14, a → b, ├── “quoted” – × · ℝ ✓ 🎮";
        assert!(lines(english, false).is_empty());
    }

    #[test]
    fn only_the_comments_of_rust_are_read() {
        for data in [
            r#"let a = "日本";"#,
            r#"let a = "\"// 日本";"#,
            r##"let a = r#""// 日本"#;"##,
            r#"let a = br"\"; let b = "日本";"#,
            "let a = '日';",
            r#"let a = ['"', '\'', '\\', '\u{65e5}']; let b = "// 日本";"#,
            "let a = \"\n// 日本\n\";",
        ] {
            assert!(lines(data, true).is_empty(), "{data}");
        }
        for comment in [
            "let a = 1; // 日本",
            "/// 日本",
            "//! 日本",
            "/* /* a */ 日本 */",
            "fn a<'a>(b: &'a str) {} // 日本",
            r#"let a = "http://b"; // 日本"#,
            r#"let a = ('"', '\''); // 日本"#,
            r##"let a = r#"\"#; // 日本"##,
            r#"let r#type = "a"; // 日本"#,
        ] {
            assert_eq!(lines(comment, true), [1], "{comment}");
        }
        assert_eq!(
            lines("/*\n日本\n*/\nlet a = \"\n\";\n// 日本", true),
            [2, 6]
        );
    }

    #[test]
    fn marked_lines_can_be_in_any_language() {
        assert_eq!(
            lines(
                "// allow-non-english: an example\n// 日本\n\n// 日本\n",
                true
            ),
            [4]
        );
        let block = "<!-- allow-non-english: an example -->\n```\n日本\n\n日本\n```\n\n日本\n";
        assert_eq!(lines(block, false), [8]);
        // Without a reason, or in a string, it is no marker.
        assert_eq!(lines("<!-- allow-non-english: -->\n日本\n", false), [2]);
        assert_eq!(lines("f(\"allow-non-english: a\"); // 日本\n", true), [1]);
    }

    #[test]
    fn files_are_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "a\n日本\n日本\n").unwrap();
        std::fs::write(dir.path().join("b.png"), [0xff, 0xd8]).unwrap();
        let report = check(dir.path(), ["a.md", "b.png", "deleted.md"].into_iter()).unwrap();
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].starts_with("a.md:2: "), "{report:?}");
        assert!(report.errors[0].contains("1 more"), "{report:?}");
    }
}
