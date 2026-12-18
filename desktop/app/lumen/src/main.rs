//! `lumen [PFAD]`, `lumen --selftest PFAD`, `lumen --selftest-catalog ORDNER`
//! (Ruling 11: duenner Einstieg, alles in `lib.rs`).

use std::process::ExitCode;

use lumen::{cli, device, diag, diag_headless, diag_loupe, lifecycle, selftest, strings};

fn main() -> ExitCode {
    let main_start = std::time::Instant::now();
    // Vor allen Threads, gleich wie `lumen-bench` (N7 Task 16, Ruling B).
    if !lumen_raw::alloc::configure() {
        eprintln!("lumen: {}", lumen_raw::alloc::CONFIGURE_FAILED);
    }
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
    if let Some(p) = args.selftest.clone() {
        // Selbsttest (Ruling 8/18): `selftest.json` im aktuellen Ordner.
        let r = selftest::run(p, selftest::headless_from_env());
        return if r.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    if let Some(p) = args.selftest_catalog.clone() {
        // Katalog-Selbsttest (N6 Task 22): `catalog-selftest.json` im
        // aktuellen Ordner, ohne Fenster.
        return if selftest::catalog::run(p).ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    // LUMEN_DIAG=library (N6 Task 21): ohne eframe-Fenster messen.
    match diag::LibraryDiag::from_env() {
        Ok(Some(d)) => return diag_headless::run(d, main_start),
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    // LUMEN_DIAG=loupe (N7 Task 16): Lupen-Ablauf ohne eframe-Fenster.
    match diag::LoupeDiag::from_env() {
        Ok(Some(d)) => return diag_loupe::run(&d),
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    }
    if let Some(w) = cli::warn_extra(&args) {
        eprintln!("{w}");
    }
    // LUMEN_RESTARTS / LUMEN_RESTART_AT (Neustart nach Grafikfehler) und
    // LUMEN_DIAG=frames.
    match lumen::run(args, lifecycle::StartEnv::from_env()) {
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
