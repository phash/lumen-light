//! `lumen [PFAD]` (Ruling 11: duenner Einstieg, alles in `lib.rs`).

use std::process::ExitCode;

use lumen::{cli, strings};

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args_os().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            eprintln!("{}", strings::CLI_SEE_HELP);
            return ExitCode::from(2);
        }
    };
    if args.version {
        println!("{}", strings::VERSION_TEXT);
        return ExitCode::SUCCESS;
    }
    if args.help {
        print!("{}", strings::HELP_TEXT);
        return ExitCode::SUCCESS;
    }
    if let Some(w) = cli::warn_extra(&args) {
        eprintln!("{w}");
    }
    match lumen::run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
