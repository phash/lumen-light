//! Kommandozeile: `lumen [PFAD]`, `--selftest PFAD`, `--version`, `--help`
//! (Spec „Öffnen“, „Kommandozeile“).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::strings;

/// Ausgewertete Argumente. Mehrere Pfade: der erste gilt, die App warnt auf
/// stderr (`warn_extra`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub paths: Vec<PathBuf>,
    pub selftest: Option<PathBuf>,
    pub version: bool,
    pub help: bool,
}

/// Wertet die Argumente **ohne** Programmnamen aus (`args_os().skip(1)`).
/// Nach `--` ist alles ein Pfad. Fehlertexte stehen in `strings`.
pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut args = args.peekable();
    let mut nur_pfade = false;
    while let Some(a) = args.next() {
        if nur_pfade {
            out.paths.push(PathBuf::from(a));
            continue;
        }
        match a.to_str() {
            Some("--") => nur_pfade = true,
            Some("--version" | "-V") => out.version = true,
            Some("--help" | "-h") => out.help = true,
            Some("--selftest") => {
                let pfad = args.next_if(|n| !n.to_string_lossy().starts_with("--"));
                match pfad {
                    Some(p) => out.selftest = Some(PathBuf::from(p)),
                    None => return Err(strings::CLI_SELFTEST_NEEDS_PATH.to_owned()),
                }
            }
            Some(s) if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("{}{s}", strings::CLI_UNKNOWN_OPTION_PREFIX));
            }
            _ => out.paths.push(PathBuf::from(a)),
        }
    }
    Ok(out)
}

/// Warntext fuer stderr, wenn mehr als ein Pfad angegeben ist (nennt den
/// geoeffneten und die ignorierten Pfade); sonst `None`.
pub fn warn_extra(args: &Args) -> Option<String> {
    let (erster, rest) = args.paths.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let ignoriert: Vec<String> = rest.iter().map(|p| p.display().to_string()).collect();
    Some(format!(
        "{}{}{}{}",
        strings::CLI_EXTRA_PATHS_PREFIX,
        erster.display(),
        strings::CLI_EXTRA_PATHS_IGNORED,
        ignoriert.join(strings::LIST_SEPARATOR)
    ))
}

/// Macht einen Pfad (Kommandozeile, Dialog, Ablegen) einmal absolut,
/// gegen das aktuelle Arbeitsverzeichnis und ohne Symlinks aufzuloesen
/// (Final-Review 1): `lumen DSC_0001.NEF` aus dem Fotoordner hat sonst den
/// Elternordner `""`, der sich nicht lesen laesst. Scheitert das (kein
/// Arbeitsverzeichnis), bleibt der Pfad, wie er ist.
pub fn absolute(p: PathBuf) -> PathBuf {
    if p.is_absolute() {
        return p;
    }
    std::path::absolute(Path::new(&p)).unwrap_or(p)
}
