//! `rune completions`: what shells complete the command by, made from its definition in [`Cli`].

mod fig;

use crate::cli::{Cli, CompletionFormat};
use clap::CommandFactory;
use clap_complete::{Generator, Shell};
use std::io::{self, Write};
use std::process::ExitCode;

const NAME: &str = "rune";

pub fn command(format: CompletionFormat) -> ExitCode {
    match io::stdout().write_all(&completions(format)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: could not print the completions: {e}");
            ExitCode::FAILURE
        }
    }
}

fn completions(format: CompletionFormat) -> Vec<u8> {
    match format {
        CompletionFormat::Bash => generate(Shell::Bash),
        CompletionFormat::Elvish => generate(Shell::Elvish),
        CompletionFormat::Fish => generate(Shell::Fish),
        CompletionFormat::PowerShell => generate(Shell::PowerShell),
        CompletionFormat::Zsh => generate(Shell::Zsh),
        CompletionFormat::Carapace => generate(carapace_spec_clap::Spec),
        CompletionFormat::Inshellisense => generate(fig::Fig),
        CompletionFormat::Usage => generate_usage(),
    }
}

/// Generators panic when they cannot write, so they write to memory.
fn generate(generator: impl Generator) -> Vec<u8> {
    let mut output = Vec::new();
    clap_complete::generate(generator, &mut definition(), NAME, &mut output);
    output
}

fn generate_usage() -> Vec<u8> {
    let mut output = Vec::new();
    clap_usage::generate(&mut definition(), NAME, &mut output);
    output
}

/// The command under the name it is run by. Specs have it, and it is that of the package otherwise.
fn definition() -> clap::Command {
    Cli::command().name(NAME)
}
