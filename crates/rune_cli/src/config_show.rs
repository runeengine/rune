//! `rune config show`: what the mods of a project get as their configs, and where each value is from.

use crate::cli::ConfigProject;
use crate::config::{Composed, Purpose, alias, compose};
use crate::config_file::{key, quoted};
use crate::failures::Failures;
use crate::mods::Build;
use rmod::{Configs, Writer};
use scribe::ResolvedMod;
use scribe::output::{Failure, Format, Output};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::process::ExitCode;

/// The configs of a project's mods, also when something is wrong with them: whoever looks for what that is
/// needs both.
#[derive(Serialize)]
struct Shown {
    /// Those that take a config.
    mods: Vec<ShownMod>,
    problems: Vec<Failure>,
}

#[derive(Serialize)]
struct ShownMod {
    /// What the project calls it, if it declares it.
    alias: Option<String>,
    name: String,
    values: Vec<ShownValue>,
}

/// A value in a config. A list is one value.
#[derive(Serialize)]
struct ShownValue {
    /// As in TOML: `a.b`.
    item: String,
    value: Value,
    /// What wrote it: a file of the project, or a mod.
    from: String,
}

/// Prints the config of the mod `module`, by its alias or its own name, or of all that take one. Fails as
/// `rune run` does if a config is not valid.
pub fn command(module: Option<&str>, project: &ConfigProject, output: Output) -> ExitCode {
    let offline = project.offline || crate::pick::offline_from_env();
    let project_dir = project.project.as_deref().unwrap_or(Path::new("."));
    let shown = show(project_dir, module, offline);
    let is_text = output.format == Format::Text;
    match shown {
        Ok(shown) if is_text => {
            print(&shown);
            Failures(shown.problems.clone()).report();
            code(&shown)
        }
        Ok(shown) => output.print_data(&shown, code(&shown)),
        Err(problems) if is_text => {
            problems.report();
            ExitCode::FAILURE
        }
        Err(Failures(problems)) => {
            let mods = Vec::new();
            output.print_data(&Shown { mods, problems }, ExitCode::FAILURE)
        }
    }
}

fn code(shown: &Shown) -> ExitCode {
    if shown.problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn show(project_dir: &Path, module: Option<&str>, offline: bool) -> Result<Shown, Failures> {
    let manifest = rune_manifest::read_manifest(project_dir)?;
    let mods = crate::mods::find(&manifest, project_dir, offline, Build::Never)?;
    let mods = crate::mods::with_ids(mods);
    // An alias comes first: it can be the own name of another mod.
    let by_alias = |name| mods.iter().find(|(_, m)| m.alias.as_deref() == Some(name));
    let by_name = |name| mods.iter().find(|(_, m)| m.name == name);
    let only = match module {
        Some(name) => {
            let found = by_alias(name).or_else(|| by_name(name));
            let (_, found) = found.ok_or_else(|| {
                Failure::new("not-found", format!("the project has no mod `{name}`"))
            })?;
            if found.config_schema.is_none() {
                let message = format!("the mod `{}` takes no config", found.name);
                return Err(Failure::new("no-config", message).into());
            }
            Some(&found.name)
        }
        None => None,
    };

    let Composed { configs, .. } = compose(project_dir, &mods).map_err(Failures)?;
    let mut shown = Vec::new();
    for (_, module) in &mods {
        if only.is_none_or(|name| *name == module.name)
            && let Some(config) = configs.get(&module.name)
        {
            let mut values = Vec::new();
            add_values(&mut values, config, &mut Vec::new(), &|path| {
                from(&module.name, path, &configs, &mods)
            });
            shown.push(ShownMod {
                alias: alias(&mods, &module.name).map(str::to_owned),
                name: module.name.clone(),
                values,
            });
        }
    }
    let problems = crate::config::read(project_dir, &mods, Purpose::Run).err();
    Ok(Shown {
        mods: shown,
        problems: problems.map_or_else(Vec::new, |failures| failures.0),
    })
}

fn print(shown: &Shown) {
    if shown.mods.is_empty() {
        eprintln!("no mod of the project takes a config");
    }
    let texts: Vec<_> = shown.mods.iter().map(render).collect();
    print!("{}", texts.join("\n"));
}

/// The config of `module` as TOML, with where each value is from as comments.
fn render(module: &ShownMod) -> String {
    let name = &module.name;
    let mut text = match &module.alias {
        Some(alias) if alias != name => format!("# {name}, which the project calls {alias}\n"),
        _ => format!("# {name}\n"),
    };
    if module.values.is_empty() {
        text += "# Nobody writes anything, so all is as the mod has it\n";
    }
    let lines = module.values.iter().map(|value| (line(value), &value.from));
    let lines: Vec<_> = lines.collect();
    // Long values, such as lists, do not move the comments of all others.
    let width = lines.iter().map(|(toml, _)| toml.chars().count());
    let width = width.filter(|width| *width <= 40).max().unwrap_or(0);
    for (toml, from) in lines {
        text += format!("{toml:width$}  # {from}").trim_end();
        text.push('\n');
    }
    text
}

/// `value` as a line of TOML.
fn line(value: &ShownValue) -> String {
    format!("{} = {}", value.item, inline(&value.value))
}

/// Adds each value in `value`, which is at `path`, with where it is `from`.
fn add_values(
    values: &mut Vec<ShownValue>,
    value: &Value,
    path: &mut Vec<String>,
    from: &impl Fn(&[String]) -> String,
) {
    match value {
        Value::Object(fields) if !fields.is_empty() || path.is_empty() => {
            for (name, value) in fields {
                path.push(name.clone());
                add_values(values, value, path, from);
                path.pop();
            }
        }
        _ => {
            let keys: Vec<_> = path.iter().map(|part| key(part)).collect();
            values.push(ShownValue {
                item: keys.join("."),
                value: value.clone(),
                from: from(path),
            });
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
        let mut values = Vec::new();
        add_values(&mut values, &config, &mut Vec::new(), &|_| String::new());
        assert_eq!(values.len(), 3);
        let text: Vec<_> = values.iter().map(line).collect();
        let text = text.join("\n");
        assert_eq!(text.lines().count(), 3);
        assert!(
            !text.contains(|c: char| c.is_control() && c != '\n'),
            "{text:?}"
        );
        assert_eq!(rpak::config_to_json(&text), Ok(config));
    }
}
