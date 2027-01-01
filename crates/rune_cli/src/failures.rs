//! All that is wrong with a project, and not only the first.

use scribe::output::Failure;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failures(pub Vec<Failure>);

impl Failures {
    /// `found` if nothing is wrong.
    pub fn or<T>(self, found: T) -> Result<T, Self> {
        if self.0.is_empty() {
            Ok(found)
        } else {
            Err(self)
        }
    }

    /// Adds what is wrong with `result`.
    pub fn take<T>(&mut self, result: Result<T, Self>) -> Option<T> {
        result.map_err(|more| self.0.extend(more.0)).ok()
    }

    /// Says it to people.
    pub fn report(&self) {
        for failure in &self.0 {
            eprintln!("error: {failure}");
        }
    }
}

impl<T: Into<Failure>> From<T> for Failures {
    fn from(failure: T) -> Self {
        Self(vec![failure.into()])
    }
}

impl fmt::Display for Failures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<_> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&lines.join("\n"))
    }
}

/// For commands that only say it to people.
impl From<Failures> for String {
    fn from(failures: Failures) -> Self {
        failures.to_string()
    }
}
