//! `rune config show`: what the mods of a project get as their configs, and where each value is from.

use crate::config::{Composed, Purpose, alias, compose, joined};
use crate::config_file::{key, quoted};
use crate::mods::Build;
use rmod::{Configs, Writer};
use scribe::ResolvedMod;
use serde_json::Value;
use std::path::Path;

/// Prints the config of the mod `module`, by its alias or its own name, or of all that take one, for the project
/// in `project_dir`. Then fails as `rune run` does if a config is not valid.
pub fn show(project_dir: &Path, module: Option<&str>, offline: bool) -> Result<(), String> {
    let manifest = rune_manifest::read_manifest(project_dir).map_err(|e| e.to_string())?;
    let mods = crate::mods::find(&manifest, project_dir, offline, Build::Never)?;
    let mods = crate::mods::with_ids(mods);
    // An alias comes first: it can be the own name of another mod.
    let by_alias = |name| mods.iter().find(|(_, m)| m.alias.as_deref() == Some(name));
    let by_name = |name| mods.iter().find(|(_, m)| m.name == name);
    let only = match module {
        Some(name) => {
            let found = by_alias(name).or_else(|| by_name(name));
            let (_, found) = found.ok_or_else(|| format!("the project has no mod `{name}`"))?;
            if found.config_schema.is_none() {
                return Err(format!("the mod `{}` takes no config", found.name));
            }
            Some(&found.name)
        }
        None => None,
    };

    let Composed { configs, .. } = compose(project_dir, &mods).map_err(|e| joined(&e))?;
    let mut texts = Vec::new();
    for (_, module) in &mods {
        if only.is_none_or(|name| *name == module.name)
            && let Some(config) = configs.get(&module.name)
        {
            texts.push(render(&module.name, config, &configs, &mods));
        }
    }
    if texts.is_empty() {
        eprintln!("no mod of the project takes a config");
    }
    print!("{}", texts.join("\n"));
    // Whoever looks for what is wrong needs both.
    crate::config::read(project_dir, &mods, Purpose::Run).map(|_| ())
}

/// `config`, that of the mod `name`, as TOML, with where each value is from as comments.
fn render(name: &str, config: &Value, configs: &Configs, mods: &[(String, ResolvedMod)]) -> String {
    let mut lines = Vec::new();
    add_lines(&mut lines, config, &mut Vec::new(), &|path| {
        from(name, path, configs, mods)
    });
    let mut text = match alias(mods, name) {
        Some(alias) if alias != name => format!("# {name}, which the project calls {alias}\n"),
        _ => format!("# {name}\n"),
    };
    if lines.is_empty() {
        text += "# Nobody writes anything, so all is as the mod has it\n";
    }
    // Long values, such as lists, do not move the comments of all others.
    let width = lines.iter().map(|(toml, _)| toml.chars().count());
    let width = width.filter(|width| *width <= 40).max().unwrap_or(0);
    for (toml, from) in lines {
        text += format!("{toml:width$}  # {from}").trim_end();
        text.push('\n');
    }
    text
}

/// Adds a line for each value in `value`, which is at `path`, with where it is `from`. A list is one value.
fn add_lines(
    lines: &mut Vec<(String, String)>,
    value: &Value,
    path: &mut Vec<String>,
    from: &impl Fn(&[String]) -> String,
) {
    match value {
        Value::Object(fields) if !fields.is_empty() || path.is_empty() => {
            for (name, value) in fields {
                path.push(name.clone());
                add_lines(lines, value, path, from);
                path.pop();
            }
        }
        _ => {
            let keys: Vec<_> = path.iter().map(|part| key(part)).collect();
            lines.push((
                format!("{} = {}", keys.join("."), inline(value)),
                from(path),
            ));
        }
    }
}

/// Where what is at `path` in the config of the mod `name` is from.
fn from(name: &str, path: &[String], configs: &Configs, mods: &[(String, ResolvedMod)]) -> String {
    let origin = configs.origin(name, path);
    let item = || {
        let keys: Vec<_> = origin.path.iter().map(|part| key(part)).collect();
        keys.join(".")
    };
    let mut from = match &origin.writer {
        Some(Writer::Project) => {
            // Only what it declares can have a file.
            let alias = alias(mods, &origin.name).unwrap_or(&origin.name);
            let file = rpak::config_path(alias);
            if origin.through.is_empty() {
                file
            } else {
                format!("{file}: {}", item())
            }
        }
        Some(Writer::Mod(by)) if origin.through.is_empty() => by.clone(),
        Some(Writer::Mod(by)) => format!("{by}, as {} of {}", item(), origin.name),
        None => "an empty table".to_owned(),
    };
    if !origin.through.is_empty() {
        from += &format!(", through {}", origin.through.join(", "));
    }
    from
}

/// `value`, which TOML was read to, as TOML on one line.
fn inline(value: &Value) -> String {
    match value {
        Value::String(text) => quoted(text),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(fields) if fields.is_empty() => "{}".to_owned(),
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields: Vec<_> = fields
                .map(|(name, value)| format!("{} = {}", key(name), inline(value)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
        // Numbers and booleans are the same in both.
        value => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_toml_on_one_line() {
        let config = json!({
            "a b": { "c": "x\ny \u{1b}\u{7f}\u{9b}\"", "empty": {} },
            "list": [1, -2.0, 1e300, { "on": true, "of": {} }, []],
        });
        let mut lines = Vec::new();
        add_lines(&mut lines, &config, &mut Vec::new(), &|_| String::new());
        assert_eq!(lines.len(), 3);
        let text: Vec<_> = lines.into_iter().map(|(toml, _)| toml).collect();
        let text = text.join("\n");
        assert_eq!(text.lines().count(), 3);
        assert!(
            !text.contains(|c: char| c.is_control() && c != '\n'),
            "{text:?}"
        );
        assert_eq!(rpak::config_to_json(&text), Ok(config));
    }
}
