//! `lumen [PFAD]` (Ruling 11: duenner Einstieg, alles in `lib.rs`).

use std::process::ExitCode;

use lumen::{cli, device, strings};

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
        Err(e) if device::is_no_adapter(&e) => {
            // Immer stderr: rfd zeigt ohne gtk3 unter Linux nur per zenity.
            let (text, code) = device::no_adapter_exit(&e.to_string());
            eprintln!("{text}");
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(strings::APP_NAME)
                .set_description(text)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            ExitCode::from(code as u8)
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
