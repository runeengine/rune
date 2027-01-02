//! Asking in the terminal which saves a game from an rpak file gets (see `docs/design/web-exports.md`,
//! "Saves of files").

use rpak_saves::{Files, Found, GameId, Saves};
use std::io::{self, BufRead, IsTerminal, Write};

/// The game that the file is whose archive has the hash `sha256`, of the project `name`. Asks the user, if
/// it has to, and remembers the answer in `files`.
pub fn choose(files: &Files, name: &str, sha256: &str) -> Result<GameId, String> {
    let saves = match files.find(name, sha256).map_err(|e| e.to_string())? {
        Found::Saves(saves) => saves,
        Found::Ask { last } => {
            if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
                return Err(format!(
                    "this is not the file of {name} that was run before, and there is no terminal \
                     to ask in whether it may have the saves of that one: run it in a terminal once"
                ));
            }
            if ask(name, &mut io::stdin().lock(), &mut io::stderr())? {
                last
            } else {
                Saves::New
            }
        }
    };
    files
        .remember(name, sha256, saves)
        .map_err(|e| e.to_string())
}

/// Asks whether another file is an update of the game called `name`. There is no default: a wrong yes
/// gives the saves away, and a wrong no makes them seem lost.
fn ask(name: &str, input: &mut dyn BufRead, output: &mut dyn Write) -> Result<bool, String> {
    let error = |e: io::Error| format!("cannot ask about the saves: {e}");
    writeln!(
        output,
        "This is not the file of {name} that was run before. If it is an update of the same game,\n\
         continue with its saves. Otherwise it starts with saves of its own."
    )
    .map_err(error)?;
    loop {
        write!(output, "Continue with the saves? [y/n] ").map_err(error)?;
        output.flush().map_err(error)?;
        let mut answer = String::new();
        if input.read_line(&mut answer).map_err(error)? == 0 {
            return Err("not run: it was not said whether to continue with the saves".to_owned());
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_has_no_default() {
        let ask = |answers: &str| ask("game", &mut answers.as_bytes(), &mut Vec::new());
        assert_eq!(ask("y\n"), Ok(true));
        assert_eq!(ask(" No \n"), Ok(false));
        assert_eq!(ask("\nwhat\nyes\n"), Ok(true));
        ask("").unwrap_err();
        ask("\n").unwrap_err();
    }
}
