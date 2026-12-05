//! Alle UI-Texte stehen in `strings.rs` (Spec „Schriften, Umlaute, Symbole“):
//! ausserhalb von `strings.rs` und `ui/ids.rs` kein String-Literal mit
//! Nicht-ASCII-Zeichen und kein Text als erstes Argument der Text-Widgets.

mod common;

use std::path::{Path, PathBuf};

/// Aufrufe, deren erstes Argument (bei `checkbox` das zweite) UI-Text ist.
const TEXT_AUFRUFE: [&str; 8] = [
    "label",
    "button",
    "on_hover_text",
    "RichText::new",
    "heading",
    "selectable_label",
    "checkbox",
    "menu_button",
];

/// Ein Literal mit Zeile und dem Code davor (ohne Kommentare).
struct Literal {
    zeile: usize,
    inhalt: String,
    davor: String,
}

/// Sehr kleiner Rust-Lexer: Kommentare (`//`, `/* */`) fallen weg,
/// String-Literale (normal, roh, Byte) und Zeichenliterale werden gesammelt.
fn literale(quelle: &str) -> Vec<Literal> {
    let c: Vec<char> = quelle.chars().collect();
    let mut code = String::new();
    let mut out = Vec::new();
    let mut zeile = 1;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        if ch == '\n' {
            zeile += 1;
            code.push(ch);
            i += 1;
        } else if ch == '/' && next == Some('/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && next == Some('*') {
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                if c[i] == '\n' {
                    zeile += 1;
                }
                i += 1;
            }
            i += 2;
        } else if ch == '"' || ((ch == 'r' || ch == 'b') && starts_raw_or_byte(&c, i)) {
            let start_zeile = zeile;
            // Praefix (r, b, br) und Rauten zaehlen.
            let mut j = i;
            let mut roh = false;
            while c[j] == 'r' || c[j] == 'b' {
                roh |= c[j] == 'r';
                j += 1;
            }
            let mut rauten = 0;
            while c[j] == '#' {
                rauten += 1;
                j += 1;
            }
            j += 1; // oeffnendes "
            let mut inhalt = String::new();
            while let Some(&x) = c.get(j) {
                if !roh && x == '\\' {
                    inhalt.push(x);
                    if let Some(&y) = c.get(j + 1) {
                        inhalt.push(y);
                        if y == '\n' {
                            zeile += 1;
                        }
                    }
                    j += 2;
                    continue;
                }
                if x == '"' && (0..rauten).all(|k| c.get(j + 1 + k) == Some(&'#')) {
                    j += 1 + rauten;
                    break;
                }
                if x == '\n' {
                    zeile += 1;
                }
                inhalt.push(x);
                j += 1;
            }
            out.push(Literal {
                zeile: start_zeile,
                inhalt,
                davor: code.clone(),
            });
            code.push_str("\"\"");
            i = j;
        } else if ch == '\'' {
            // Zeichenliteral ('x', '\n', '…') oder Lebensdauer ('a).
            let ende = if next == Some('\\') {
                (i + 2..c.len()).find(|&k| c[k] == '\'')
            } else if c.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match ende {
                Some(e) => {
                    out.push(Literal {
                        zeile,
                        inhalt: c[i + 1..e].iter().collect(),
                        davor: code.clone(),
                    });
                    code.push_str("' '");
                    i = e + 1;
                }
                None => {
                    code.push(ch);
                    i += 1;
                }
            }
        } else {
            code.push(ch);
            i += 1;
        }
    }
    out
}

/// `r"`, `r#"`, `b"`, `br"`, `br#"` an Position i (nicht Teil eines Bezeichners).
fn starts_raw_or_byte(c: &[char], i: usize) -> bool {
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return false;
    }
    let mut j = i;
    while j < c.len() && (c[j] == 'r' || c[j] == 'b') && j - i < 2 {
        j += 1;
    }
    while j < c.len() && c[j] == '#' {
        j += 1;
    }
    j > i && c.get(j) == Some(&'"')
}

/// Name des Aufrufs, in dessen Argumentliste das Literal steht, und die Zahl
/// der Kommas davor auf oberster Ebene; `None` ausserhalb eines Aufrufs.
/// Makros (`format!(`, `concat!(`), namenlose Klammern sowie Bloecke und
/// Felder (`{`, `[`) sind durchlaessig: die Suche laeuft nach aussen weiter,
/// es zaehlen Name und Kommas des umschliessenden Aufrufs
/// (`ui.label(format!("Hallo {x}"))`, `ui.label(if a { "Ja" } else { "Nein" })`).
fn aufruf(davor: &str) -> Option<(String, usize)> {
    let b: Vec<char> = davor.chars().collect();
    let mut tiefe = 0i32;
    let mut kommas = 0;
    let mut k = b.len();
    while k > 0 {
        k -= 1;
        match b[k] {
            ')' | ']' | '}' => tiefe += 1,
            '(' | '[' | '{' if tiefe > 0 => tiefe -= 1,
            '[' | '{' => kommas = 0,
            '(' => {
                let mut s = k;
                while s > 0 && (b[s - 1].is_alphanumeric() || b[s - 1] == '_' || b[s - 1] == ':') {
                    s -= 1;
                }
                // Leerer Name: Makro (Suche endet am `!`) oder namenlose Klammer.
                if s == k {
                    kommas = 0;
                    continue;
                }
                let name: String = b[s..k].iter().collect();
                return Some((name, kommas));
            }
            ',' if tiefe == 0 => kommas += 1,
            ';' if tiefe == 0 => return None,
            _ => {}
        }
    }
    None
}

/// Verstoesse in einer Quelle als (Zeile, Grund).
fn verstoesse(quelle: &str) -> Vec<(usize, String)> {
    let mut v = Vec::new();
    for l in literale(quelle) {
        if !l.inhalt.is_ascii() {
            v.push((l.zeile, format!("Nicht-ASCII-Literal {:?}", l.inhalt)));
            continue;
        }
        if !l.inhalt.chars().any(char::is_alphabetic) {
            continue;
        }
        if let Some((name, kommas)) = aufruf(&l.davor) {
            let kurz = name.rsplit('.').next().unwrap_or(&name).to_string();
            let treffer = TEXT_AUFRUFE.iter().any(|t| {
                (kurz == *t || kurz.ends_with(&format!("::{t}")) || name.ends_with(t))
                    && kommas == usize::from(*t == "checkbox")
            });
            if treffer {
                v.push((l.zeile, format!("Text in {name}(…): {:?}", l.inhalt)));
            }
        }
    }
    v
}

fn rs_dateien(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.unwrap().path();
        if p.is_dir() {
            rs_dateien(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn pruefer_findet_verstoesse() {
    let quelle = "fn f(ui: &mut Ui) {\n\
        ui.label(\"Hallo\");\n\
        // ui.label(\"Kommentar\") zaehlt nicht\n\
        let x = \"Größe\";\n\
        ui.label(strings::X);\n\
        ui.checkbox(&mut b, \"An\");\n\
        egui::RichText::new(\"Text\");\n\
        ui.add(Button::new(x)).on_hover_text(r#\"Tipp\"#);\n\
        ui.label(format!(\"{}\", 1));\n\
        let id = \"editor-help\";\n\
        let c = '…';\n\
        foo(\"label\", bar);\n\
        ui.label(format!(\"Hallo {x}\"));\n\
        egui::RichText::new(format!(\"Datei {n}\"));\n\
        ui.label(if a { \"Ja\" } else { \"Nein\" });\n\
        ui.label(format!(\"{}\", \"Wert\"));\n\
        ui.label([\"Eins\", \"Zwei\"][i]);\n\
        log::warn!(\"Nur Log\");\n\
        ui.menu_button(strings::X, |ui| { foo(format!(\"Intern {x}\")) });\n\
        let t = [\"Feld\"];\n\
    }\n";
    let zeilen: Vec<usize> = verstoesse(quelle).iter().map(|(z, _)| *z).collect();
    assert_eq!(
        zeilen,
        vec![2, 4, 6, 7, 8, 11, 13, 14, 15, 15, 16, 17, 17],
        "{:?}",
        verstoesse(quelle)
    );
}

#[test]
fn ui_texte_nur_in_strings() {
    let src = common::repo_root().join("desktop/app/lumen/src");
    let mut dateien = Vec::new();
    rs_dateien(&src, &mut dateien);
    dateien.sort();
    let mut geprueft = 0;
    let mut treffer = Vec::new();
    for p in &dateien {
        let rel = p
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "strings.rs" || rel == "ui/ids.rs" {
            continue;
        }
        geprueft += 1;
        let quelle = std::fs::read_to_string(p).unwrap();
        for (z, grund) in verstoesse(&quelle) {
            treffer.push(format!("{}:{z}: {grund}", p.display()));
        }
    }
    assert!(geprueft >= 6, "zu wenige Quelldateien gefunden: {geprueft}");
    assert!(
        treffer.is_empty(),
        "UI-Texte ausserhalb von strings.rs:\n{}",
        treffer.join("\n")
    );
}

/// Reglertexte kommen aus `AdjustmentDefinition`; die eine Ausnahme
/// (Luminanz-Entrauschen, Ruling 7) nennt der Modul-Kommentar von
/// `strings.rs`, und `NR_LUMA`/`NR_LUMA_TOOLTIP` stehen dort.
#[test]
fn ausnahme_luminanz_im_modulkommentar() {
    let quelle =
        std::fs::read_to_string(common::repo_root().join("desktop/app/lumen/src/strings.rs"))
            .unwrap();
    let kopf: String = quelle
        .lines()
        .take_while(|l| l.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    for name in ["NR_LUMA", "NR_LUMA_TOOLTIP", "noiseReduction"] {
        assert!(
            kopf.contains(name),
            "{name} fehlt im Modul-Kommentar:\n{kopf}"
        );
    }
    assert!(lumen::strings::all().contains(&lumen::strings::NR_LUMA));
}
