//! `history` gegen die Referenzvektoren aus `frontend/scripts/vectors/history.ts`
//! (echter Store unter vi.useFakeTimers, Zustand = exposure).
mod common;

use common::{Fixture, cases, num};
use lumen_core::history::{DEBOUNCE_MS, History, MAX_HISTORY, Millis};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("history")
}

/// Spielt ein Skript wie der TS-Exporter: vor jedem Schritt `tick(t)`
/// (die App ruft tick pro Frame), dann der Befehl.
fn spiele(steps: &[Value]) -> Vec<Value> {
    let mut h: History<f64> = History::new();
    let mut current = 0.0_f64;
    let mut out = Vec::new();
    for step in steps {
        let s = step.as_array().expect("Schritt");
        let op = s[0].as_str().expect("op");
        let t = Millis(s[1].as_u64().expect("t"));
        let committed = h.tick(t);
        let extra = match op {
            "capture" => {
                h.capture_before(&current, t);
                current = num(&s[2]);
                Value::Null
            }
            "tick" => json!(committed),
            "undo" | "redo" => {
                let r = if op == "undo" {
                    h.undo(current)
                } else {
                    h.redo(current)
                };
                match r {
                    Some(x) => {
                        current = x;
                        json!(x)
                    }
                    None => Value::Null,
                }
            }
            "flush" => {
                h.flush();
                Value::Null
            }
            "clear" => {
                h.clear();
                current = 0.0;
                Value::Null
            }
            other => panic!("unbekannter Befehl {other}"),
        };
        out.push(json!([h.past_len(), h.future_len(), current, extra]));
    }
    out
}

#[test]
fn verlauf_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "historyScript") {
        let steps = c.input["steps"].as_array().expect("steps");
        let want = c.output.as_array().expect("output");
        assert_eq!(steps.len(), want.len(), "{}", c.name);
        let got = spiele(steps);
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            let w = w.as_array().expect("Ausgabe");
            let g = g.as_array().expect("Ausgabe");
            assert_eq!(g[0], w[0], "{} Schritt {i} {}: past", c.name, steps[i]);
            assert_eq!(g[1], w[1], "{} Schritt {i} {}: future", c.name, steps[i]);
            assert_eq!(
                g[2].as_f64().expect("exposure").to_bits(),
                num(&w[2]).to_bits(),
                "{} Schritt {i} {}: exposure",
                c.name,
                steps[i]
            );
            match &w[3] {
                Value::Null | Value::Bool(_) => {
                    assert_eq!(g[3], w[3], "{} Schritt {i} {}: extra", c.name, steps[i]);
                }
                v => assert_eq!(
                    g[3].as_f64().map(f64::to_bits),
                    Some(num(v).to_bits()),
                    "{} Schritt {i} {}: wiederhergestellt",
                    c.name,
                    steps[i]
                ),
            }
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants")[0];
    assert_eq!(c.output["MAX_HISTORY"].as_u64(), Some(MAX_HISTORY as u64));
    // DEBOUNCE_MS ist in TS privat; die Skripte pinnen ihn (Tick bei 249/250).
    assert_eq!(DEBOUNCE_MS, 250);
}

#[test]
fn frist_gleitet_ohne_hoechstwartezeit() {
    let mut h: History<u32> = History::new();
    h.capture_before(&0, Millis(0));
    h.capture_before(&1, Millis(200));
    assert_eq!(h.next_deadline(), Some(Millis(450)));
    assert!(!h.tick(Millis(449)));
    assert!(h.tick(Millis(450)));
    assert_eq!(h.next_deadline(), None);
    // Erster Zustand des Bursts gewinnt.
    assert_eq!(h.undo(2), Some(0));
    assert_eq!(h.redo(0), Some(2));
}

#[test]
fn verwerfen_ohne_commit() {
    let mut h: History<u32> = History::new();
    h.capture_before(&0, Millis(0));
    h.cancel_pending();
    assert!(!h.tick(Millis(1000)));
    assert!(!h.can_undo());
    h.capture_before(&5, Millis(2000));
    h.flush();
    assert!(h.can_undo());
    assert!(!h.can_redo());
    h.clear();
    assert_eq!((h.past_len(), h.future_len()), (0, 0));
    assert!(!h.can_undo());
}

#[test]
fn redo_ueberlauf_ohne_kappe() {
    // Ruling 10: redo haengt ohne MAX_HISTORY-Kappe an past an. Ueber die
    // oeffentliche API ist das nicht beobachtbar (past + future <= 50), aber
    // past darf nach redo nie gekuerzt werden.
    let mut h: History<usize> = History::new();
    for i in 0..60 {
        let t = Millis(i as u64 * 300);
        h.tick(t);
        h.capture_before(&i, t);
    }
    h.flush();
    assert_eq!(h.past_len(), MAX_HISTORY);
    let mut cur = 60;
    for _ in 0..MAX_HISTORY {
        cur = h.undo(cur).expect("undo");
    }
    assert_eq!(cur, 10, "die aeltesten 10 sind weggefallen");
    assert_eq!(h.undo(cur), None);
    for _ in 0..MAX_HISTORY {
        cur = h.redo(cur).expect("redo");
    }
    assert_eq!(cur, 60);
    assert_eq!((h.past_len(), h.future_len()), (MAX_HISTORY, 0));
}
