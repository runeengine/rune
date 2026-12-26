use clap::Parser;
use scribe::cli::ScribeArgs;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "scribe", version, about, long_about = None)]
struct Cli {
    #[command(flatten)]
    args: ScribeArgs,
}

fn main() -> ExitCode {
    scribe::cli::run(&Cli::parse().args)
}
