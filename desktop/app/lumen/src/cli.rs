//! Kommandozeile: `lumen [PFAD]`, `--selftest PFAD`, `--selftest-catalog
//! ORDNER` (N6), `--version`, `--help` (Spec „Öffnen“, „Kommandozeile“).

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::strings;

/// Ausgewertete Argumente. Mehrere Pfade: der erste gilt, die App warnt auf
/// stderr (`warn_extra`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub paths: Vec<PathBuf>,
    pub selftest: Option<PathBuf>,
    /// `--selftest-catalog ORDNER` (N6 Task 22): Katalog-Selbsttest ohne
    /// Fenster, `ORDNER` = Wurzel des Referenz-Imports; seit N7 Task 16 mit
    /// Default-Presets, Lupe (1:1-Kachel, GPU ohne Fenster) und Batch-Apply.
    pub selftest_catalog: Option<PathBuf>,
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
            Some("--selftest-catalog") => {
                let pfad = args.next_if(|n| !n.to_string_lossy().starts_with("--"));
                match pfad {
                    Some(p) => out.selftest_catalog = Some(PathBuf::from(p)),
                    None => return Err(strings::CLI_SELFTEST_CATALOG_NEEDS_PATH.to_owned()),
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
///
/// `..` faellt weg (Final-Review 2. Runde), damit `lumen ../x.NEF` denselben
/// Schluessel (Sitzung, Autosave) hat wie der Dialog-Pfad: lexikalisch,
/// solange das dieselbe Datei ist; fuehrt `..` hinter einem Symlink
/// woanders hin, gilt der kanonische Elternordner.
pub fn absolute(p: PathBuf) -> PathBuf {
    let abs = if p.is_absolute() {
        p
    } else {
        match std::path::absolute(Path::new(&p)) {
            Ok(a) => a,
            Err(_) => return p,
        }
    };
    if !abs.components().any(|c| c == Component::ParentDir) {
        return abs;
    }
    let lexisch = lexically_normal(&abs);
    match (std::fs::canonicalize(&lexisch), std::fs::canonicalize(&abs)) {
        (Ok(l), Ok(a)) if l == a => lexisch,
        _ => physical_parent(&abs).unwrap_or(abs),
    }
}

/// `.` und `..` rein lexikalisch entfernt.
fn lexically_normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Kanonischer Elternordner plus Dateiname (die Datei selbst bleibt
/// unaufgeloest, wie im Dialog).
fn physical_parent(p: &Path) -> Option<PathBuf> {
    let name = p.file_name()?;
    Some(std::fs::canonicalize(p.parent()?).ok()?.join(name))
}
