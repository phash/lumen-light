# arc42 — Lumen Desktop

Architekturdokumentation der nativen RAW-Entwickler-App „Lumen“ (Phase N). Die App ist in Rust
geschrieben (egui 0.37, wgpu 30, LibRaw 0.22.3) und liegt als eigener Cargo-Workspace in `desktop/`.
Sie bearbeitet RAW-Dateien lokal, ohne Upload und ohne Konto (ein Konto braucht nur, wer im Marketplace veröffentlicht). Sie verwaltet Bilder in einem
SQLite-Katalog und speichert den Bearbeitungsstand in Begleitdateien `.lumen` neben dem Foto.
Look und Logik bleiben gleich wie im Web-Editor: der TypeScript-Code ist das Orakel, die WebGL-Goldens
die Look-Referenz.

- **Stand:** 2026-12-21
- **Branch:** `feat/n11` (umgesetzt: N0 Spike bis N11 Workflow; N10 auf `main` (#94), N11 nicht gemergt, Publish offen)
- **Verantwortlich:** Manuel
- **Web-Pendant:** [arc42 — Lumen · light](../README.md) (Web-App: FastAPI, React, WebGL2)
- **Spiegelung:** Diese Doku wird im MRD-Projekt „Lumen Desktop“ gespiegelt. Maßgeblich ist die
  Fassung im Repo.

## Kapitel

| Nr. | Kapitel | Inhalt |
|---|---|---|
| 1 | [Einführung und Ziele](01-einfuehrung-ziele.md) | Aufgabenstellung, Nicht- und Anti-Ziele, Meilensteine, Qualitätsziele, Stakeholder |
| 2 | [Randbedingungen](02-randbedingungen.md) | Technische und organisatorische Vorgaben, Lizenzpolitik, Konventionen |
| 3 | [Kontextabgrenzung](03-kontextabgrenzung.md) | Fachlicher und technischer Kontext, gemeinsame Formate mit der Web-App |
| 4 | [Lösungsstrategie](04-loesungsstrategie.md) | Kernentscheidungen, Zerlegung in Crates, Technologieauswahl |
| 5 | [Bausteinsicht](05-bausteinsicht.md) | Whitebox Gesamtsystem, Crates, App-Module |
| 6 | [Laufzeitsicht](06-laufzeitsicht.md) | Öffnen, Regler ziehen, Import, Kamera-Import, Lupe, Batch-Apply, Export, Autosave, Start, Geräteverlust, Lumen-Ordner, Schärfe prüfen |
| 7 | [Verteilungssicht](07-verteilungssicht.md) | Nutzerrechner, Ordner und Dateien, Build- und Testumgebung |
| 8 | [Querschnittliche Konzepte](08-querschnittliche-konzepte.md) | Threads, Fehlerbehandlung, Datensicherheit, GPU/CPU-Speicher, Barrierefreiheit, Tests, Persistenz, Plugins, Lizenzen |
| 9 | [Architekturentscheidungen](09-architekturentscheidungen.md) | ADR-01 bis ADR-29 |
| 10 | [Qualitätsanforderungen](10-qualitaetsanforderungen.md) | Qualitätsbaum, Messprofile, Leistungsgates, Szenarien |
| 11 | [Risiken und technische Schulden](11-risiken-technische-schulden.md) | Leistungsrisiken, offene Messungen und Abnahmen, Schulden |
| 12 | [Glossar](12-glossar.md) | Begriffe aus Bild, Katalog, Lupe, Architektur und Qualitätssicherung |

## Quellen

- Projektkontext: [`CLAUDE.md`](../../../CLAUDE.md), Abschnitt „Desktop (Phase N)“
- Specs: [`docs/superpowers/specs/`](../../superpowers/specs/), Grundlage
  [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md)
- Pläne und Ledger („Interfaces as built“): [`docs/superpowers/plans/`](../../superpowers/plans/)
- Roadmap: [`docs/06-roadmap.md`](../../06-roadmap.md)

Diagramme sind Mermaid-Codeblöcke. Grenzwerte stehen verbindlich in
[Kapitel 10](10-qualitaetsanforderungen.md); andere Kapitel zitieren sie nur.
