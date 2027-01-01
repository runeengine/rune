//! Whether a runtime has what the mods of a project require (see `docs/design/mod-requires.md`).

use crate::rpak::printable;
use rune_manifest::{Feature, Features, required_features};
use scribe::ResolvedMod;
use scribe::output::Failure;

/// What each mod of a project requires, of those that say so.
#[derive(Debug, Clone, Default)]
pub struct Requires(Vec<Required>);

#[derive(Debug, Clone)]
struct Required {
    /// The mod, for people.
    by: String,
    features: Features,
}

impl Requires {
    /// What `mods`, all those of a project, require.
    ///
    /// Fails if any requires what this `rune` does not know, and names every mod that does.
    pub fn of(mods: &[ResolvedMod]) -> Result<Self, Failure> {
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for module in mods {
            let needed = match module.alias {
                Some(_) => "",
                None => " (needed by another mod)",
            };
            let by = format!("`{}` {}{needed}", module.name, module.version);
            match required_features(&module.runtime) {
                Ok(Some(features)) => all.push(Required { by, features }),
                Ok(None) => {}
                Err(e) => errors.push(printable(&format!("mod {by}: {e}"))),
            }
        }
        if errors.is_empty() {
            Ok(Self(all))
        } else {
            Err(Failure::new("unknown-feature", errors.join("\n"))
                .hint("a newer `rune` may know it, if it is not misspelled"))
        }
    }

    /// Says what is not in `there`, the names of what there is when the project is run `how`, and which mods require
    /// it. `None` if nothing is missing.
    pub fn missing(&self, there: &[String], how: &str) -> Option<Failure> {
        let is_there = |feature: &Feature| there.iter().any(|name| name == feature.name());
        let lines: Vec<_> = self
            .0
            .iter()
            .filter_map(|required| {
                let missing = required.features.iter().filter(|f| !is_there(f));
                let missing: Vec<_> = missing.map(|f| format!("`{}`", f.name())).collect();
                (!missing.is_empty())
                    .then(|| format!("  {} requires {}", required.by, missing.join(", ")))
            })
            .collect();
        (!lines.is_empty()).then(|| {
            let message = format!(
                "the project cannot be run {how}, which does not have all that its mods require:\n{}",
                lines.join("\n")
            );
            Failure::new("missing-feature", message)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtimes_say_all_that_can_be_required() {
        let names = Feature::ALL.map(Feature::name);
        assert_eq!(rune_toolchain::RUNTIME_FEATURES, names);
    }
}
