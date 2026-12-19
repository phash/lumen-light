# 8. Querschnittliche Konzepte

Dieses Kapitel beschreibt Regeln, die in mehreren Bausteinen gelten. Die Bausteine selbst stehen in
der [Bausteinsicht](05-bausteinsicht.md), Abläufe in der [Laufzeitsicht](06-laufzeitsicht.md).
Grundlage sind die Specs unter [specs/](../../superpowers/specs/) und die Ledger unter
[plans/](../../superpowers/plans/).

## 8.1 Thread-Modell und Nachrichten

### Grundregel: `logic()` arbeitet, `ui()` zeichnet

Die App (`app/lumen`) erledigt Arbeit nur in `logic()` (`tick_logic`) und in eigenen Threads.
`ui()` zeichnet nur. Gerendert wird nur bei `dirty`, mit genau einem `Developer` auf dem UI-Thread.
Grund: KWin schickt bei ausgeschaltetem Bildschirm (DPMS) keine Frame-Callbacks, eframe ruft `ui()`
dann nicht mehr auf. Hintergrundarbeit darf deshalb nie an `ui()` hängen.

Jede Aktion (Knopf, Menü, Taste) läuft als `builtin.*`-Befehl über den `CommandBus`
(`commands.rs`). Die Seitenleiste entsteht aus `PanelDesc`-Daten (`builtin_panels.rs`).

### Threads

| Thread | Aufgabe | Quelle |
|---|---|---|
| UI-Thread | eframe, `logic()`/`ui()`, interaktives Rendern | N3 |
| `lumen-open`, `lumen-prepare` | Bild öffnen (Stufen), Vorbereitung (Proxy, Rauschmodell) | N3, N5 |
| `lumen-hash` | SHA-256-Fingerabdruck der geöffneten Datei (`lumen-raw/src/staged.rs`) | N3 |
| `lumen-io` | Strikt der Reihe nach: Ordner auflisten, Begleitdateien lesen und schreiben, YAML-Profile lesen und schreiben, liegengebliebene Katalog-Begleitdateien (`WritePending`), JPEG-Kodierung der Editor-Vorschaubilder (`EncodeThumb`) | N3, N6, N7 |
| `lumen-settings` | Entprelltes Schreiben von `settings.toml` | Code-Review (#86) |
| `lumen-pipelines` | Baut die übrigen Develop-Varianten; bis dahin rendert die Uber-Variante | N4 |
| `lumen-catalog-w` | Einziger Schreiber des Katalogs; meldet jede Meta-/Edit-Änderung als `CatalogEvent::ImagesChanged` | N6 |
| `lumen-catalog-read` | Lesezugriffe des Katalogs | N6 |
| Job-Pool `lumen-job-{i}`, `lumen-import-<job>`, `lumen-import-resume`, `lumen-hash-job` | Import- und Hintergrundjobs; Größe aus `lumen_core::sched::CpuBudget`; `lumen-hash-job` = Inhalts-Hash als Dauer-Job | N6 |
| `lumen-tmp-clean`, `lumen-free-space`, `lumen-photo-root` | Katalog-Kurzläufer | N6 |
| `lumen-volumes`, `lumen-sidecar`, `lumen-watch`, `lumen-reconcile` | Laufwerke, `.lumen`/XMP lesen, Dateiwächter, Abgleich | N6 |
| `lumen-card-scan`, `lumen-card-copy`, `lumen-card-hash` | Kamera-Import | N6 |
| `lumen-thumb-io-{i}` (4), `lumen-thumb-gpu` | JPEG-Dekodieren der Vorschaubilder, GPU-Hintergrund-Renderer | N6 |
| `lumen-loupe-open`, `lumen-loupe-prep`, `lumen-loupe-sharp` | Lupe: Öffnen; Hochladen je Render-Platz (Proxy, Zoom-Kachel, sigma, Neuaufbau der Editor-Sitzung); Schärfemessung | N7 |
| `lumen-suggest`, `lumen-trim`, `lumen-reveal` | Kurzläufer: Smart-Suggestion-Statistik, `malloc_trim` nach Lupe/Vergleich, Ordner im Dateimanager zeigen | N6, N7 |
| `lumen-export`, `lumen-export-decode` | Export-Stapel: `lumen-export` steuert und rendert, `lumen-export-decode` dekodiert das nächste Bild voraus und gibt es über einen Kanal ohne Puffer (Rendezvous) ab. Daher höchstens 2 Bilder gleichzeitig | N8 |
| `lumen-net`, `lumen-net-login`, `lumen-net-browser`, `lumen-mkt-img` | Einziger Netz-Thread (startet erst beim ersten Auftrag), Loopback-Empfänger der Anmeldung, Browser-Start; Dekodieren der Marketplace-Vorschauen. Das Vorschaubild zum Veröffentlichen rendert `lumen-export` | N9 |

### Nachrichtenwege

```mermaid
flowchart LR
    UI["UI-Thread<br/>logic() / ui()"]
    subgraph Kat["lumen-catalog"]
        W["lumen-catalog-w"]
        R["lumen-catalog-read"]
        J["Job-Pool, Watcher,<br/>Hash, Sidecar …"]
    end
    IO["lumen-io"]
    EX["lumen-export"]
    TG["lumen-thumb-gpu"]
    SCH["GpuScheduler"]
    UI -- "CatalogPort (Befehle)" --> W
    UI -- "CatalogPort" --> R
    W -- "CatalogEvent" --> UI
    R -- "CatalogEvent" --> UI
    J -- "CatalogEvent" --> UI
    UI -- "Schreibaufträge" --> IO
    IO -- "Ergebnisse" --> UI
    UI -- "Stapel, Abbruch" --> EX
    EX -- "ExportEvent / ExportProgress" --> UI
    EX --> SCH
    TG --> SCH
    UI -- "ThumbJobs::on_edit_change → on_interaction()" --> SCH
```

- **Katalog**: Die App spricht nur über `Catalog::poll()` aus `logic()` und den Port
  `catalog_bridge::CatalogPort`. `Catalog::open(paths, notify)` ist asynchron, Ergebnis
  `CatalogEvent::Opened` oder `OpenFailed`. Jede neue `Catalog`-Methode bzw. `CatalogEvent`-Variante
  erweitert im selben Commit `catalog_bridge.rs` und den Fake `tests/common/fake_catalog.rs`.
- **Zeilen in `ui()`**: einziger Lesepfad ist `RowCache` (LRU 2 000).
- **Export**: `export_worker.rs` meldet `ExportEvent`/`ExportProgress` per Kanal an `logic()`.
- **App-Ereignisse** (`events.rs`): `AppEvent::ImageOpened`, `EditChanged` (je History-Commit,
  250 ms gebündelt), `SelectionChanged` (100 ms entprellt), `ImportDone`, `Interaction`. Der
  Kanal ist begrenzt, älteste Ereignisse fallen weg. Er hat im App-Code noch keinen Leser und ist
  die Naht für den späteren Plugin-EventBus. `last_interaction()` steuert das `CpuBudget`.
- **Interaktion an die GPU**: Den `GpuScheduler` informiert die App direkt. Jede Edit-Änderung
  ruft `ThumbJobs::on_edit_change`, das `GpuScheduler::on_interaction()` aufruft; die Lupe tut
  dasselbe.

## 8.2 Fehlerbehandlung

### Grafikfehler und Geräteverlust

- Ein eigener Handler (`install_error_hook` in `device.rs`) ersetzt den panikenden Standard-Handler
  von wgpu. Der erste unbehandelte Fehler landet als Text im Zustand; `logic()` prüft ihn je Durchlauf.
- **OOM ist kein Geräteverlust.** Das Gerät wird mit `lumen-thumb-gpu` und `lumen-export` geteilt;
  ein gescheiterter Hintergrundauftrag darf die App nicht neu starten. Vordergrund-Pfade fangen OOM
  selbst in Fehlerbereichen (`push_error_scope(OutOfMemory)`). Nach OOM leert `invalidate_caches()`
  alle GPU-Caches.
- **Geräteverlust** (`on_device_lost`): Vorschaubild-Renderer anhalten, Lupe schließen, offene
  Schreibaufträge höchstens `QUIT_WAIT_MS` (3 000 ms) abwarten, Einstellungen schreiben, Katalog
  schließen, dann neu starten. Ein Katalog-Bild wird nach dem Neustart per ID wieder geöffnet
  (`LUMEN_RESTART_IMAGE_ID`, `LUMEN_RESTART_VIEW`).
- **Neustart-Zähler**: `LUMEN_RESTARTS` und `LUMEN_RESTART_AT` (Unix-ms). Ein weiterer Grafikfehler
  innerhalb von `RESTART_WINDOW_MS` (60 s) nach einem Neustart zeigt die Fehlerseite statt eines
  Neustarts (`lifecycle.rs`, Ruling 7 aus N3).
- Kein Adapter: Meldung und Exit-Code 1. Software-Rasterer werden auf stderr gemeldet.

### Export

Der Export halbiert die Kachelgröße bei `Admit::TooBig` oder OOM, ab 1024 bis `EXPORT_TILE_MIN`.
Geräteverlust und Panik im Export-Thread enden als Fehler des Bildes (`ERR_THREAD_PANIC`, Text
„Export-Thread abgestürzt“), nicht als Absturz der App.

### Panik in Hilfsthreads

`lumen-io` fängt Paniken mit `catch_unwind`. Dateidialoge laufen ebenfalls in `catch_unwind`.

### Dekodierfehler

Fehler von `lumen-raw` werden auf feste deutsche Texte abgebildet, z. B. `RawError::OutOfMemory` auf
`ERR_OUT_OF_MEMORY`. Nikon HE/HE★ ergibt `UnsupportedCompression` mit festem Text.

## 8.3 Datensicherheit

**Originale werden nie geschrieben** (Anti-Ziel der Hauptspec). Alle anderen Schreibwege folgen
diesen Regeln:

| Bereich | Regel |
|---|---|
| Begleitdatei `.lumen` | Temp-Datei, dann `rename`. Ordner nicht beschreibbar → still in den Ausweichordner. Neuere Version oder unlesbar → nie überschreiben. Defekt → vorher `.bak`. Konflikt: vor dem Umbenennen wird der aktuelle mit dem erwarteten Stand verglichen. Autosave entprellt 1 200 ms, sofort bei Bildwechsel, Fokusverlust und Beenden, nie beim bloßen Öffnen |
| Ausweichdatei | Eine Ausweichdatei mit fremdem `image.path` wird nie angewandt oder gelöscht |
| Unbekannter Union-Tag | Unbekannter `masks[].type` = neuere Version: Datei bleibt unberührt, kein `.bak` |
| Katalog-Edits | Edits tragen eine Revision. `upsert_edit` liefert `EditStored` oder `EditConflict`; bei Konflikt gewinnt der Katalog, der eigene Stand wird ein Undo-Schritt |
| Batch-Apply | Alles oder nichts in `BEGIN IMMEDIATE`. Rückgängig per Toast (8 s) oder Menü, gültig bis zur nächsten Edit-Revision |
| Veraltete Begleitdatei | `SidecarObsolete`: die App löscht nur bei gleicher SHA-256 |
| Katalog-Schema | Nie von einer älteren Version migriert, nie ohne Sicherung |
| Speicherkarte | Nie etwas auf die Karte schreiben, auch keine `.lumen`/`.xmp` (A47). Fester Exportordner auf einer erkannten Karte wird abgelehnt (E15) |
| Kamera-Import | Kopie mit SHA-256 im selben Durchgang: Temp-Name, `fsync`, `rename`, Verzeichnis-`fsync`. Nie unvollständig unter dem Endnamen |
| XMP | Nur `xmp:Rating`/`xmp:Label` nach `<base>.xmp`, nie bei unerwarteter Struktur. Einschalten schreibt nichts rückwirkend |
| Export | Temp `.<stamm>.<hex>.lumen-tmp`, `RENAME_NOREPLACE`, Rückfall harter Link, dann Platzhalter + `rename` (E20). Nie überschreiben, Kollision `-2`, `-3`. Fehlender fester Zielordner wird nie angelegt (E19) |
| „Entfernen“ | Nimmt nur aus dem Katalog, löscht keine Datei (O2 = a) |
| Beenden | Verlauf abschließen, offene Aufträge an `lumen-io`, höchstens 3 000 ms warten; scheitert ein Auftrag, fragt ein Dialog. `on_exit` schreibt als letztes Netz synchron |

Eigene Schreibvorgänge erkennt der Katalog über `own_writes`, damit der Watcher sie nicht als
fremde Änderung meldet. Unter Windows liefert `canonicalize` `\\?\C:\…`; Pfadvergleiche laufen
deshalb über `own_writes::same_key`.

## 8.4 GPU-Speicher und -Planung

### GpuScheduler (`lumen-gpu/src/sched.rs`)

Der interaktive Pfad (Editor, Lupe) reicht seine Command-Buffer direkt auf dem UI-Thread ein.
Hintergrundarbeit (Vorschaubilder, Export-Kacheln, später Plugins) geht nur über
`submit_background`:

| Regel | Wert |
|---|---|
| Vorhergesagte Zeit je Submit | höchstens `MAX_BG_SUBMIT_MS` = 4 ms |
| Gleichzeitig in Arbeit | höchstens ein Submit |
| Pause nach interaktiver Änderung | `PAUSE_AFTER_INTERACTION_MS` = 250 ms |
| Budget | `min(4, 16,7 − interaktiv_p95 − 2)` ms |
| Vordergrund-Decode | keine Hintergrundarbeit, solange der Editor ein Bild dekodiert |
| Zu teure Aufträge | Ablehnung mit `ERR_TOO_EXPENSIVE` |

Gewartet wird nur auf dem Hintergrund-Thread, nie auf dem UI-Thread. Den Abschluss treibt
`device.poll` dort selbst.

### GPU-Caches

- Entrauschen, Detail-Cache und Masken-Wirkung sind Vorpässe mit eigenem Cache (`lru.rs`,
  je 2 Einträge: Proxy und ein Ziehbild). Sie laufen nur bei Cache-Fehlschlag.
- Schlüssel Entrauschen: `SourceTexture::id` + Größe + Regler + `sigma`. Schlüssel Detail: Eingang
  + Größe. Schlüssel Masken-Wirkung: Zielgröße + gepackte Masken + UV-Matrix.
- `invalidate_caches()` leert alle nach OOM oder Geräteverlust.
- Vorschaubild-Texturen (`catalog_bridge/textures.rs`): LRU über Bytes, Grundbudget `TEX_BUDGET`
  192 MiB, angehoben auf 3 × sichtbar bis `TEX_BUDGET_MAX` 384 MiB. Höchstens 8 Vorlauf-Uploads je
  Frame; sichtbare Kacheln zuerst und ohne Grenze.
- Die Lupe gibt die GPU-Mittel der ruhenden Editor-Sitzung beim Öffnen frei und baut sie beim
  Zurückwechseln aus dem CPU-Proxy neu auf.

## 8.5 CPU-Speicher und -Planung

- **CPU-Budget** (`lumen_core::sched::CpuBudget`): Hintergrund-Pool = max(1, min(4, physisch − 2)),
  Hash-Job = min(2, Hintergrund-Pool). Bei Interaktion schrumpfen beide auf 1. Die Kernzahlen
  ermittelt die App und reicht sie hinein.
- **Allokator** (`lumen_raw::alloc`): App und `lumen-bench` nutzen den System-Allokator mit
  derselben Konfiguration. `configure()` setzt die glibc-mmap-Schwelle fest auf 16 MiB (nur glibc).
  `trim()` (`malloc_trim(0)`) läuft am Ende jedes vollen Decodes (`DecoderRegistry::decode`, auf
  dem dekodierenden Thread) und nach dem Schließen von Lupe/Vergleich auf dem Kurzläufer
  `lumen-trim`, nie auf dem UI-Thread. Grund: Die dynamische Schwelle hielt
  1–32-MB-Puffer in den Arenen der Threads resident.
- **Speicherbudget Lupe** (Spec N7): CPU-Spitze ≈ 850 MB inkl. Editor-Sitzung. Gemessen mit
  `LUMEN_DIAG=loupe` und ruhender Editor-Sitzung: `cpu_peak_mb` 738 MB. Die Editor-Sitzung gibt
  `Full` ab, solange Lupe oder Vergleich offen sind.
- **Lesen großer Dateien**: `RawSource` nutzt mmap nur für Kopf und eingebettete Vorschau; der
  Decode läuft auf einer Kopie (`read_all()`), damit eine gezogene SD-Karte kein SIGBUS auslöst.
  Obergrenze `MAX_SOURCE_BYTES` = 4 GiB.
- Speicher-Tests mit zählendem Allokator als eigenes Testbinary
  (`lumen-raw/tests/ganz_lesen_speicher.rs`, `lumen-gpu/tests/denoise_speicher.rs`).

## 8.6 Barrierefreiheit

- Grundlage ist AccessKit über egui.
- **Test-IDs = exakte Web-`data-testid`-Namen**, gesetzt als AccessKit `author_id` (`ui/ids.rs`).
  IDs ohne Web-Gegenstück bekommen neue Namen im selben Stil. `tests/ui_ids.rs` prüft
  Vollständigkeit.
- **Ansagen** laufen über unsichtbare Live-Regionen: `editor-announce` im Editor,
  `library-announce` in der Bibliothek (z. B. Bewertung, Markierung, Lupe).
- Tab-Reihenfolge im Editor: Viewport → Overlay-Griffe → Seitenleiste.
- Einzeltasten lassen sich abschalten (WCAG 2.1.4, `shortcut_gate.rs`).

## 8.7 Texte und Sprache

- Alle sichtbaren Texte stehen als Konstanten in `app/lumen/src/strings.rs`, deutsch mit echten
  Umlauten und typografischen Zeichen.
- Der Test `ui_texte_nur_in_strings` (`tests/strings_only.rs`) findet Texte außerhalb von
  `strings.rs` und `ui/ids.rs`. Der Test `alle_ui_texte_haben_glyphen` prüft jedes Zeichen gegen
  die eingebetteten Schriften.
- Reglernamen kommen aus `lumen_core::adjustments`, Tastenbeschriftungen aus
  `lumen_core::editor::keys`. Texte mit Platzhalter liegen als `*_PREFIX`/`*_SUFFIX` vor.
- Schriften (Noto) sind eingebettet, ohne `default_fonts`. kittest-Harnesses brauchen deshalb
  `lumen::setup_context`.

## 8.8 Tastatur

- **Einzige Quelle** der eingebauten Belegungen ist `lumen_core::editor::keys::BINDINGS`; daraus
  entsteht auch der Hilfedialog.
- `keymap.rs` bildet Taste → Befehls-ID ab, mit Konfliktschicht. Bindungen gelten je Fläche
  (`ScopeSet`: Global, Editor, Bibliothek, Lupe, Vergleich).
- **Einzeltasten der Bibliothek** sind gesperrt bei abgeschalteten Einzeltasten, fokussierter
  Texteingabe, offenem Popup oder Dialog (`lumen_core::library::shortcut_gate`, Port von
  `isShortcutBlocked`). Lupe und Vergleich sperren nicht, dort gelten eigene Einzeltasten.
- `Enter` in der Bibliothek öffnet seit N7 immer die Lupe (Ruling 1).
- Strg+E öffnet den Export-Dialog (`builtin.file.export`), `P` im Editor den Preset-Dialog.

## 8.9 Teststrategie

```mermaid
flowchart TB
    TS["TS-Code (Web)<br/>= Orakel"] -- "pnpm vectors" --> VEC["Referenzvektoren<br/>lumen-core/tests/fixtures"]
    WEBGL["WebGL-Renderer"] -- "pnpm golden" --> GOLD["Goldens<br/>tests-fixtures/goldens"]
    VEC --> CORE["lumen-core-Tests"]
    GOLD --> GPU["lumen-gpu goldens.rs<br/>max 2/255"]
    KIT["egui_kittest<br/>gegen Fake-Katalog"] --> APPT["App-Tests"]
    BENCH["lumen-bench --gate"] --> GATES["Leistungs-Gates"]
    SELF["--selftest / --selftest-catalog"] --> WIN["Windows-VM (WARP)"]
```

| Ebene | Verfahren |
|---|---|
| Logik | Der TS-Code ist das Orakel. `frontend/scripts/vectors/<modul>.ts` schreibt JSON nach `desktop/crates/lumen-core/tests/fixtures/`. `LUMEN_VECTORS_CHECK=1 pnpm vectors` scheitert bei Drift (Toleranz 1e-14 relativ). Fixture-Budget 2 MiB als Test |
| Look | Goldens aus dem WebGL-Renderer (Playwright/SwiftShader). Toleranz max 2/255, ΔE-Modus `mean` als Gate. Zeile N5: „geprueft 76, ersetzt 2, Stufe fehlt 0, PNG fehlt 0“. Entrauschen hat eigene Desktop-Sicht-Goldens |
| Shader-Konstanten | Codegen aus `lumen-core`, Test `wgsl_codegen.rs`, PV1-Block als insta-Snapshot |
| Kachel-Export | Parität Kachel gegen ganzes Bild: Anteil Werte > 1/255 ≤ 0,01 %, auf Software-Adaptern 0,1 % |
| UI | `egui_kittest` mit Test-IDs = Web-`data-testid`; Bibliothek gegen den Fake-Katalog, echte Integration in `tests/library_catalog.rs` |
| Server-Vertrag | Batch-Vektoren: 12 Endpoint-Fälle gegen `lumen-catalog/tests/fixtures/batch_vectors.json` |
| Leistung | `lumen-bench --gate testbox\|reference`, `catalog`, `catalog-batch`. Grenzen siehe [Qualitätsanforderungen](10-qualitaetsanforderungen.md). `--retry-red-frames` misst ein rotes GPU-Frame-Gate einmal neu |
| Fixtures | Decode-/Golden-Tests SKIPpen ohne Korpus; `ci.sh` setzt `LUMEN_REQUIRE_FIXTURES=1`, dann sind fehlender Korpus und fehlende Golden-PNGs ein Fehler (FAIL statt SKIP). Adapterabhängige SKIPs wie `regler_null` bleiben gezählte SKIPs. Jeder Korpus-Test prüft die exakte Anzahl geprüfter Dateien |
| Volles Dateisystem | `desktop/scripts/n6-loopfs.sh` legt ein kleines ext4-Loop-Dateisystem an (nur testbox) |
| Windows | Cross-Build, dann Testbinaries, `lumen --selftest` und `--selftest-catalog` in der VM auf DX12-WARP. `install.bat` scheitert bei Binary mit 0 Tests, fehlendem Golden oder abweichender `windows-skips.expected` |

GPU-Tests teilen ein Gerät (`gpu_fuer_test()`, OnceLock): mehrere `Gpu::headless()` parallel
ließen Mesa anv sporadisch abstürzen.

## 8.10 Protokollierung und Diagnose

- **Keine Logdatei.** Fehler und Warnungen gehen auf stderr, z. B. ein GPU-OOM ohne Fehlerbereich,
  ein Software-Rasterer als Adapter oder `CONFIGURE_FAILED`, wenn `alloc::configure()` scheitert.
  Ohne Adapter folgen Meldung und Exit-Code 1 (`device.rs`).
- **Messläufe** über `LUMEN_DIAG` (`diag.rs`): Modus `frames` (Editor-Frames), `library` (mit
  `LUMEN_DIAG_PHASE`, ohne Fenster) und `loupe` (mit `LUMEN_DIAG_DIR`). Alle schreiben
  `lumen-diag.json` ins aktuelle Verzeichnis; `lumen-bench` wertet sie für die Gates aus.
- **Selbsttests**: `lumen --selftest PFAD` schreibt `selftest.json`, `lumen --selftest-catalog
  ORDNER` schreibt `catalog-selftest.json`, beide im aktuellen Ordner (`main.rs`). Sie laufen vor
  allem in der Windows-VM.
- **Testhaken** heißen `__*` (z. B. `Catalog::__with_card_roots`, `LumenApp::__library_mut`) und
  sind nur für Tests und Bench gedacht.

## 8.11 Persistenz

- **Katalog**: `catalog.sqlite`, Schema-Version `KNOWN_VERSION` 2 über `PRAGMA user_version`,
  `application_id` 0x4C554D4E. Vor jeder Migration entsteht eine Sicherung unter `backups/`; nie
  wird von einer älteren Version migriert. Details in der
  [Verteilungssicht](07-verteilungssicht.md#72-ordner-und-dateien-auf-dem-nutzerrechner).
- **Begleitdatei**: `.lumen` mit `lumenSidecar: 1`, Schema `schemas/lumen-sidecar.schema.json`.
  Neuere Version oder unbekannter Union-Tag: Datei bleibt unberührt (siehe 8.3).
- **Einstellungen**: `settings.toml` im Konfigordner, geschrieben auf `lumen-settings`.

## 8.12 Plugin-System (Stand)

Spec: [Plugin-System](../../superpowers/specs/2026-11-28-plugin-system-design.md). Bis N10 gibt es
keinen Plugin-Host, nur Nähte. Der Host kommt nach der Parität (N11).

| Vorhanden | Inhalt |
|---|---|
| `lumen-plugin-manifest` | Manifest-Typen, Schema `schemas/lumen-plugin.schema.json` |
| `lumen-plugin-api` | Rust-Traits und WIT (`wit/since_v0.1.0/lumen-plugin.wit`). Sync-Tests lesen Codeblöcke direkt aus der Spec |
| Nähte in der App | `CommandBus` mit `builtin.*`-IDs, Seitenleiste aus `PanelDesc`, Keymap mit Konfliktschicht, `AppEvent`-Kanal, `GpuScheduler` als Tor für Hintergrund-Submits |

Geplant ist eine Sandbox aus WASM-Komponenten (wasmtime, WIT, `wasm32-wasip2`) mit gewährten Rechten.

## 8.13 Lizenzen

| Teil | Lizenz |
|---|---|
| Workspace | `AGPL-3.0-or-later WITH AdditionRef-Lumen-Plugin-Exception` |
| `libraw-sys` (LibRaw) | `LGPL-2.1-only` (Entscheidung Manuel 2026-11-27; CDDL ist GPL-inkompatibel). Statisch gelinkt |
| Plugin-Crates | `MIT OR Apache-2.0` |

`make -C desktop deny` (cargo-deny) prüft Lizenzen und Bans in jedem `make ci`. Erlaubt sind
zusätzlich MIT, Apache-2.0, BSD-2/3-Clause, ISC, Unicode-3.0 und Zlib. Enge Ausnahmen in
`desktop/deny.toml`: `notify` (CC0-1.0) und `xxhash-rust` (BSL-1.0); `windows-sys@0.60.2` als
`[[bans.skip]]`. Code aus darktable, RawTherapee und RapidRAW wird nicht übernommen, nur Ideen und
veröffentlichte Algorithmen. Die Crate `dirs` wird gemieden, weil `option-ext` MPL-2.0 ist.
