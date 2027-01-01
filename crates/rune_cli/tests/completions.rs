//! `rune completions`.

use serde_json::{Value, json};
use std::process::Command;

fn completions(format: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["completions", format])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The entry of `list` that is called `name`.
#[track_caller]
fn named<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|entry| match &entry["name"] {
            Value::Array(names) => names.contains(&json!(name)),
            only => only == name,
        })
        .unwrap_or_else(|| panic!("no {name} in {list:#}"))
}

/// The spec of inshellisense, without the JavaScript around it.
fn inshellisense() -> Value {
    let module = completions("inshellisense");
    let spec = module
        .strip_prefix("export default ")
        .and_then(|spec| spec.trim_end().strip_suffix(';'))
        .unwrap();
    serde_json::from_str(spec).unwrap()
}

#[test]
fn each_format_completes_rune_and_its_subcommands() {
    for (format, command) in [
        ("bash", "complete -F _rune"),
        ("elvish", "edit:completion:arg-completer[rune]"),
        ("fish", "complete -c rune"),
        ("powershell", "-CommandName 'rune'"),
        ("zsh", "#compdef rune"),
        ("carapace", "\nname: rune\n"),
        ("inshellisense", "\"name\": \"rune\""),
        ("usage", "\nbin rune\n"),
    ] {
        let output = completions(format);
        assert!(output.contains(command), "{format}: {output}");
        // One of the command's own, and one `scribe` defines.
        for name in ["toolchain", "publish"] {
            assert!(output.contains(name), "{format} has no {name}");
        }
    }
}

#[test]
fn inshellisense_knows_what_options_and_arguments_take() {
    let spec = inshellisense();
    let run = named(&spec["subcommands"], "run");
    let web = named(&run["options"], "--web");
    assert_eq!(web["exclusiveOn"], json!(["--minimal"]));
    assert_eq!(web.get("args"), None);
    assert_eq!(run["args"][0]["template"], "filepaths");
    assert_eq!(run["args"][0]["isOptional"], true);

    let new = named(&spec["subcommands"], "new");
    assert_eq!(new["args"][0]["template"], "folders");
    assert_eq!(new["args"][0].get("isOptional"), None);
    let name = named(&new["options"], "--name");
    assert_eq!(name["args"], json!({ "name": "NAME" }));
    assert_eq!(name.get("isRepeatable"), None);
    assert_eq!(
        named(&new["options"], "--debug")["name"],
        json!(["-d", "--debug"])
    );
}

#[test]
fn inshellisense_suggests_the_values_an_argument_can_have() {
    let spec = inshellisense();
    let format = &named(&spec["subcommands"], "completions")["args"][0];
    let bash = named(&format["suggestions"], "bash");
    assert_eq!(bash["description"], "A script for Bash");
}
