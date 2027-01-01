//! Specs in the format of [Fig](https://github.com/withfig/autocomplete), as JavaScript modules,
//! which inshellisense completes commands by.
//!
//! `clap_complete_fig` makes them too, but in TypeScript, which inshellisense does not load, and
//! takes every option for one that can be repeated and whose value can be left out.

use clap::{Arg, ArgAction, Command, ValueHint};
use clap_complete::Generator;
use serde_json::{Map, Value, json};
use std::io::{self, Write};

pub struct Fig;

impl Generator for Fig {
    fn file_name(&self, name: &str) -> String {
        format!("{name}.js")
    }

    fn generate(&self, command: &Command, output: &mut dyn Write) {
        self.try_generate(command, output)
            .expect("the output can be written to");
    }

    fn try_generate(&self, command: &Command, output: &mut dyn Write) -> io::Result<()> {
        // JSON is JavaScript too.
        writeln!(output, "export default {:#};", subcommand(command))
    }
}

/// A `Fig.Subcommand`, which the command itself is as well.
fn subcommand(command: &Command) -> Value {
    let mut spec = Map::new();
    spec.insert("name".to_owned(), json!(command.get_name()));
    if let Some(about) = command.get_about() {
        spec.insert("description".to_owned(), json!(about.to_string()));
    }
    if command.is_subcommand_required_set() {
        spec.insert("requiresSubcommand".to_owned(), json!(true));
    }
    let lists: [(&str, Vec<Value>); 3] = [
        (
            "subcommands",
            command.get_subcommands().map(subcommand).collect(),
        ),
        (
            "options",
            command
                .get_arguments()
                .filter(|arg| !arg.is_positional())
                .map(|arg| option(command, arg))
                .collect(),
        ),
        (
            "args",
            command
                .get_positionals()
                .map(|arg| value(arg, !arg.is_required_set()))
                .collect(),
        ),
    ];
    for (key, list) in lists {
        if !list.is_empty() {
            spec.insert(key.to_owned(), list.into());
        }
    }
    spec.into()
}

/// A `Fig.Option`.
fn option(command: &Command, arg: &Arg) -> Value {
    let mut spec = Map::new();
    spec.insert("name".to_owned(), json!(names(arg)));
    if let Some(help) = arg.get_help() {
        spec.insert("description".to_owned(), json!(help.to_string()));
    }
    if arg.is_required_set() {
        spec.insert("isRequired".to_owned(), json!(true));
    }
    if matches!(arg.get_action(), ArgAction::Append | ArgAction::Count) {
        spec.insert("isRepeatable".to_owned(), json!(true));
    }
    let conflicts: Vec<String> = command
        .get_arg_conflicts_with(arg)
        .into_iter()
        .flat_map(names)
        .collect();
    if !conflicts.is_empty() {
        spec.insert("exclusiveOn".to_owned(), json!(conflicts));
    }
    if arg.get_action().takes_values() {
        let optional = arg.get_num_args().is_some_and(|n| n.min_values() == 0);
        spec.insert("args".to_owned(), value(arg, optional));
    }
    spec.into()
}

/// What an option is called by: none for other arguments.
fn names(arg: &Arg) -> Vec<String> {
    let short = arg.get_short().map(|short| format!("-{short}"));
    let long = arg.get_long().map(|long| format!("--{long}"));
    short.into_iter().chain(long).collect()
}

/// A `Fig.Arg`: an argument, or the value of an option.
fn value(arg: &Arg, optional: bool) -> Value {
    let mut spec = Map::new();
    let name = arg
        .get_value_names()
        .and_then(|names| names.first())
        .map_or_else(|| arg.get_id().as_str(), |name| name.as_str());
    spec.insert("name".to_owned(), json!(name));
    if arg.is_positional()
        && let Some(help) = arg.get_help()
    {
        spec.insert("description".to_owned(), json!(help.to_string()));
    }
    if optional {
        spec.insert("isOptional".to_owned(), json!(true));
    }
    if arg.get_num_args().is_some_and(|n| n.max_values() > 1) {
        spec.insert("isVariadic".to_owned(), json!(true));
    }
    let template = match arg.get_value_hint() {
        ValueHint::AnyPath | ValueHint::FilePath => Some("filepaths"),
        ValueHint::DirPath => Some("folders"),
        _ => None,
    };
    if let Some(template) = template {
        spec.insert("template".to_owned(), json!(template));
    }
    let suggestions: Vec<Value> = arg
        .get_possible_values()
        .iter()
        .map(|value| match value.get_help() {
            Some(help) => json!({ "name": value.get_name(), "description": help.to_string() }),
            None => json!({ "name": value.get_name() }),
        })
        .collect();
    if !suggestions.is_empty() {
        spec.insert("suggestions".to_owned(), suggestions.into());
    }
    spec.into()
}
