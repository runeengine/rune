//! What helps to write the configs of a project: the schemas of its mods where text editors find them, and
//! `rune config new`, which writes a file to start from.

use rmod::{Inside, Outline, OutlineItem};
use rune_manifest::{CONFIG_KEYWORDS, MANIFEST_FILE_NAME};
use scribe::ResolvedMod;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Directory in a project of what `rune` makes for people and their editors. It can be deleted.
const DIR: &str = ".rune";
/// Directory in [`DIR`] of the schemas, called `<alias>.json`.
const SCHEMAS_DIR: &str = "schemas";

/// Copies the schemas of `mods` into the project in `project_dir`, for text editors, which find them by the
/// first line of a [new file](new). Most mods are in a store, elsewhere on every machine.
pub fn write_schemas(project_dir: &Path, mods: &[ResolvedMod]) -> Result<(), String> {
    let with_schema = |module: &ResolvedMod| {
        let schema = module.config_schema.clone()?;
        Some((module.alias.clone()?, schema))
    };
    let schemas: Vec<_> = mods.iter().filter_map(with_schema).collect();
    if schemas.is_empty() {
        return Ok(());
    }
    let error = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let dir = project_dir.join(DIR);
    let schemas_dir = dir.join(SCHEMAS_DIR);
    fs::create_dir_all(&schemas_dir).map_err(|e| error(&schemas_dir, e))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "# Made by `rune`\n*\n").map_err(|e| error(&ignore, e))?;
    }
    for (alias, schema) in schemas {
        let copy = schemas_dir.join(format!("{alias}.json"));
        let schema = fs::read(&schema).map_err(|e| error(&schema, e))?;
        if fs::read(&copy).ok().as_ref() != Some(&schema) {
            rune_toolchain::write_atomic(&copy, &schema).map_err(|e| error(&copy, e))?;
        }
    }
    Ok(())
}

/// Writes the config of the mod that the project in `project_dir` calls `alias`, with everything it can have
/// as comments. Returns where it is. A file that is there is kept, which is an error.
pub fn new(project_dir: &Path, alias: &str, offline: bool) -> Result<PathBuf, String> {
    let manifest = rune_manifest::read_manifest(project_dir).map_err(|e| e.to_string())?;
    if !manifest.mods.contains_key(alias) {
        return Err(format!(
            "there is no mod `{alias}` in [mods] of {MANIFEST_FILE_NAME}"
        ));
    }
    let path = project_dir.join(rpak::config_path(alias));
    let exists = || format!("{} already exists", path.display());
    if path.symlink_metadata().is_ok() {
        return Err(exists());
    }

    let mods = crate::mods::find(&manifest, project_dir, offline, crate::mods::Build::Never)?;
    let module = mods
        .iter()
        .find(|module| module.alias.as_deref() == Some(alias))
        .expect("all mods in the manifest are found");
    let Some(schema_path) = &module.config_schema else {
        return Err(format!("the mod `{}` takes no config", module.name));
    };
    let invalid = |e: String| format!("invalid config schema {}: {e}", schema_path.display());
    let schema = fs::read_to_string(schema_path).map_err(|e| invalid(e.to_string()))?;
    let schema = rmod::check_config_schema(&schema, CONFIG_KEYWORDS).map_err(invalid)?;
    let text = render(
        alias,
        &module.name,
        &rmod::outline(&schema, CONFIG_KEYWORDS),
    );

    let cannot_write = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    let dir = path.parent().expect("it is in a directory");
    fs::create_dir_all(dir).map_err(cannot_write)?;
    let mut file = File::create_new(&path).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => exists(),
        _ => cannot_write(e),
    })?;
    file.write_all(text.as_bytes()).map_err(cannot_write)?;
    Ok(path)
}

/// The config of the mod `name`, called `alias`, with `outline` as comments. Lines that can be used start with
/// `#`, and those for people with `# `.
fn render(alias: &str, name: &str, outline: &Outline<'_>) -> String {
    let mut text = format!(
        "#:schema ../{DIR}/{SCHEMAS_DIR}/{alias}.json\n\
         # Config of the mod `{name}`. To write a value, remove the `#` before it.\n"
    );
    write_items(&mut text, &outline.items, "");
    if outline.is_cut {
        text += "\n# There is more, which the schema of the mod describes.\n";
    }
    text
}

/// Writes the items of the table `table`, as in its header, or of the file if that is empty.
fn write_items(text: &mut String, items: &[OutlineItem<'_>], table: &str) {
    // What comes after the header of a table is in it, so tables are last.
    let mut tables = Vec::new();
    for item in items {
        let default = item.default.and_then(to_toml);
        match &item.inside {
            Some(Inside::Table(items)) => tables.push((item, items)),
            Some(Inside::Named(items) | Inside::List(items)) if !has_items(item.default) => {
                tables.push((item, items));
            }
            _ => {
                write_about(text, item);
                let value = default.map_or(String::new(), |default| format!(" {default}"));
                write_disabled(text, &format!("{} ={value}", key(item.name)));
            }
        }
    }
    for (item, items) in tables {
        write_about(text, item);
        let mut path = table.to_owned();
        if !path.is_empty() {
            path.push('.');
        }
        path += &key(item.name);
        let header = match &item.inside {
            Some(Inside::Named(_)) => {
                *text += "# One for each NAME, which you choose\n";
                path += ".NAME";
                format!("[{path}]")
            }
            Some(Inside::List(_)) => {
                *text += "# Can be there several times\n";
                format!("[[{path}]]")
            }
            _ => format!("[{path}]"),
        };
        write_disabled(text, &header);
        write_items(text, items, &path);
    }
}

/// Whether `default` is a list or a table that is not empty.
fn has_items(default: Option<&Value>) -> bool {
    match default {
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::Object(table)) => !table.is_empty(),
        _ => false,
    }
}

/// Writes what `item` is.
fn write_about(text: &mut String, item: &OutlineItem<'_>) {
    text.push('\n');
    let texts = [item.title, item.description];
    for line in texts.into_iter().flatten().flat_map(str::lines) {
        // Others are not allowed in comments.
        let line = line.replace(char::is_control, " ");
        *text += format!("# {line}").trim_end();
        text.push('\n');
    }
    let required = if item.required { "Required: " } else { "" };
    let kind = item.kind.replace(char::is_control, " ");
    *text += &format!("# {required}{kind}\n");
}

fn write_disabled(text: &mut String, toml: &str) {
    for line in toml.lines() {
        *text += &format!("#{line}\n");
    }
}

/// `value` as in a TOML file, unless there is something in it that TOML does not have.
fn to_toml(value: &Value) -> Option<String> {
    Some(toml::Value::try_from(value).ok()?.to_string())
}

/// `name` as a key in a TOML file.
pub fn key(name: &str) -> String {
    let is_bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !name.is_empty() && name.chars().all(is_bare) {
        name.to_owned()
    } else {
        quoted(name)
    }
}

/// `text` as a string in TOML, on one line and without control characters.
pub fn quoted(text: &str) -> String {
    let mut quoted = String::new();
    // Strings of JSON are strings of TOML, but for the control characters that JSON allows.
    for c in Value::from(text).to_string().chars() {
        if c.is_control() {
            quoted += &format!("\\u{:04x}", u32::from(c));
        } else {
            quoted.push(c);
        }
    }
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rendered(schema: &Value) -> String {
        render("ui", "@alice/ui", &rmod::outline(schema, CONFIG_KEYWORDS))
    }

    /// `text` with all that can be used, which is not only comments then.
    fn enabled(text: &str) -> Value {
        let lines = text.lines().map(|line| match line.strip_prefix('#') {
            Some(rest) if !rest.starts_with([' ', ':']) => rest,
            _ => line,
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        rpak::config_to_json(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    #[test]
    fn a_new_file_explains_each_item() {
        let text = rendered(&json!({
            "properties": {
                "image": { "type": "string", "description": "In the\nback\u{1b}", "x-rune-asset": "image" },
                "speed": { "type": "number", "title": "Speed", "minimum": 0, "default": 0.5 },
                "area": { "properties": { "size": { "type": "integer", "default": 3 } } },
            },
            "required": ["speed"],
        }));
        assert_eq!(
            text,
            "#:schema ../.rune/schemas/ui.json\n\
             # Config of the mod `@alice/ui`. To write a value, remove the `#` before it.\n\
             \n# Speed\n# Required: number, at least 0\n#speed = 0.5\n\
             \n# In the\n# back\n# path of an asset (image)\n#image =\n\
             \n# table\n#[area]\n\
             \n# whole number\n#size = 3\n"
        );
        // As it is, it is a config without values.
        assert_eq!(rpak::config_to_json(&text), Ok(json!({})));
    }

    #[test]
    fn defaults_are_as_toml_has_them() {
        let table = json!({ "properties": { "n": { "default": 1 } } });
        let text = rendered(&json!({
            "properties": {
                "a b\u{7f}\"": { "default": "x\ny \\ \"\"\" '''" },
                "list": { "default": [1, "b", { "c": [true] }] },
                "layers": { "additionalProperties": table },
                "enemies": { "items": table, "default": [] },
                "full": { "items": table, "default": [{ "n": 5 }] },
                "deep": { "properties": { "in": table, "z": { "default": -0.5 } } },
            },
        }));
        assert_eq!(
            enabled(&text),
            json!({
                "a b\u{7f}\"": "x\ny \\ \"\"\" '''",
                "list": [1, "b", { "c": [true] }],
                "layers": { "NAME": { "n": 1 } },
                "enemies": [{ "n": 1 }],
                "full": [{ "n": 5 }],
                "deep": { "in": { "n": 1 }, "z": -0.5 },
            }),
            "{text}"
        );
    }
}
