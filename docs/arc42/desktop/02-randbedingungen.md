# 2. Randbedingungen

Randbedingungen sind Vorgaben, die die Architektur einschränken. Sie stammen aus der
[Spec Desktop-App](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md), den
Meilenstein-Specs und dem Workspace selbst (`desktop/Cargo.toml`, `desktop/deny.toml`).

## 2.1 Technische Randbedingungen

| Randbedingung | Ausprägung | Herkunft |
|---|---|---|
| Sprache und Toolchain | Rust 1.100.0, festgelegt in `desktop/rust-toolchain.toml` (mit `rustfmt`, `clippy`), Edition 2024 | `rust-toolchain.toml`, `desktop/Cargo.toml` |
| Versionen | Alle Abhängigkeiten exakt gepinnt (`=x.y.z`) in `[workspace.dependencies]` | `desktop/Cargo.toml` |
| GPU | wgpu `=30.0.2`. Die App nutzt nur Vulkan (Linux) und DX12 (Windows), nie GL. Fehlt `FLOAT32_FILTERABLE`, liest `lumen-gpu` den Detail-Cache über 4 Loads (`DetailFilter::Load4`) | Spec, Abschnitt `lumen-gpu`; `app/lumen/src/device.rs`, `lumen-gpu/src/detail.rs`; [Spec N5](../../superpowers/specs/2026-12-04-n5-detail-design.md) |
| UI | eframe/egui/egui-wgpu `=0.37.0`, eframe mit `wgpu`, `wayland`, `x11`, `accesskit`, ohne `default_fonts`. egui bricht die API pro Minor-Version | `desktop/Cargo.toml` |
| RAW-Decode | LibRaw 0.22.3 als Git-Submodule, statisch gebaut (`cc` + `bindgen`) im Crate `libraw-sys` | Spec, Abschnitt `lumen-raw` |
| Parallelität im Decode | OpenMP ist Standard (`LUMEN_OPENMP`). Linux linkt System-`libgomp`, Windows (MSVC) braucht LLVM-`libomp` über `LUMEN_LIBOMP_DIR`, sonst bricht der Build ab | `libraw-sys/build.rs`, Ledger N2 |
| Katalog | SQLite über `rusqlite` `=0.43.0` (bundled), WAL-Modus, versionierte Migrationen | [Spec N6](../../superpowers/specs/2026-12-05-n6-catalog-design.md) |
| Nicht-RAW-Quellen | `image` `=0.25.10` nur mit `jpeg`, `png`, `tiff` | `desktop/Cargo.toml` |
| Plattformen | Linux x86_64 (Wayland und X11, CachyOS ist Hauptsystem) und Windows 10/11 x86_64. Keine macOS-Version | Spec, „Rahmenbedingungen“ |
| Referenz-Hardware | Leistungsziele gelten für ein Nikon-Z6III-NEF (24,5 MP). Referenz ist CachyTop (Radeon 680M), die testbox (UHD 630) darf etwa 2–3× langsamer sein | Spec, „Leistungsziele“ |
| Kameraformat | Nikon HE/HE★ dekodiert LibRaw nicht; die App meldet `UnsupportedCompression` mit festem deutschem Text | [N0-Spike-Ergebnis](../../superpowers/specs/2026-11-27-n0-spike-results.md), Ledger N2 |
| Gemeinsame Datenquellen | `schemas/edit-groups.json`, `schemas/default-presets.json` und `schemas/lensfun-profiles.json` werden per `include_str!` aus `schemas/` an der Repo-Wurzel in `lumen-core` eingebettet. `schemas/adjustments.schema.json` liest nur der Schema-Sync-Test (`lumen-core/tests/schema_sync.rs`). Seit N9 liegen sie dort (vorher `backend/schemas/`, `infra/lensfun/`) | Plan N1, Builder-Ruling 1; Ledger N7 |
| Orakel für die Logik | Der TS-Code des Web-Editors ist das Orakel für `lumen-core`. Vektoren aus `frontend/scripts/vectors/`, Toleranz 1e-14 relativ | [Plan N1](../../superpowers/plans/2026-11-28-n1-lumen-core.md) |
| Look-Referenz | Goldens kommen aus dem WebGL-Renderer (`frontend/golden/`, `pnpm golden`), Toleranz max. 2/255 | Ledger N2 |
| Kein Netz | Netzwerk nur auf Zutun des Nutzers (Marketplace öffnen, Anmelden, Veröffentlichen). Einziger Netz-Baustein ist `lumen-net` (N9), sein Thread startet erst beim ersten Auftrag; kein Netz beim Start oder im Hintergrund | Spec, Anti-Ziele |

## 2.2 Organisatorische Randbedingungen

| Randbedingung | Ausprägung |
|---|---|
| Team | Ein Projektverantwortlicher (Manuel), Umsetzung in Claude-Sitzungen. Entscheidungen von Manuel heißen in Specs und Ledgern „Ruling“ bzw. „Entscheidung“ |
| Vorgehen | Pro Meilenstein Spec (`docs/superpowers/specs/`), Plan mit Tasks und Ledger mit „Interfaces as built“ (`docs/superpowers/plans/`). TDD und Clean Code nach den MRD-Conventions |
| Repo | Privates Repo `lumen-light`, Desktop-App als Cargo-Workspace `desktop/`. Spikes unter `desktop/spikes/` sind eigene Workspaces und nicht in `make ci` |
| Tests auf testbox | Testläufe und schwere Builds laufen auf testbox über `tb-run`, nicht auf dem Entwicklungsrechner |
| CI | `tb-ci` auf testbox baut jeden neuen Commit mit dem Root-`ci.sh` (Desktop-, Frontend- und Backend-Gates). GitHub Actions sind abgeschaltet. Desktop-Teil: `make -C desktop ci` = `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny` |
| Windows-Prüfung | Cross-Build auf testbox mit `cargo-xwin` (`desktop/scripts/build-windows.sh`), Funktionstest in einer Windows-11-VM über `tb-win`. Die VM hat keine GPU, wgpu läuft dort über DX12-WARP: das taugt für Funktion, nicht für Leistung |
| Leistungs-Gates | `lumen-bench --gate testbox\|reference`; Grenzen werden nicht gelockert. Serien nur auf ruhiger testbox (`scripts/ruhige-testbox.sh`) |
| Testdaten | RAW-Korpus auf testbox unter `/srv/tbdata/archive/work/lumen-raw-samples`; mit `LUMEN_REQUIRE_FIXTURES=1` sind fehlende Fixtures ein Fehler |
| Paketierung | Seit N10: AppImage, PKGBUILD (`lumen-bin`), `.deb`; Windows-NSIS-Installer, unsigniert in v1, seit N11 „Nur für mich“ oder „Für alle“ |

## 2.3 Lizenzpolitik

| Punkt | Regel |
|---|---|
| Lumen selbst | Workspace-Lizenz `AGPL-3.0-or-later WITH AdditionRef-Lumen-Plugin-Exception` |
| Plugin-Crates | `lumen-plugin-manifest` und `lumen-plugin-api` unter `MIT OR Apache-2.0`, siehe [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md) |
| LibRaw | Dual LGPL-2.1/CDDL-1.0. Lumen nutzt es unter LGPL-2.1 (Entscheidung Manuel 2026-11-27), `libraw-sys` trägt `LGPL-2.1-only`. Statisches Linken ist zulässig, weil der Quelltext offen ist und Nutzer neu linken können |
| Fremde Programme | darktable, RawTherapee, RapidRAW (GPL/AGPL): nur Ideen und veröffentlichte Algorithmen, kein Code |
| Prüfung | `cargo-deny` (`make -C desktop deny`, Teil von `make ci`) mit Positivliste in `desktop/deny.toml`: die Lumen-Lizenz, `LGPL-2.1-only`, `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`. Enge Ausnahmen nur je Crate: `notify` (`CC0-1.0`), `xxhash-rust` (`BSL-1.0`). Wildcard-Versionen sind verboten |
| Schriften | Noto-Schriften eingebettet (OFL-1.1, Lizenztext und Prüfsummen in `app/lumen/assets/fonts/`) |

## 2.4 Konventionen

| Konvention | Ausprägung |
|---|---|
| UI-Sprache | Deutsch mit echten Umlauten. Alle UI-Texte stehen in `app/lumen/src/strings.rs`; der Test `strings_only.rs` findet verstreute Literale |
| Schriften | Eingebettet (Noto), kein `default_fonts`. kittest-Harness immer mit `lumen::setup_context`, sonst fehlen Glyphen |
| Barrierefreiheit | AccessKit über eframe. Test-IDs sind die exakten Web-`data-testid`-Namen als AccessKit `author_id` (`app/lumen/src/ui/ids.rs`, Prüfung `tests/ui_ids.rs`). Ansagen über unsichtbare Live-Regionen (z. B. `editor-announce`) |
| Befehle | Jede Aktion (Knopf, Menü, Taste) läuft als `builtin.*`-Befehl über den `CommandBus`; die Tastentabelle `lumen_core::editor::keys::BINDINGS` ist die einzige Quelle |
| Kommentare und Testnamen | Deutsch ohne Umlaute |
| Wire-Format | camelCase wie im Web, damit Edit-State, Presets und YAML kompatibel bleiben |
| JS-Zahlensemantik | In `lumen-core` nur über `lumen_core::js` (`max`, `min`, `round`, `to_fixed`, `fmt_number`), nie `f64::max` |
| Commits | Conventional Commits (`feat()`, `fix()`, `refactor()`, `docs()`, `chore()`) |

Siehe auch [Kontextabgrenzung](03-kontextabgrenzung.md) und
[Architekturentscheidungen](09-architekturentscheidungen.md).
