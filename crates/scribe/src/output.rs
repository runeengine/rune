//! How commands that show something print it, and what made them fail: as text for people, or as data in
//! the format that `--format` names (see `docs/design/agents.md`).

use crate::Error;
use clap::{Args, ValueEnum};
use serde::Serialize;
use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// For people
    #[default]
    Text,
    /// For programs
    Json,
    /// For coding agents: what JSON says, in fewer tokens
    Toon,
}

/// The options of a command that shows something.
#[derive(Debug, Clone, Copy, Args)]
pub struct Output {
    /// How to print it, and what goes wrong
    #[arg(long, value_enum, default_value_t)]
    pub format: Format,
}

impl Output {
    /// Prints what a command found, as people get it by `text`, or else why it failed.
    pub fn print<T: Serialize>(
        self,
        result: Result<T, Failure>,
        text: impl FnOnce(&T),
    ) -> ExitCode {
        match (self.format, result) {
            (Format::Text, Ok(found)) => {
                text(&found);
                ExitCode::SUCCESS
            }
            (Format::Text, Err(failure)) => {
                eprintln!("error: {failure}");
                ExitCode::FAILURE
            }
            (_, Ok(found)) => self.print_data(&found, ExitCode::SUCCESS),
            (_, Err(error)) => self.print_data(&Failed { error }, ExitCode::FAILURE),
        }
    }

    /// Prints `data`, which is not for people, and returns `code` if that works.
    pub fn print_data(self, data: &impl Serialize, code: ExitCode) -> ExitCode {
        let written = self
            .encode(data)
            .and_then(|text| writeln!(io::stdout(), "{text}"));
        match written {
            Ok(()) => code,
            Err(e) => {
                eprintln!("error: could not print the result: {e}");
                ExitCode::FAILURE
            }
        }
    }

    fn encode(self, data: &impl Serialize) -> io::Result<String> {
        match self.format {
            Format::Toon => toon_format::encode_default(data).map_err(io::Error::other),
            Format::Text | Format::Json => Ok(serde_json::to_string_pretty(data)?),
        }
    }
}

/// What is printed in place of what was asked for.
#[derive(Serialize)]
struct Failed {
    error: Failure,
}

/// What went wrong, for people and for programs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// Stays the same when the message is worded better.
    pub code: &'static str,
    pub message: String,
    /// What to do about it, if that is known.
    pub hint: Option<String>,
    /// The file that is wrong, if it is one of the project: its path in there.
    pub file: Option<String>,
}

impl Failure {
    /// `message` may quote files of others, which are not to be read as commands by a terminal.
    pub fn new(code: &'static str, message: impl fmt::Display) -> Self {
        let is_control = |c: char| c.is_control() && c != '\n' && c != '\t';
        Self {
            code,
            message: message.to_string().replace(is_control, "?"),
            hint: None,
            file: None,
        }
    }

    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    #[must_use]
    pub fn file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        match &self.hint {
            Some(hint) => write!(f, "\n{hint}"),
            None => Ok(()),
        }
    }
}

/// For commands that only say it to people.
impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.to_string()
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let code = match error {
            Error::ProjectManifest(e) => return e.into(),
            Error::Lockfile(e) => return e.into(),
            Error::NoHomeDir => "no-home",
            Error::Io { .. } => "io",
            Error::ModManifest(_)
            | Error::InvalidName(_)
            | Error::MissingEntry { .. }
            | Error::Package(_)
            | Error::RuntimeTable(_) => "invalid-mod",
            Error::AlreadyExists { .. } | Error::AlreadyStored { .. } => "already-exists",
            Error::NotStored { .. } | Error::NoScope { .. } => "not-found",
            Error::Build { .. } => "build-failed",
            Error::NoCargo { .. } => "no-cargo",
            Error::Registry(_) => "registry",
            Error::NoAccountToken { .. } | Error::NoTokenFromBrowser { .. } => "no-token",
            Error::Unresolved(_) | Error::TooHard => "unresolved-mods",
            Error::Configs(_) | Error::Passed(_) => "invalid-config",
            Error::Incompatible { .. } => "incompatible-mods",
        };
        Self::new(code, error)
    }
}

impl From<rune_manifest::Error> for Failure {
    fn from(error: rune_manifest::Error) -> Self {
        use rune_manifest::Error;
        let code = match &error {
            Error::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => "no-project",
            Error::Io { .. } => "io",
            Error::Parse(_) | Error::Invalid(_) => "invalid-project",
            Error::NotForRuntime(_) => "not-for-rune",
        };
        Self::new(code, error).file(rune_manifest::MANIFEST_FILE_NAME)
    }
}

impl From<rune_manifest::LockError> for Failure {
    fn from(error: rune_manifest::LockError) -> Self {
        Self::new("invalid-lockfile", error).file(rune_manifest::LOCK_FILE_NAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn encode(format: Format, data: &impl Serialize) -> String {
        Output { format }.encode(data).unwrap()
    }

    #[test]
    fn all_formats_say_the_same() {
        let data = json!({ "mods": [{ "name": "ui", "size": 1 }, { "name": "a b", "size": 2 }] });
        let read: serde_json::Value = serde_json::from_str(&encode(Format::Json, &data)).unwrap();
        assert_eq!(read, data);
        assert_eq!(
            encode(Format::Toon, &data),
            "mods[2]{name,size}:\n  ui,1\n  a b,2"
        );
    }

    #[test]
    fn failures_have_all_fields_and_no_commands_for_terminals() {
        let error = Failure::new("io", "a\u{1b}[2K\nb").hint("try again");
        assert_eq!(error.to_string(), "a?[2K\nb\ntry again");
        let read: serde_json::Value =
            serde_json::from_str(&encode(Format::Json, &Failed { error })).unwrap();
        assert_eq!(
            read,
            json!({ "error": {
                "code": "io", "message": "a?[2K\nb", "hint": "try again", "file": null,
            } })
        );
    }
}
