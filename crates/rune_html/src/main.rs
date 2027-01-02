//! The window `rune run` shows web exports of other engines in, with CEF (see
//! `docs/design/html-engine.md`). CEF also starts it for its other processes.
//!
//! It ends when its window is closed, or its standard input: `rune` holds that open, and so takes the
//! window with it however it ends.

#[cfg(target_os = "linux")]
mod window;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    window::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    // The sandbox takes something else on each system, and nothing runs without it.
    let wanted = rune_html::Args::parse(std::env::args_os().skip(1));
    let error = wanted
        .err()
        .unwrap_or("this system is not supported yet".into());
    eprintln!("error: {error}");
    ExitCode::FAILURE
}
