# Lumen Desktop · N3 Editor-UI

Stand: 2026-11-30 · Branch `feat/desktop-n3` · Meilenstein N3 aus
`docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (im Folgenden
„Desktop-Spec“). Grundlage: N1 (`lumen-core`) und N2 (`lumen-raw`, `lumen-gpu`)
sind fertig, Plan und Ledger unter
`docs/superpowers/plans/2026-11-29-n2-raw-gpu.md` und `...-n2-ledger.md`.
Weitere Quellen: Plugin-Spec `2026-11-28-plugin-system-design.md`
(„Plugin-Spec“), Spike-Ergebnis `2026-11-27-n0-spike-results.md`, die
Web-Editor-Quellen unter `frontend/src/editor/` und `frontend/src/pages/Editor.tsx`
sowie die Recherche „Amateur-Schmerzpunkte“ vom 2026-11-30.

Diese Spec soll reichen, um N3 ohne Rückfrage bei Manuel zu planen und zu bauen.
Wo der Web-Editor das Verhalten festlegt, ist er das Orakel. Zeilenangaben
beziehen sich auf den Stand von `feat/desktop-n3` (`e281f10`).

## Intent und Warum

Nach N2 kann Lumen ein RAW dekodieren und auf der GPU entwickeln, aber niemand
kann es bedienen. N3 baut die erste echte Desktop-App: ein Bild öffnen, mit den
Grundreglern, HSL und Tonkurve bearbeiten, mit Bypass und Vergleichs-Split
prüfen, Schritte rückgängig machen. Die Bearbeitung bleibt erhalten, ohne dass
jemand „Speichern“ drückt.

Das ist der Schritt, an dem sich das Produktversprechen zeigt: **Geschwindigkeit
und Stabilität vor Funktionsumfang.** Die Recherche zeigt, dass Amateure an
trägen Reglern, überladenen Seitenleisten (darktable) und unklaren Fehlern
scheitern, nicht an fehlenden Spezialwerkzeugen. N3 liefert deshalb wenige
Werkzeuge, die sich sofort anfühlen, in einer aufgeräumten Seitenleiste mit
vertrauter Lightroom-Logik.

Ein Katalog kommt erst mit N6. Bis dahin muss die App trotzdem echte Arbeit
tragen: Ordner durchblättern, Bearbeitungen behalten. Deshalb führt N3 die
Begleitdatei `.lumen` neben dem Foto ein. Sie ist offen dokumentiert und so
gebaut, dass N6 sie wiederfinden und übernehmen kann.

## Ziele

1. **Neue App-Crate `desktop/app/lumen`** (eframe 0.37, wgpu 30.0.2), Mitglied
   im Workspace, `make -C desktop ci` grün (fmt, clippy `-D warnings`, test, deny).
2. **Editor-Zustand als reine Logik** in `lumen-core` (`lumen_core::editor`):
   alle in N3 genutzten Aktionen aus `store.ts` mit exakt gleicher Semantik,
   Undo mit 250-ms-Bündelung über den vorhandenen `History<S>`, gegen den
   echten TS-Store per Vektoren geprüft.
3. **Layout wie im Web-Editor:** Bild in der Mitte (GPU, Zoom/Schwenk,
   ziehbarer Vergleichs-Split), rechte Seitenleiste (Histogramm, Sektionen
   Licht, Farbe, Farben (HSL), Tonkurve), Werkzeugleiste unten (Bypass,
   Vergleich, Auto-Ton, Auto-WB, Pipette, Zoom, Undo/Redo, Hilfe).
4. **Tonkurve als GPU-Stufe 7c**, Golden `curve-s` grün (56 statt 54 Vergleiche).
5. **Öffnen** per Dateidialog, Drag & Drop und Kommandozeile; **Blättern** mit
   ←/→ durch die übrigen Bilder im selben Ordner.
6. **Autosave in die Begleitdatei** `<datei>.lumen` (entprellt, sofort bei
   Bildwechsel, Fokusverlust und Beenden), Ausweichordner bei schreibgeschützten
   Ordnern, nie fremde `.xmp`-Namen (gelockert fuer `xmp:Rating`/`xmp:Label`, siehe N6-Spec Abschnitt XMP).
7. **Drag-Proxy:** kleinerer Proxy, solange ein Regler gezogen wird, scharf
   beim Loslassen.
8. **F9 verifiziert:** GPU-Zeitstempel und `core_p95` im laufenden
   eframe-Fenster auf CachyTop (Radeon 680M, echte KDE-Sitzung, Bildschirm an)
   mit `LUMEN_DIAG=frames` gemessen und im Ledger notiert (Manuel, 2026-11-30).
   testbox bleibt headless; die harte Grenze `core_p95` < 8 ms auf der UHD 630
   erzwingt dort weiter `lumen-bench` in `ci.sh`, jetzt mit Tonkurve im
   Frame-Set.
9. **Tastenkürzel** aus `useKeyboardShortcuts.ts` mit Sperrlogik und
   Esc-Reihenfolge, plus Blättern.
10. **Klare Meldung für Nikon HE/HE★:** eingebettete Vorschau sichtbar, nicht
    bearbeitbar, fester Text aus `lumen-raw`.
11. **Barrierefreiheit** über AccessKit; die AccessKit-`author_id`s tragen
    exakt die Namen der Web-`data-testid`s und sind die stabilen Test-IDs.
12. **Nahtstellen für Plugins**, die die Plugin-Spec N3 zuweist (Befehlsbus,
    Menüleiste mit leerem „Plugins“-Menü, Seitenleiste aus `PanelDesc`,
    Tastenbelegungs-Schicht).
13. **F8 umgesetzt:** Reference-Gate „bearbeitbar“ auf 1 250 ms angehoben,
    Warnziel 500 ms als eigener Wert je Profil (siehe Rahmenbedingungen),
    testbox bleibt 2 000 ms.

## Nicht-Ziele (N3)

- Crop, Begradigen, Auto-Straighten, Linse/TCA/Vignette, Masken (N4).
- Schärfen, Rauschminderung, lokaler Kontrast (Klarheit), Lichterrettung (N5).
- Bibliothek, Katalog, Import, Vorschaubild-Cache, Bewertungen/Labels,
  XMP (N6).
- Lupe, 1:1-Zoom auf Quellauflösung, Vorab-Dekodieren der Nachbarbilder,
  lokale Presets, YAML, Batch-Apply (N7).
- Export (N8). Marketplace, Konto, Feedback, Update-Check (N9).
- Onboarding-Tour, Paketierung (N10).
- Preset-Vorschlag-Banner (`suggest_preset`): Er braucht Presets, die erst mit
  N7 lokal existieren. Das Modul bleibt ungenutzt.
- Mobile Unterseite, Verwerfen-Dialog des Web-Editors (`Editor.tsx:1248-1298`,
  `:1669-1703`): Autosave macht ihn überflüssig.
- Eingabefelder für Zahlenwerte (gibt es im Web auch nicht), Zwischenablage.
- Einzelinstanz-Sperre (zweite Lumen-Instanz). Konflikte fängt die
  Begleitdatei ab (siehe dort).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es läuft)

- Ein Regler ruckelt unter Linux, oder ein Frame wartet auf Dekodieren,
  Dateisystem, Hashing oder Readback.
- Ein Bild sieht in der App anders aus als das Golden derselben Einstellung.
- Die App schreibt in ein Original, legt `DSC_0001.xmp` oder `DSC_0001.NEF.xmp`
  an oder überschreibt eine Datei, die sie nicht selbst angelegt hat (gelockert fuer `xmp:Rating`/`xmp:Label`, siehe N6-Spec Abschnitt XMP).
- Eine Bearbeitung geht verloren, weil die App beendet, das Bild gewechselt
  oder der Ordner schreibgeschützt war, ohne dass der Nutzer es erfährt.
- Die Begleitdatei wird beim bloßen Öffnen eines Bildes geschrieben.
- Die Seitenleiste wird zur Modul-Halde: keine ausgegrauten Platzhalter für
  N4/N5, keine doppelten Werkzeuge für dieselbe Aufgabe.
- Hintergrundarbeit hängt an `ui()` und bleibt bei ausgeschaltetem Bildschirm
  (KWin/DPMS) stehen.
- Ein HE-NEF zeigt einen kryptischen Fehler oder gar nichts.

## Rahmenbedingungen

- **Versionen exakt gepinnt** (`=x.y.z`) in `[workspace.dependencies]`:
  `eframe = "=0.37.0"` (`default-features = false`, Features `wgpu`,
  `wayland`, `x11`, `accesskit`; **ohne** `default_fonts`, `clipboard`,
  `persistence`, `links`, `system_fonts`), `egui = "=0.37.0"`,
  `egui-wgpu = "=0.37.0"`, `rfd = "=0.17.2"` (Standard-Features `xdg-portal`,
  `wayland`; nie `gtk3`), nur unter Windows `windows-sys = "=0.61.2"` (die
  Version, die der Lock schon führt; Features `Win32_UI_Shell`,
  `Win32_System_Com`, `Win32_Foundation`) für den Datenordner,
  `winit = "=0.30.13"` direkt nur für das Feature
  `wayland-csd-adwaita-notitle` (siehe Layout, Fenster unter GNOME), Test:
  `egui_kittest = "=0.37.0"` (MIT OR Apache-2.0, auf crates.io vorhanden,
  **mit** Feature `eframe`, das `Harness::new_eframe` braucht, ohne
  `wgpu`/`snapshot`). **Kein `dirs`** (Manuel, 2026-11-30): `dirs-sys 0.5.0`
  zieht `option-ext 0.2.0` (MPL-2.0) unbedingt mit; Ersatz siehe „Daten- und
  Konfigordner“.
  Vorhanden und weiter genutzt: `wgpu =30.0.2`, `serde`, `serde_json`
  (`float_roundtrip`), `sha2 =0.11.2`, `toml =1.2.3`, `schemars`, `insta`.
  eframe und wgpu werden nur gemeinsam angehoben (egui-wgpu 0.37.0 hängt an
  wgpu 30.0.2). Rust 1.100.0 über `rust-toolchain.toml`.
- **Lizenzen (`make deny`):** Ohne `default_fonts` fällt `epaint_default_fonts`
  (OFL-1.1 AND Ubuntu-font-1.0) weg, die Allow-Liste bleibt unverändert. Neue
  Abhängigkeiten dürfen nur Lizenzen der heutigen Liste haben. Bringt eine
  nötige Crate eine andere permissive Lizenz mit (z. B. `BSL-1.0`, `CC0-1.0`),
  darf der Builder sie aufnehmen und trägt das im Ledger ein. Copyleft-Lizenzen
  außer LibRaw (LGPL-2.1) kommen nicht hinein. Die eingebetteten Schriften
  (OFL-1.1) sind keine Crates; ihr Lizenztext liegt neben den Dateien und wird
  mit ausgeliefert. Sobald die Crate steht, prüft der Builder mit `cargo deny`
  ausdrücklich: (1) Ohne eframe-Feature `clipboard` sollten `arboard` und damit
  `clipboard-win`/`error-code` (BSL-1.0, im Spike-Lock) fehlen; tauchen sie
  doch auf, kommt `BSL-1.0` nach der Regel oben auf die Liste (Ledger).
  (2) `kittest 0.5.0` (über `egui_kittest`) liegt noch nicht im lokalen
  Registry; Lizenz und `author_id`-Suche sind damit ungeprüft, der Rückfall
  unter Barrierefreiheit bleibt. (3) `sctk-adwaita` (über
  `wayland-csd-adwaita-notitle`).
- **Leistung** (Desktop-Spec, Leistungsziele, Ruling 8 und 12):
  - Slider bis neues Bild auf dem Schirm ≤ 1 Frame bei 60 Hz; **GPU-Zeit
    `core_p95` < 8 ms auf dem Proxy auf jeder unterstützten GPU**, also auch auf
    der UHD 630 (testbox, heute 7,4 ms) **mit aktiver Tonkurve**. Die Stufe 7c
    darf die 8 ms nicht reißen; sonst wird der Shader schneller, die Grenze
    bleibt. Durchgesetzt wird das von `lumen-bench` in `ci.sh` (tb-ci): Das
    Frame-Set (`FRAME_ADJUSTMENTS`, `tools/bench/src/measure.rs:34`) bekommt
    die Kurve aus `curve-s` dazu (Manuel, 2026-11-30). Reißt das auf der
    UHD 630 die 8 ms, ist es ein Fehler, der in N3 behoben wird; die Grenze
    wird nicht gelockert.
  - `core_p95` misst immer den vollen Proxy. Drag-Proxy-Frames laufen in einem
    eigenen Messfenster (`drag_p95`, nur Diagnose) und zählen nicht gegen die
    Grenze; sie machen das Ziehen auf schwachen GPUs nur leichter.
  - UI-CPU je Frame (`logic()` + `ui()`, ohne Render-Submit) ≤ 2 ms auf der
    Referenz, Ziel ~1 ms (Spike-Wert).
  - Eingebettete Vorschau im Fenster < 150 ms nach Öffnen (Gate-Wert plus
    höchstens ein Frame); gilt nur für RAW mit eingebetteter Vorschau
    (JPEG/PNG/TIFF haben keine Vorschau-Stufe).
  - Bearbeitbar: siehe F8.
- **F8 angenommen (Manuel, 2026-11-30):** Die bearbeitbare Stufe braucht auf
  der Referenz (680M) etwa 1,15 s. Das ist eine bekannte v1-Einschränkung. Das
  Reference-Gate setzt `editable_ms` von 1 000 auf **1 250 ms**
  (`tools/bench/src/gate.rs`, `GateProfile::Reference`; Abstand zum
  gemessenen Schlechtwert 1,18 s). Das Warnziel wird **entkoppelt** (Manuel,
  2026-11-30): Heute rechnet `editable_target_ms()` `editable_ms / 2`
  (`gate.rs:114-115`), mit 1 250 ms wären das 625 ms. Neu trägt jedes Profil
  ein eigenes Feld `editable_target_ms`: Reference **500 ms** („Ziel < 0,5 s“
  bleibt Warnung), testbox 1 000 ms (wie heute aus 2 000 / 2). testbox bleibt
  bei 2 000 ms Grenze. Alle anderen Gate-Werte bleiben. Der Nachtrag in der
  Desktop-Spec steht schon (`2026-11-27-desktop-native-rust-design.md`,
  „Nachtrag N3“ unter den Leistungszielen).
- **Plattformen:** Linux x86_64 (Wayland und X11, CachyOS/KDE ist Hauptsystem),
  Windows 10/11 x86_64. Tests über `tb-run`, CI über `tb-ci`, Windows über
  `tb-win` (DX12-WARP, nur Funktion).
- **Sprache:** UI-Texte deutsch mit echten Umlauten und typografischen
  Zeichen („…“, –, …); Code-Kommentare deutsch ohne Umlaute; Testnamen deutsch
  ohne Umlaute.
- **TDD**, Clean Code, ein Modul je Verantwortung.
- **Datendateien** bleiben per `include_str!` an ihrem heutigen Ort
  (`backend/schemas/…`, `infra/lensfun/…`) bis N9.

## Ansätze

| Ansatz | Kurz | Stärke | Schwäche |
|---|---|---|---|
| **A · neue Crate `app/lumen`** | eframe-App neu aufsetzen, Spike nur als Fundgrube | saubere Threads (`logic()` statt `ui()`), Workspace-Mitglied, Workspace-Lizenz, clippy/deny von Anfang an | Spike-Code wird nicht direkt weiterverwendet |
| B · Spike `ui-proto` ausbauen | Prototyp wachsen lassen | schnellster erster Bildschirm | Arbeit hängt an `ui()`, Textur-Leck (`editor.rs:133`), eigener Workspace, eigene Lizenzangabe, Wegwerf-Struktur |
| C · anderes Toolkit (iced, Slint, gtk4-rs) | UI neu bewerten | — | N0 hat egui bestätigt; iced instabil, Slint Lizenz/DSL, GTK linkt LGPL-Stack und bringt eigene Renderpfade |

**Gewählt: A (Manuel).** Der Spike bleibt als Referenz für egui-0.37-API,
native Textur, Fonts und AccessKit-Prüfung (`spikes/ui-proto/src/bench.rs`)
und wird nicht Teil von `make ci`.

## Architektur

### Crates und Module

```
desktop/
  app/lumen/                    neu, bin "lumen", license.workspace = true
    src/main.rs                 CLI, eframe-Start, Geräte-Setup, Neustart nach Device-Lost
    src/app.rs                  LumenApp: eframe::App (logic/ui), Besitz aller Teile
    src/session.rs              Bildsitzung: Generation, Stufen-Zustand, Fingerabdruck-Abgleich, Ordnerposition
    src/loader.rs               Öffnen: Aufbereitungs-Thread, Upload, Drag-Proxy, Neuaufbau
    src/render.rs               GPU: Developer, Ausgabetexturen, Timer, Histogramm, Readback
    src/folder.rs               Ordnerliste, Sortierung, Dateitypen
    src/autosave.rs             Entprellung, Baseline, Schreib-Warteschlange (nutzt lumen-sidecar)
    src/commands.rs             Befehlsbus, builtin.*-IDs, Dispatch
    src/keymap.rs               Tastenbelegung -> Befehls-ID, Konfliktschicht
    src/ui/{viewport,sidebar,toolbar,banners,menubar,help,slider,curve,histogram,compare}.rs
    src/ui/panels.rs            DeclarativePanel-Renderer fuer PanelDesc
    src/strings.rs              alle UI-Texte (deutsch, Umlaute)
    src/fonts.rs                eingebettete Schriften
    src/settings.rs             settings.toml (Sektionen, Einzeltasten, letzter Ordner)
    src/diag.rs                 LUMEN_DIAG: Zeitstempel/F9, Selbsttest
    assets/fonts/               Noto Sans (Regular, SemiBold), Noto Sans Mono, Noto Sans Symbols 2, OFL.txt
    tests/                      kittest-Szenarien, Render-Pfad, Begleitdatei-Integration
  crates/lumen-sidecar/         neu: Format, Lesen, atomar Schreiben, Ausweichordner, app_dirs (I/O, kein UI)
  crates/lumen-core/src/editor/ neu: state.rs, actions.rs, view.rs, slider_keys.rs, curve_keys.rs, keys.rs
  crates/lumen-plugin-api/      + Rust-Typen PanelDesc, Node, Widget (Plugin-Spec PS:2262)
  crates/lumen-raw/             + Weckruf, Ende-Signal und Fingerabdruck für open_staged
  crates/lumen-gpu/             + Stufe 7c, Bypass-Flag, asynchroner Readback
```

- `Cargo.toml`: `members = ["crates/*", "tools/*", "app/*"]`.
- **`lumen-sidecar`** ist eine eigene Crate, weil N6 (`lumen-catalog`) dasselbe
  Format lesen und schreiben muss, ohne von der App abzuhängen.
- **Reine Logik gehört nach `lumen-core`**, alles mit Zeit-, Datei- oder
  GPU-Bezug in die App. Zeit kommt als `Millis` von außen (wie `history.rs`).

### lumen-core: `editor`-Modul

- `state.rs`: `EditorState` und `HistorySnapshot`.
- `actions.rs`: die Store-Aktionen als `impl EditorState` (Semantik unten).
- `view.rs`: Zoom/Schwenk-Mathematik (Mausrad mit Anker, Tastenzoom,
  Schwenk-Schritt, Grenzen), Abbildung Bildschirm ↔ Bild-UV,
  Split-Position.
- `slider_keys.rs`: Tastenschritte des Reglers (Slider.tsx:80-118) und
  Zeiger-Abbildung (`:40-69`).
- `curve_keys.rs`: Tastenschritte der Kurvenpunkte (ToneCurvePanel.tsx:110-148),
  `largest_gap_midpoint` (`:36-51`).
- `keys.rs`: `editor_key_action(event, KeyContext) -> Option<CommandId>` mit
  der vollständigen Sperrlogik (siehe Tastenbelegung).

### Threads und Frame-Schleife

| Thread | Aufgabe | Weckt die UI |
|---|---|---|
| UI (eframe-Hauptthread) | `logic()`: Kanäle leeren, History-`tick`, Render-Submit, `device.poll(Poll)`, Timer und Histogramm abholen, Autosave-Fristen, Neuaufbau anstoßen. `ui()`: nur zeichnen und Eingaben in Aktionen übersetzen | — |
| `lumen-open` (je Öffnen, aus `lumen-raw`) | Vorschau (JPEG → RGBA8, `staged.rs:51-58`, `:276-279`), voller Decode, `box_downscale`; Fingerabdruck über die `read_all()`-Kopie auf dem Hilfs-Thread `lumen-hash` | über Weckruf |
| `lumen-prepare` (einer, langlebig) | `SourceTexture::upload` des Proxys und des Drag-Proxys, Upload der schon dekodierten RGBA8-Vorschau, Proxy-Neuaufbau aus dem behaltenen Vollbild | `ctx.request_repaint()` |
| `lumen-io` (einer, langlebig) | Ordner auflisten, Begleitdatei lesen/schreiben (strikt der Reihe nach); die Bilddatei liest `lumen-io` nie | `ctx.request_repaint()` |
| Dateidialog (kurzlebig) | `rfd::FileDialog` synchron mit Elternfenster | `ctx.request_repaint()` |

Regeln:

- **Nichts hängt an `ui()`.** eframe ruft `logic()` bei jedem
  `request_repaint`, auch wenn KWin keine Frame-Callbacks schickt
  (`eframe-0.37.0/src/epi.rs:152-170`). `ui()` liest Zustand und erzeugt
  Aktionen; die Aktion ändert den `EditorState` sofort und setzt `dirty`.
  Gerendert wird im nächsten `logic()`. So ist das Bild höchstens einen Frame
  hinter dem Regler (Ziel ≤ 1 Frame).
- **Ohne Frame-Callbacks** (Bildschirm aus, Fenster verdeckt oder minimiert)
  ruft eframe `logic()` nur noch etwa alle 250 ms (`MISSED_REDRAW_TIMEOUT`,
  `eframe-0.37.0/src/native/run.rs:28-36`). „Sofort“ heißt dann „spätestens
  nach ~250 ms“ (Schreiben bei Fokusverlust, Worker-Ergebnisse abholen); das
  ist akzeptiert, Daten gehen dadurch nicht verloren. Messungen (F9,
  `LUMEN_DIAG`) laufen deshalb nur mit eingeschaltetem Bildschirm.
- **Alle GPU-Submits** des Entwicklers laufen auf dem UI-Thread mit genau einem
  `Developer` (der Uniform-Puffer ist nicht thread-sicher, Map desktop-crates
  §2). Uploads laufen auf `lumen-prepare` (`Gpu` ist `Send + Sync`,
  `queue.write_texture` ist von jedem Thread erlaubt).
- **Gerendert wird nur bei `dirty`**: Parameter geändert, Bypass gewechselt,
  Proxy getauscht, Drag begonnen/beendet, Vergleich eingeschaltet. Mehrere
  Änderungen in einem Frame ergeben einen Render.
- **Wecken:** Worker rufen `ctx.request_repaint()`; History- und
  Autosave-Fristen setzen `ctx.request_repaint_after(frist - jetzt)`.
- `History::tick(now)` läuft am Anfang jedes `logic()` und vor jeder Aktion.

### lumen-raw: Weckruf und Ende-Signal

`StagedOpen` kann heute „noch nichts“ nicht von „fertig“ unterscheiden, und
nichts weckt die UI (Ledger N2 `:261`). N3 erweitert die API (kleine Änderung,
eigene Tests in `lumen-raw`):

- `OpenOptions::notify: Option<Arc<dyn Fn() + Send + Sync>>` wird nach jedem
  gesendeten Ereignis und beim Ende des Workers aufgerufen (auch nach Panik:
  über den vorhandenen Drop-Wächter `EndeWaechter`, `staged.rs:100-106`, an den
  nur `notify` angehängt wird).
- `StagedOpen::poll() -> StagePoll` mit `StagePoll::{Event(StageEvent), Pending, Finished}`;
  `Finished` heißt: Kanal getrennt **und** Worker beendet. `try_next` bleibt.
- `StagedOpen::is_finished() -> bool` öffentlich (bisher nur
  `#[doc(hidden)] __worker_finished`).
- Endet der Worker ohne Endereignis (Panik), meldet die App
  „Interner Fehler beim Dekodieren.“ (`Failed`-Pfad).
- **Fingerabdruck (Manuel, 2026-11-30):** `OpenOptions::fingerprint: bool`.
  Gesetzt, rechnet der Worker SHA-256 über die Kopie aus `RawSource::read_all()`,
  die für den Decode ohnehin im Speicher liegt; die Bilddatei wird **kein
  zweites Mal** gelesen (keine I/O-Konkurrenz auf SD-Karte oder
  Netzlaufwerk). Entscheidung des Builders zur Verdrahtung: Die Kopie liegt
  als geteilter Puffer (`Arc<[u8]>`) vor, ein kurzlebiger Thread `lumen-hash`
  hasht sie parallel zum Decode. Ereignisse: `StageEvent::FileSize(u64)`
  sofort nach dem Lesen und `StageEvent::Fingerprint([u8; 32])`, sobald der
  Hash fertig ist (beide auch für Nicht-RAW-Quellen). `cancel()` bricht den
  Decode ab, lässt einen laufenden Hash aber zu Ende rechnen (Hash im Speicher:
  typisch < 100 ms), damit ein ausstehender Schreibauftrag ihn bekommt;
  `Finished` kommt erst, wenn auch `lumen-hash` beendet ist. `sha2 =0.11.2` ist
  schon Workspace-Abhängigkeit.

Endereignisse: `Failed`; `Full` bei `full: true` (`FileSize`/`Fingerprint`
sind keine Endereignisse und können vor oder nach `Editable` kommen). N3 öffnet mit **`full: true`**
und behält das Vollbild des aktuellen Bildes im Speicher (Z6III ≈ 146 MB),
weil der Proxy-Neuaufbau bei Größen- oder DPR-Wechsel daraus entsteht, ohne neu
zu dekodieren. Beim Bildwechsel wird es freigegeben.

### GPU-Anbindung

**Gerät (wie Spike, `spikes/ui-proto/src/main.rs:299-326`):**
`NativeOptions { renderer: Wgpu, dithering: false, .. }`,
`WgpuSetup::CreateNew` mit `device_descriptor`:
`required_features = adapter.features() & lumen_gpu::TIMER_FEATURES`,
`required_limits = adapter.limits()` (sonst 8192-px-Grenze). Present-Modus
`HIGH_THROUGHPUT`. Danach `Gpu::from_parts(device, queue, &adapter)` im
`CreationContext`. Der Device-Lost-Callback gehört `lumen-gpu`; zusätzlich
setzt die App `device.on_uncaptured_error(...)`, das den Fehler in einen
gemeinsamen Zustand schreibt statt zu paniken (Behandlung unter
Fehlerbehandlung). Die genaue wgpu-30-Signatur liest der Builder in der Quelle.

**Ausgabetexturen:** Je Bild genau zwei `Rgba8Unorm`-Ziele mit
`RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC`: `out_full` (Proxy-Größe) und
`out_drag` (Drag-Proxy-Größe), dazu `out_before` für den Vergleich (siehe dort).
Jedes Ziel hat eine feste egui-`TextureId`, die beim Bildwechsel per
`update_egui_texture_from_wgpu_texture` umgehängt wird (kein neues
`register_native_texture` je Bild, kein Leck wie im Spike). Die eingebettete
Vorschau läuft über dieselbe Anzeige (`Rgba8Unorm`-Textur, Werte sind schon
sRGB-kodiert).

**Anzeige:** Das Ziel hat Proxy-Auflösung; egui skaliert es in das
eingepasste Bildrechteck (lineare Filterung). Zoom > 1 vergrößert die
Proxy-Pixel (wie im Web, Desktop-Spec 1:1-Zoom kommt mit N7).

**Proxy-Größe und Neuaufbau (Ruling 7/F3):**
`proxy_long_edge(lange Kante des Viewports in logischen Pixeln, DPR)`, max. 2560.
Neuaufbau, wenn die benötigte Kante größer als die aktuelle wird oder unter
75 % der aktuellen fällt, und zwar 300 ms nach dem letzten Größenwechsel bzw.
sofort bei DPR-Wechsel. Er läuft auf `lumen-prepare` aus dem behaltenen
Vollbild (`box_downscale`), danach werden die Texturen im nächsten `logic()`
getauscht und `GpuTimer::invalidate()` gerufen. Ist das Vollbild noch nicht
da, wartet der Neuaufbau darauf.

**Drag-Proxy (Manuel, Ruling 8):** Kante
`clamp(round(proxy_kante · 0,5), 960, proxy_kante)`, erzeugt auf
`lumen-prepare` per `box_downscale` aus dem Proxy direkt nach `Editable` und
als eigene `SourceTexture` hochgeladen (kein kleineres Ziel auf dem großen
Proxy: der Sampler hat keine Mipmaps und würde aliasen).
*Nachtrag N3-Plan (Builder-Ruling 4, Manuel kann überstimmen):* Drag-Kante =
`drag_proxy_long_edge(e) = e` für `e ≤ 960`, sonst `clamp(round(e·0,5), 960, e)`.
Eigene `SourceTexture` nur, wenn die Drag-Kante kleiner als die Proxy-Kante ist;
sind beide gleich, wird nichts zweites hochgeladen und ein Ziehen rendert nach
`out_full` (gemessen im Drag-Fenster `drag_p95`).

- Aktiv, solange ein **Zeiger-Ziehen** an einem Bearbeitungs-Widget läuft:
  Regler (Licht, Farbe, HSL) und Kurvenpunkt. Nicht bei Tastenschritten,
  Mausrad, Undo/Redo, Auto-Ton (die erzeugen Einzelframes).
- Beim Loslassen wird im nächsten `logic()` mit dem vollen Proxy gerendert
  und `out_full` angezeigt. Der Wechsel ist bewusst sichtbar (kurz weicher
  beim Ziehen, scharf danach).
- Immer aktiv, unabhängig von der GPU (einfach, vorhersehbar). Ab N5 sieht das
  Ziehen wegen texelbasierter Stufen anders aus; das ist akzeptiert, weil das
  Loslassen immer den echten Proxy zeigt.
- Zwei `GpuTimer`: einer für `out_full` (`core_p95`), einer für `out_drag`
  (`drag_p95`).

**Stufe 7c Tonkurve (wie `shaders.ts:364-372`, `webgl.ts:464-506`, `:730-737`):**

- Neue Bindung: nur `@binding(4)` `texture_2d<f32>` 256×1 **`R8Unorm`**
  (seit Task 9 gepackt als 257×1 `Rg8Unorm`, Nachtrag unten; Stand `develop.wgsl` geprüft in Task 23),
  **kein Sampler** (Nachtrag N3-Plan, Builder-Ruling 23, siehe unten). Inhalt =
  `lumen_core::tone_curve::compute_tone_curve_lut` (u8, wie die WebGL-R8-Textur).
  Bei `tone_curve == None` bleibt die Identitäts-LUT gebunden (Wert i an Stelle i).
- Aktiv-Flag im Uniform: `_pad0` wird `tone_curve_active: u32`
  (1 genau dann, wenn `tone_curve.is_some()`, auch bei Identität, wie
  `webgl.ts:735`). Layout bleibt 160 Byte; der Test `uniform_layout_wie_wgsl`
  wird angepasst.
- Stelle: direkt nach 7/7b (Marker `develop.wgsl:290`), vor der Klemmung:
  `L = dot(c, (0.2126, 0.7152, 0.0722))`; `newL` = LUT bei `L`, gelesen wie
  `texture(u_toneCurveLut, vec2(L, 0.5))` mit LINEAR + CLAMP_TO_EDGE, aber per
  zwei `textureLoad` und Interpolation in f32: `x = L·256 − 0.5`,
  `a = lut[clamp(floor(x), 0, 255)]`, `b = lut[clamp(floor(x) + 1, 0, 255)]`,
  `newL = mix(a, b, x − floor(x))`;
  wenn `L > 1e-4`: `c = clamp(c * newL / L, 0, 1)`. Kein `lut[round(L·255)]`:
  die lineare Filterung zwischen Texelmitten ist Teil des Looks.
  *Nachtrag N3-Plan (Builder-Ruling 23, Task 7, Manuel kann überstimmen):* ursprünglich
  `@binding(5)` Sampler linear/clamp-to-edge + `textureSampleLevel`. llvmpipe/lavapipe
  rundet das gefilterte R8-Ergebnis auf 1/255, `newL / L` verstärkt das in dunklen
  Pixeln (Identitätskurve 2/255 Abweichung, `curve-s` mittleres ΔE 0,24 gegenüber
  0,003 auf anv). Mit f32-Interpolation: lavapipe 1/255 und ΔE 0,0000, anv
  unverändert. Kosten: zwei Texel-Loads statt eines gefilterten Samples, nur bei
  gesetzter Kurve.
  *Nachtrag N3-Plan (Task 9, Manuel kann überstimmen):* mit Kurve im Frame-Set riss
  `core_p95` auf der UHD 630 die 8 ms (8,3 ms). Die LUT liegt deshalb gepackt als
  257×1 **`Rg8Unorm`** vor, Texel k = `(lut[clamp(k−1)], lut[clamp(k)])`; ein
  `textureLoad` an `clamp(floor(x) + 1, 0, 256)` liefert `a` (r) und `b` (g), gleiche
  Werte wie die zwei Loads oben, weiter in f32 interpoliert, weiter ohne Sampler.
  Zusammen mit vier rundungsgleichen Umformungen an anderen Stufen (Ledger N3, Task 9)
  liegt `core_p95` mit Kurve bei 7,4–7,9 ms.
- LUT-Upload nur bei geänderter LUT (Vergleich des 256-Byte-Arrays, wie
  `uploadToneCurveLut`).
- `pending_stages` meldet `ToneCurve` nicht mehr; `PendingStage::ToneCurve`
  entfällt. `goldens.rs`: `UMSETZBAR_N3 = UMSETZBAR_N2 + "curve-s"`,
  `GEPRUEFT_N3 = 56` (curve-s nur für Nikon_D7100 und Nikon_1_S2_portrait, R7).

**Bypass-Flag:** `_pad1` wird `bypass: u32, _pad1b: u32` (Größe und Ausrichtung
bleiben). Bei `bypass = 1` gibt der Shader `src` zurück, an der GLSL-Stelle
`shaders.ts:283` (nach Linse, TCA, Rauschminderung, die in N3 noch neutral
sind). In N3 ist Bypass damit das unbearbeitete Quellbild. Ab N4/N5 gilt
automatisch die Web-Semantik (Geometrie, Linse, Schärfe und Rauschen bleiben,
Ton/Farbe/HSL/Kurve/Masken fallen weg). Test: Bypass-Render = Quelle (8 bit).
`DevelopParams` bekommt `bypass: bool` neben `adjustments`.

**Asynchroner Readback** (für Auto-Ton/WB und Pipette, `render_to_rgba8`
blockiert): `ReadbackPass` nach dem Muster von `HistogramPass` (`request`,
`try_take`, `is_pending`): kopiert `out_full` (bzw. ein Texel) in einen
Map-Puffer (Zeilen auf 256 Byte aufgefüllt), `map_async`, Abholung im nächsten
`logic()` nach `device.poll(Poll)`.

## Editor-Zustand und Undo

### Zustand

```rust
pub struct EditorState {
    // im Verlauf (HistorySnapshot, history.ts:22-30)
    pub adjustments: Adjustments,
    pub masks: Vec<MaskInstance>,        // N3: nur durchgereicht, mit MaskId
    pub crop_rect: CropRect,             // N3: nur durchgereicht
    pub straighten_angle: f64,           // N3: nur durchgereicht
    pub lens_correction: LensCorrection, // N3: nur durchgereicht
    pub lens_profile_id: Option<String>,
    pub manual_lens_override: bool,
    // nicht im Verlauf
    pub bypass: bool,
    pub selected_mask_id: Option<MaskId>,
    history: History<HistorySnapshot>,
}
```

Masken und Geometrie stehen von Anfang an im Snapshot, weil Undo, Redo und
„Alles zurücksetzen“ sie im Web ebenfalls tragen. Werte, die N3 nicht anzeigt
(N4/N5-Felder, Masken), werden **nie verworfen**: Sie kommen aus der
Begleitdatei, bleiben im Zustand und werden unverändert zurückgeschrieben.
**Einzige Ausnahme, wie im Web** (`store.ts:206-208`): „Alles zurücksetzen“
setzt auch die verborgenen N5-Felder (`sharpness`, `noiseReduction`,
`localContrast`, `highlightRecovery`) auf Standard und PV auf 2; Masken und
Geometrie bleiben. Das ist ein Undo-Schritt, Strg+Z holt die Werte zurück.

Masken liegen wie im Web-Store als `MaskInstance` mit `MaskId` vor
(`lumen_core::mask`), nicht als Wire-Typ `PresetMask` (der hat keine IDs,
`mask_serializer.rs:18`); sonst kann N4 weder `selected_mask_id` noch seine
Masken-Aktionen einhängen. Umgewandelt wird nur an der Grenze, wie
`toEditState`/`masksToWire` (`Editor.tsx:138-148`): Laden
(`apply_edit_state`, `apply_external_edit`) über `wire_to_masks(&wire, &mut ids)`
(`mask_serializer.rs:117`), `to_edit_state` über `masks_to_wire` (`:111`). Die
`MaskIdSource` gehört dem `EditorState` (fortlaufende IDs je Sitzung;
Entscheidung des Builders).

Ansichtszustand außerhalb des Stores (`Editor.tsx:461-511`), in der App:
`zoom` (1), `pan` ((0,0)), `wb_picker_active` (false), `compare` (aus),
`split_x` (0,5, nur beim Einschalten des Vergleichs zurückgesetzt). Alle außer
`split_x` werden beim Bildwechsel zurückgesetzt.

### Verlauf

`History<HistorySnapshot>` aus `lumen-core/src/history.rs` unverändert:
höchstens 50 Einträge, die erste Änderung eines Schubs nimmt den
Vorher-Snapshot, nach 250 ms Ruhe wandert er nach `past` (Frist gleitet, keine
Höchstwartezeit), `undo`/`redo` flushen vorher, `redo` hängt ohne Kappe an
(Quirk bleibt, Test `redo_ueberlauf_ohne_kappe`). Ein Regler-Zug **ohne
Pause über 250 ms** ist damit ein Undo-Schritt. Hält der Zeiger während des
Ziehens länger als 250 ms still, schließt der Schub, und das Weiterziehen
beginnt einen neuen Schritt (Frist gleitet, `history.ts:74-90`; im Web
genauso).

### Aktionen (Port aus `store.ts`, exakte Semantik)

„Snapshot“ = `capture_before(aktueller Snapshot, now)` vor der Mutation;
„bewacht“ = Snapshot erst nach bestandenen Frühausstiegen.

| Aktion | `store.ts` | Verhalten |
|---|---|---|
| `set_adjustment(key, v)` | 200 | Snapshot, `clamp_adjustment` (NaN → Standard) |
| `reset_all()` | 206 | Snapshot, `Adjustments::new_image()` (PV 2, HSL und Kurve `None`); Masken/Geometrie bleiben |
| `apply_adjustments(incoming)` | 210 | Snapshot; Start bei **Standardwerten**, Skalare geklemmt; PV = `explicit_process_version(incoming)` sonst aktuelle; `hsl`/`tone_curve` nur, wenn der Schlüssel vorhanden ist (Rust: `Option<Option<_>>` bzw. Eingang als JSON-`Value`, wie `explicit_process_version_json`) |
| `set_process_version(v)` | 235 | bewacht: gleiche Version → nichts |
| `set_hsl_channel(axis, ch, v)` | 242 | Snapshot, Klemmen ±1 (NaN → 0), `None` → Standard anlegen, neutral (1e-4) → `None` |
| `reset_hsl()` | 257 | Snapshot, `hsl = None` |
| `set_tone_curve_point(i, x, y)` | 261 | Snapshot **auch bei ungültigem Index**; Endpunkte x fest 0 bzw. 1; innere x in `[prev.x + 1/255, next.x − 1/255]`; NaN → 0; Identität → `None` |
| `add_tone_curve_point(x, y) -> Option<usize>` | 289 | bewacht: bei 8 Punkten `None`; sortiert einfügen, gibt es kein größeres x, **vor dem letzten Punkt**; `None`-Kurve gilt als Identität |
| `remove_tone_curve_point(i)` | 319 | bewacht: `None`-Kurve, ≤ 2 Punkte oder Endpunkt → nichts; Identität → `None` |
| `reset_tone_curve()` | 335 | Snapshot, `None` |
| `set_bypass(b)` | 339 | **kein** Verlauf |
| `apply_edit_state(s)` | 511 | Pending verwerfen, `past`/`future` leeren; `s.normalized()` (PV fehlt → 1, Crop/Winkel/Linse geklemmt); Auswahl leer |
| `reset_for_new_image()` | 534 | Pending verwerfen, alles Standard, `bypass = false`, Auswahl leer, Verlauf leer |
| `undo()` / `redo()` | 581 / 610 | wie `history.rs` |
| `can_undo()` / `can_redo()` | 639 | wie `history.rs` |
| `snapshot()` / `to_edit_state()` | — | `ImageEditState` (Wire) aus den 7 Feldern, Masken per `masks_to_wire`, wie `toEditState` (`Editor.tsx:138-148`) |

Masken- und Geometrie-Aktionen (`addLinearMask` … `resetGeometry`,
`applyProfileGroups`) kommen mit N4 bzw. N7 in dasselbe Modul.

Zusätzlich, nicht aus dem Store, aber Editor-Logik (`Editor.tsx`):

- `apply_external_edit(s)` (neu, für Konflikte der Begleitdatei): Snapshot,
  dann die 7 Felder aus `s.normalized()`; ein Undo-Schritt, Verlauf bleibt.
- Zeitbezug: jede Aktion bekommt `now: Millis`.

### Vektoren gegen TS

`frontend/scripts/vectors/editor_store.ts` treibt den **echten** Zustand-Store
mit Fake-Timern durch Szenarien und schreibt
`desktop/crates/lumen-core/tests/fixtures/editor_store.json`; Rust-Test
`tests/editor_store.rs`. Pflicht-Szenarien: jede Aktion der Tabelle einzeln
(inkl. Frühausstiege und NaN), Regler-Zug in 10 Schritten mit Abständen
< 250 ms = ein Schritt, derselbe Zug mit einer Pause > 250 ms = zwei Schritte,
`set_adjustment` mit unverändertem Wert (Druck ohne Bewegung, Doppelklick auf
Standard) = ein Schritt ohne Änderung, zwei Aktionen in einem Schub (Pipette), `add_tone_curve_point` am
Ende, Kurve zurück zur Identität, HSL zurück zu neutral, `apply_adjustments`
mit fehlendem/`null`-`hsl`, `apply_edit_state` ohne PV, `reset_for_new_image`
mit Pending, Undo/Redo-Ketten, `apply_edit_state` mit Masken. Ausgabe
kompakt: pro Prüfpunkt der Stand **in Wire-Form** (`toEditState`, also
`ImageEditState` mit Masken als `PresetMask`), dazu `bypass` und
`past_len`/`future_len`; nicht der rohe Store, weil `wireToMasks` Masken-IDs
erzeugt, die sich nicht deterministisch vergleichen lassen. **Fixture-Budget:**
belegt sind 1 217 749 Byte von 2 MiB (rund 860 KB frei); Ziel für diese
Datei ≤ 64 KiB. Reicht das Budget nicht, zuerst andere Fixtures verkleinern
(Regel aus N1). Vektoren auf testbox erzeugen (libm-Drift).

Regler-Tasten, Kurvenpunkt-Tasten, Zoom-Mathematik und Tastenzuordnung sind in
TS nicht als reine Funktionen exportiert. Sie bekommen Rust-Unit-Tests nach der
hier beschriebenen Semantik mit Verweis auf die TS-Zeilen; das Frontend wird
dafür nicht umgebaut.

## Funktionen im Detail

### Layout

- **Menüleiste** oben (`egui::MenuBar` in `Panel::top`): „Datei“ (Öffnen …
  Strg+O; Beenden), „Bearbeiten“ (Rückgängig, Wiederherstellen, Alles zurücksetzen),
  „Ansicht“ (Ansicht zurücksetzen, Vergleich), „Plugins“ (leer, ein
  deaktivierter Eintrag „Keine Plugins installiert“), „Hilfe“ (Tastenkürzel …,
  Über Lumen). Einträge zeigen ihr Kürzel.
- **Seitenleiste** rechts, 320 logische px fest (`Panel::right`, nicht
  verstellbar in N3), eigene Bildlaufleiste.
- **Viewport** in der Mitte: Bild eingepasst mit 32 px Rand (Web `p-8`),
  Hintergrund stone-950 (#0c0a09, Web `bg-stone-950`, `Editor.tsx:1425`),
  darüber Banner, oben links die Positionszeile „DSC_0001.NEF · 12 von 148“,
  unten die Werkzeugleiste als Overlay **über die volle Breite** (links und
  rechts 24 px Abstand, Gruppen per `justify-between` verteilt, wie Web
  `EditorToolbar.tsx:93`: `left-6 right-6 … justify-between`).
- Fenstertitel: „DSC_0001.NEF – Lumen“, ohne Bild „Lumen“.
  Mindestgröße 960×600.
- **Fenster unter GNOME (Wayland):** eframe mit `default-features = false`
  lässt `winit/default` und damit `wayland-csd-adwaita` weg; GNOME zeichnet
  keine Server-Dekoration, das Fenster hätte keine Titelleiste (KDE zeichnet
  den Rahmen selbst und ist nicht betroffen). Entscheidung des Builders:
  direkte Abhängigkeit `winit = "=0.30.13"` (`default-features = false`) nur
  mit `wayland-csd-adwaita-notitle` (Rahmen und Fensterknöpfe ohne Titeltext,
  keine Schrift-Abhängigkeit); per Feature-Vereinigung gilt das für eframes
  winit. Geprüft wird es einmal unter GNOME (VM reicht), Befund ins Ledger.
- **Leerzustand:** gestrichelte Fläche mit „Bild hierhin ziehen“ (nur wenn
  Drag & Drop auf der Plattform geht, siehe Öffnen), Knopf „Datei öffnen …“
  und der Zeile „oder Lumen mit einer Datei starten: lumen DSC_0001.NEF“.
- **Cursor** im Viewport: Fadenkreuz bei aktiver Pipette, „greifend“ beim
  Schwenken, „Hand“ mit Bild, sonst Standard (`Editor.tsx:1434-1441`).
- **Thema:** dunkel, Akzent Bernstein (#f59e0b) für „nicht auf Standard“ und
  Füllungen wie im Web; die Feinheiten wählt der Builder.

### Werkzeugleiste (N3-Umfang)

Nur sichtbar mit Bild. Drei Gruppen wie im Web, links nach rechts verteilt:
Gruppe 1 Ansicht (links): **Bypass**, **Auto-Ton**, **Auto-WB**,
**Vorher/Nachher**, **WB-Pipette**, **Zoom-Prozent** (Klick = Ansicht
zurücksetzen, deaktiviert bei Zoom 1 und Schwenk 0), **Rückgängig**,
**Wiederherstellen**. Gruppe 2 Masken (Mitte) bleibt in N3 leer und wird
nicht gezeichnet (kommt mit N4). Gruppe 3 Aktionen (rechts): **„?“**
(Tastenkürzel). Crop, Masken, Presets, Marketplace und Export werden
**nicht** angezeigt (auch nicht ausgegraut); die Leiste ist in Gruppen
gebaut, damit N4/N7/N8 sie einhängen.
Bei HE-Bildern sind alle Bearbeitungsknöpfe, Bypass und Vergleich deaktiviert;
Zoom bleibt.

| Knopf | Text/Tooltip | Verhalten |
|---|---|---|
| Bypass | Auge, „Original anzeigen (gedrückt halten, Taste \\)“ | an bei Zeiger runter oder Leertaste/Enter runter (ohne Wiederholung) bei Fokus; aus bei Zeiger hoch, Zeiger verlässt Knopf, Taste hoch, Fokusverlust (`EditorToolbar.tsx:80-106`) |
| Auto-Ton | „Auto-Ton“, „Belichtung und Kontrast automatisch aus dem Histogramm setzen“ | siehe Auto-Ton; deaktiviert während Readback läuft |
| Auto-WB | „Auto-WB“, „Automatischer Weißabgleich (Gray-World)“ | siehe Auto-WB |
| Vorher/Nachher | „Vorher/Nachher“, „Vergleichsansicht ein/aus“ | Umschalter, gedrückt solange aktiv |
| WB-Pipette | Pipette, „Auf eine neutrale Bildstelle klicken, um den Weißabgleich zu setzen“ | Umschalter; der Klick auf den Knopf selbst wählt nichts |
| Zoom | „100 %“ | Ansicht zurücksetzen |
| Rückgängig ↶ | „Rückgängig (Strg+Z)“ | deaktiviert ohne `can_undo` |
| Wiederherstellen ↷ | „Wiederherstellen (Strg+Umschalt+Z)“, AccessKit-Label „Wiederherstellen“ (wie Web `EditorToolbar.tsx:203-204`) | deaktiviert ohne `can_redo` |
| ? | „Tastenkürzel anzeigen (?)“ | Hilfe-Dialog |

Symbole (Auge, Pipette, Pfeile) werden als Vektorformen gezeichnet oder kommen
aus Noto Sans Symbols 2; nie aus einer Schrift, die fehlen kann.

### Seitenleiste

Reihenfolge von oben, wie Web (`EditorSidebar.tsx`):

1. **Histogramm**, immer sichtbar.
2. **Licht** (offen): Belichtung, Kontrast, Lichter, Tiefen, Weiß, Schwarz;
   darüber bei PV 1 der Hinweis „Bearbeitet mit Prozessversion 1“ mit Knopf
   „Auf Version 2 aktualisieren“ (`set_process_version(2)`).
3. **Farbe** (zu): Temperatur, Tönung, Dynamik, Sättigung.
4. **Farben (HSL)** (zu).
5. **Tonkurve** (zu).
6. Knopf **„Alles zurücksetzen“** (`reset_all`, ein Undo-Schritt).

Keine Sektion „Detail“, „Geometrie“ oder „Objektiv“ in N3, kein Regler
„Lichter retten“. Auf- und Zugeklappt-Zustand je Sektion wird in
`settings.toml` gespeichert (Schlüssel = Panel-ID, z. B. `builtin.light`);
gespeicherter Wert schlägt Standard. Eine geschlossene Sektion zeichnet ihren
Inhalt nicht. Bei HE-Bildern sind alle Sektionen deaktiviert, oben steht
„Dieses Bild kann nicht bearbeitet werden.“

### Regler (Licht, Farbe)

Definitionen aus `lumen_core::adjustments::AdjustmentDefinition` (Label,
Tooltip, Bereich, Schritt, Standard sind dort Single Source):

| Sektion | Schlüssel | Label | Bereich | Schritt | Standard |
|---|---|---|---|---|---|
| Licht | exposure | Belichtung | −5..5 | 0,01 | 0 |
| Licht | contrast | Kontrast | −1..1 | 0,01 | 0 |
| Licht | highlights | Lichter | −1..1 | 0,01 | 0 |
| Licht | shadows | Tiefen | −1..1 | 0,01 | 0 |
| Licht | whites | Weiß | −1..1 | 0,01 | 0 |
| Licht | blacks | Schwarz | −1..1 | 0,01 | 0 |
| Farbe | temperature | Temperatur | −1..1 | 0,01 | 0 |
| Farbe | tint | Tönung | −1..1 | 0,01 | 0 |
| Farbe | vibrance | Dynamik | −1..1 | 0,01 | 0 |
| Farbe | saturation | Sättigung | −1..1 | 0,01 | 0 |

Eigenes Widget `LumenSlider` (nicht `egui::Slider`), Verhalten wie `Slider.tsx`:

- **Kopfzeile:** Label in Großbuchstaben links, Wert rechts über
  `format_adjustment_value` (Belichtung „+0.00“/„-1.25“, sonst `round(v·100)`
  ohne Pluszeichen). Wert bernsteinfarben, wenn nicht auf Standard
  (`is_at_default`, 1e-4), sonst grau. Tooltip = Definition.
- **Spur:** 1-px-Linie, Strich an der Standard-Position, Füllung vom Standard
  zum Wert (bipolar bei −1..1), runder Griff.
- **Zeiger:** Drücken springt absolut auf die Klickposition und fängt den
  Zeiger; Ziehen folgt x; Wert = `round(roh/schritt)·schritt`, geklemmt;
  kein Feinmodus. Ziehen schaltet den Drag-Proxy ein, Loslassen aus.
- **Aktionen wie im Web** (`Slider.tsx:40-69`): `LumenSlider` schickt
  `set_adjustment` beim Drücken, bei jeder Zeigerbewegung während des Ziehens
  (je Frame mit geänderter Zeigerposition) und beim Doppelklick, **auch wenn
  sich der Wert nicht ändert**. Jede dieser Aktionen nimmt den Snapshot
  (`store.ts:200`); ein Druck ohne Bewegung ergibt also wie im Web einen
  Undo-Schritt ohne Änderung. Die Vektoren prüfen das, damit der Verlauf
  gleich bleibt.
- **Doppelklick** auf die Spur: Standard (ein Undo-Schritt).
- **Tasten** bei Fokus: ←/↓ und →/↑ ±Schritt, mit Umschalt ×10;
  Bild↑/Bild↓ ±max(Schritt, Bereich/10); Pos1/Ende = min/max; Enter/Entf =
  Standard. Ergebnis auf die Schritt-Nachkommastellen gerundet. Die Taste wird
  verbraucht (keine globalen Kürzel, kein Blättern). Bei Fokus setzt das
  Widget `memory.set_focus_lock_filter(id, EventFilter { horizontal_arrows:
  true, vertical_arrows: true, .. })`; sonst verschiebt egui mit denselben
  Pfeiltasten zusätzlich den Fokus (`egui-0.37.0/src/memory/mod.rs:581-601`).
- **AccessKit:** `Role::Slider`, Label = Reglername, `value` = Zahl,
  Wertetext = formatierter Wert, min/max/Schritt gesetzt.

### Farben (HSL)

Wie `HslPanel.tsx`, mit deutschen Achsnamen:

- Achs-Umschalter (segmentiert): **„Farbton“**, „Sättigung“, „Luminanz“
  (Web: „Hue“ — bewusst eingedeutscht). Lokaler Zustand, fällt beim
  Wiederöffnen der Sektion auf „Farbton“ zurück.
- 8 Zeilen: Rot, Orange, Gelb, Grün, Aqua, Blau, Violett, Magenta, je ein
  Farbpunkt (#dc2626, #ea580c, #eab308, #16a34a, #06b6d4, #2563eb, #7c3aed,
  #db2777) und ein `LumenSlider` −1..1, Schritt 0,01, Standard 0. Wertanzeige
  mit Vorzeichen: „+23“, „0“, „-23“.
- **Bewusste Abweichung:** Doppelklick-Reset und die Regler-Tasten gelten auch
  hier (im Web nativer Range ohne Doppelklick). Einheitlich und vom
  `DeclarativePanel` gratis.
- Knopf „HSL zurücksetzen“ → `reset_hsl`.
- Aktion `set_hsl_channel`.

### Tonkurve (Editor)

Eigenes Widget, Verhalten wie `ToneCurvePanel.tsx`:

- Fläche fest 200×200 logische px wie im Web, waagrecht zentriert in der
  Sektion, 4×4-Gitter, gestrichelte Diagonale, Kurve als Linienzug
  aus 51 Stützstellen von `evaluate_tone_curve` (keine LUT). Kein Histogramm
  dahinter.
- Punkte: Radius 4,5, Trefferradius 9, beim Ziehen heller; 2..8 Punkte;
  `None` wird als Identität gezeichnet.
- **Klick auf freie Fläche:** Punkt an (x, y) geklemmt, nicht auf die Kurve
  gezogen; nichts bei voller Kurve oder direkt nach einer Punkt-Geste.
- **Punkt ziehen:** `set_tone_curve_point`; Endpunkte nur senkrecht. Drag-Proxy an.
- **Doppelklick** auf inneren Punkt: entfernen.
- **Tasten** (jeder Punkt fokussierbar, `Role::Slider`, Fokus-Sperrfilter für
  die Pfeile wie beim Regler): ↑/↓ y ±1/255 (Umschalt 10/255). ←/→ ändern x
  nur bei inneren Punkten; an Endpunkten werden ←/→ wie im Web **nicht**
  verbraucht (`ToneCurvePanel.tsx:124-131`), lösen aber wegen Sperrregel 4
  und des Fokus-Sperrfilters weder Blättern noch Fokuswechsel aus, bewirken
  also nichts. Entf/Rücktaste entfernt einen inneren Punkt, Fokus auf den
  vorigen; an einem Endpunkt wird Entf/Rücktaste **verbraucht ohne Wirkung**
  (`:132-140`).
- **AccessKit je Punkt** wie Web (`:266-277`): Label „Kurvenpunkt
  Schwarzpunkt“ (erster Punkt), „Kurvenpunkt Weißpunkt“ (letzter), sonst
  „Kurvenpunkt N“ (N = Index); senkrechte Ausrichtung; `value` = Ausgang
  0..255, min 0, max 255; Wertetext „Eingang X, Ausgang Y“ (0..255).
- Fußzeile: „N Punkte (max 8)“ (Wortlaut wie Web, `:308`), „Punkt hinzufügen“ (Mitte der größten
  x-Lücke **auf** der Kurve, fokussiert ihn; deaktiviert bei 8),
  „Zurücksetzen“ (`reset_tone_curve`).
- Hilfetext: „Klick auf die Fläche fügt einen Punkt hinzu, Doppelklick auf
  einen Punkt entfernt ihn. Endpunkte lassen sich nur senkrecht bewegen. Per
  Tastatur: Pfeiltasten verschieben (Umschalt = größerer Schritt), Entf
  entfernt.“
- Das Widget nimmt die Höchstzahl der Punkte als Parameter (8 für die
  eingebaute Kurve, bis 16 für Plugin-`Curve`, Plugin-Spec PS:774).

### Histogramm

- Quelle: `HistogramPass` auf dem gerade angezeigten Ziel (`out_full`, beim
  Ziehen `out_drag`, beim gehaltenen Bypass dessen Ausgabe), angestoßen nach
  jedem Render, abgeholt mit `try_take`. Läuft ein Lauf noch, wird nach dessen
  Abholung einmal neu angestoßen (kein Stau, letzte gewinnt).
- 64 Klassen je Kanal (`to_bins(64)`), normiert auf das Maximum über alle drei
  Kanäle (mindestens 1).
- Zeichnung: 80 px hoch, volle Breite, gefüllte R/G/B-Flächen (#ef4444,
  #22c55e, #3b82f6) mit Deckkraft 0,35, additiv gemischt (Annäherung an
  `mix-blend-mode: screen`). Keine Achsen, keine Clipping-Anzeige.
- AccessKit: `Role::Image`, Label „RGB-Histogramm“ (wie Web, `Histogram.tsx:52`).
- Bei der eingebetteten Vorschau (vor `Editable`, HE) wird kein Histogramm
  gezeigt, die Fläche bleibt leer.

### Bypass

- Auslöser: Knopf halten, Taste `\` halten (keydown ohne Wiederholung setzt,
  keyup löscht; keyup ist **nie** gesperrt), Fenster-Fokusverlust löscht.
- `set_bypass`, nicht im Verlauf, beim Bildwechsel zurückgesetzt.
- Render mit `bypass = true` (GPU-Flag), Histogramm zeigt dann die Quelle.
- Bypass und Vergleich können gleichzeitig aktiv sein (dann zeigen beide
  Hälften die Quelle).

### Vergleichs-Split (Vorher/Nachher)

- Einschalten nur mit bearbeitbarem Bild (nicht während Dekodieren, nicht bei
  HE). Beim Einschalten `split_x = 0,5`, einmaliger Bypass-Render in
  `out_before` (Proxy-Größe). `out_before` wird neu gerendert, wenn der Proxy
  neu aufgebaut wird. In N3 ändert sich die Vorher-Seite sonst nicht (keine
  Geometrie); ab N4 rendert der Builder sie bei Geometrie-Änderung neu. Das
  ist eine bewusste Verbesserung gegenüber dem statischen Web-Schnappschuss.
- Zeichnung: links `out_before` mit UV `[0, split_x]`, rechts `out_full` mit UV
  `[split_x, 1]` (zwei `painter.image`-Aufrufe, kein Überzeichnen).
  Beschriftung „Vorher“ (ausgeblendet bei `split_x ≤ 0,05`) und „Nachher“
  (ausgeblendet bei `≥ 0,95`).
- Trennbalken 4 px breit, Trefferfläche ±12 px, Griff 20×48, konstante
  Bildschirmgröße unabhängig vom Zoom. Ziehen bildet x linear über das
  angezeigte Bildrechteck ab, geklemmt 0..1. Außerhalb des Balkens schwenkt
  Ziehen weiter das Bild.
- Tasten bei Fokus auf dem Balken: ←/→ ±0,01 (Umschalt 0,05, `nudge_delta`),
  Pos1 = 0, Ende = 1; Fokus-Sperrfilter für die Pfeile wie beim Regler.
- AccessKit wie Web (`CompareSplitOverlay.tsx:107-122`): `Role::Slider`,
  waagrecht, Label „Vorher-Nachher-Trennlinie verschieben“, `value` =
  round(split_x · 100), min 0, max 100, Wertetext „N % Vorher“. Weil der
  Balken ein Slider ist, sperrt er wie ein Regler die Einzeltasten
  (Sperrregel 4).
- Ausschalten: erneuter Klick, Bildwechsel.

### Auto-Ton und Auto-WB

- Eingang: das **entwickelte** Bild, nicht die Quelle (iterativ wie im Web:
  wiederholtes Klicken nähert sich dem Ziel). App: `ReadbackPass` auf
  `out_full` (immer ohne Bypass und ohne Drag-Proxy; ist gerade Bypass
  gehalten, wird vorher ein normaler Render in `out_full` gemacht), dann auf der
  CPU flächengemittelt auf 200×200 (Seitenverhältnis gestaucht wie
  `drawImage` im Web, `autoAdjust.ts:14`), dann `analyze_pixels`. Die
  Flächenmittelung ist eine neue reine Funktion in `lumen_core::auto_adjust`
  mit Unit-Test.
- Auto-Ton: `compute_auto_tone(stats, aktuell)`; Auto-WB:
  `compute_auto_wb(stats, aktuell)`. Anwendung über `apply_adjustments`
  mit dem vollen aktuellen Stand plus Delta (HSL, Kurve, PV bleiben), ein
  Undo-Schritt.
- Bis der Readback da ist (typisch 1–2 Frames), sind beide Knöpfe
  deaktiviert. Ein zweiter Klick davor wird ignoriert. Kein Ergebnis
  (`analyze_pixels` → `None`) → nichts passiert.

### WB-Pipette

- Umschalter in der Werkzeugleiste. Aktiv: Fadenkreuz, Schwenken aus, Esc
  beendet.
- Klick **innerhalb des angezeigten Bildrechtecks** (Treffertest nur dort,
  nicht auf Werkzeugleiste oder Banner): Bildschirm → Bild-UV
  (`view.rs`) → Texel in `out_full`; `ReadbackPass` liest genau dieses Texel
  (ohne Bypass, voller Proxy). Dann `wb_from_pixel(rgb, aktuell)` und zwei
  `set_adjustment` (Temperatur, Tönung) mit demselben `now` → ein Undo-Schritt.
  Danach Pipette aus. Klick außerhalb des Bildes: nichts, Pipette bleibt aktiv.
  Lesefehler: nichts ändern, Pipette trotzdem aus.
- 1×1-Messung wie im Web, keine Lupe.

### Zoom und Schwenken

Mathematik in `lumen_core::editor::view`, getestet:

- Zoom 1 = eingepasst. Bereich 0,1..10. Schwenk unbegrenzt.
- **Mausrad/Touchpad-Scrollen:** wie Web (`Editor.tsx:1003-1023`) **ein
  Schritt je Ereignis**: Die App liest die rohen `egui::Event::MouseWheel`-
  Ereignisse (Einheit egal, nur Vorzeichen von `delta.y`), Faktor 1,1 je
  Ereignis, verankert am Cursor: `pan' = c − (c − pan)·ratio`, `c` relativ zur
  Viewport-Mitte. Modifikatoren werden ignoriert (Strg+Rad zoomt gleich).
  `smooth_scroll_delta` und `zoom_delta` nutzt der Viewport **nicht**:
  geglättet würde eine Raste zu mehreren, bildratenabhängigen Schritten, und
  `zoom_delta` enthält zusätzlich Strg+Rad (doppelt gezählt). Ohne Bild
  nichts.
- **Pinch:** nur echte Gesten (`egui::Event::Zoom` und Zwei-Finger-
  `multi_touch()`), verankert an der Pinch-Mitte. winit 0.30 liefert unter
  Linux kein Touchpad-Pinch, dort geht Pinch nur am Touchscreen; unter Windows
  kommt Touchpad-Pinch als Strg+Rad an und zoomt wie das Rad. Entscheidung des
  Builders: akzeptiert, Scrollen zoomt überall.
- **Tasten `+`/`=` und `-`** (ohne Strg): Faktor 1,25, zentriert (Schwenk
  skaliert mit).
- **Ziehen** mit linker Maustaste schwenkt; gesperrt ohne Bild, mit aktiver
  Pipette, auf Bedien-Elementen und auf dem Split-Balken.
- **Umschalt+Pfeile** schwenken 40 px, wenn der Viewport den Fokus hat
  (fokussierbar, sobald ein Bild da ist).
- **Zurücksetzen:** Zoom-Knopf, Menü „Ansicht zurücksetzen“, Taste
  `Strg+0`. (Neu gegenüber dem Web, weil `0` allein „Alles zurücksetzen“ ist.)
  Dafür setzt die App beim Start `ctx.options_mut(|o| o.zoom_with_keyboard =
  false)`; sonst verbraucht egui Strg+0, Strg+Plus und Strg+Minus für den
  eigenen UI-Zoom (`egui-0.37.0/src/gui_zoom.rs:25-42`), und `Strg+0` käme nie
  an. Einen UI-Zoom per Tastatur gibt es damit nicht (Entscheidung des
  Builders).
- Zoom/Schwenk sind reine Anzeige (egui-Rechteck und UV), lösen keinen
  GPU-Render aus.

### Banner und Anzeigen

Oben mittig gestapelt, höchstens ein Banner je Art:

| Art | Text | Verhalten |
|---|---|---|
| Fehler | deutscher Text aus `strings.rs` je Fehlerart (siehe Fehlerbehandlung), Details angehängt, ✕ zum Schließen | AccessKit Live `Assertive`; verschwindet beim nächsten Bild |
| Dekodieren | Spinner + „RAW wird dekodiert …“; bei JPEG/PNG/TIFF „Bild wird geladen …“ (Entscheidung des Builders) | zwischen Öffnen und `Editable` |
| HE/HE★ | `lumen_raw::HE_UNSUPPORTED_MESSAGE` wörtlich: „Nikon HE/HE★ wird noch nicht unterstützt – Kamera auf ‚verlustfrei komprimiert‘ stellen. Die eingebettete Vorschau wird angezeigt.“ | Info (nicht Fehler), bleibt bis Bildwechsel, nicht schließbar |
| Ausstehende Stufen | „Diese Bearbeitung nutzt Funktionen, die diese Version noch nicht anzeigt (…). Das Bild kann anders aussehen.“ mit Liste aus `pending_stages` und erkannten Masken/Geometrie | wenn ein geladener Stand Werte für N4/N5 enthält; schließbar |
| Begleitdatei | siehe Abschnitt Begleitdatei | — |
| Neustart | „Lumen wurde nach einem Grafikfehler neu gestartet.“ | nach Device-Lost-Neustart, schließbar |
| Software-Rendering | „Lumen läuft ohne Grafikbeschleunigung (Software-Rendering). Regler können träge reagieren.“ | Info, schließbar, siehe Fehlerbehandlung |
| Kamera | „Make Model“ oben rechts | nur RAW, aus `RawMeta`; bei HE nicht (keine Meta) |
| Speicherstatus | unten links über der Werkzeugleiste: nur bei Fehler sichtbar, Text wie Web „Nicht gespeichert – erneuter Versuch …“ (`Editor.tsx:440`); sonst leer und unsichtbar (wie Web: kein „Gespeichert“) | `Polite`-Region |

### Öffnen

- **Dateidialog** (Strg+O, Menü, Knopf im Leerzustand): `rfd::FileDialog`
  auf einem kurzlebigen Thread mit Elternfenster, Filter „Bilder“ mit allen
  unterstützten Endungen und „Alle Dateien“, Startordner = zuletzt genutzter
  Ordner (`settings.toml`). Gibt es weder Portal noch zenity, Fehlerbanner
  „Dateiauswahl ist nicht verfügbar (XDG-Desktop-Portal fehlt). Bild per
  Kommandozeile öffnen: lumen DATEI“.
- **Drag & Drop:** egui `dropped_files`; die erste Datei wird geöffnet, ein
  Ordner öffnet dessen erstes Bild. Während des Ziehens (`hovered_files`)
  hebt der Viewport sich hervor. Unter X11 und Windows muss Drag & Drop
  funktionieren. **winit 0.30.13 kann unter Wayland kein Drag & Drop** (nur
  X11, Windows, macOS). Entschieden (Manuel 2026-11-30, Abschnitt „Drag & Drop
  unter Wayland (entschieden)“): (a) nativ Wayland ohne Drag & Drop, der
  Leerzustand nennt dort nur Dialog und Kommandozeile.
- **Kommandozeile:** `lumen [PFAD]`. Datei → öffnen. Ordner → erstes Bild in
  Sortierreihenfolge. Mehrere Pfade → der erste, Warnung auf stderr. Pfad fehlt
  oder ist ungültig → Leerzustand mit Fehlerbanner „Datei nicht gefunden: …“.
  Weitere Schalter: `--version`, `--help`, `--selftest PFAD` (siehe Tests).
- **Unterstützte Endungen** (Groß/Klein egal): RAW nef, nrw, cr2, cr3, arw,
  raf, dng, orf, rw2, pef, srw; sonst jpg, jpeg, png, tif, tiff. Die Endung
  entscheidet nur über die Aufnahme in die Ordnerliste und den Dialogfilter;
  dekodiert wird nach Inhalt (`refine_format`).

**Ablauf je Bild** (Generation `gen` zählt jede Ladung hoch, alte Ereignisse
werden verworfen, wie `beginLoad`):

1. Laufende Sitzung beenden (siehe Bildwechsel).
2. `reset_for_new_image()`, Ansicht zurücksetzen.
3. Parallel starten: `open_staged(pfad, OpenOptions { proxy_long_edge, full:
   true, max_threads: None, notify, fingerprint: true }, Arc::clone(&registry))`
   (Signatur `staged.rs:193`); auf `lumen-io` Begleitdatei suchen und lesen.
   Die Bilddatei liest nur `lumen-open`, einmal (`read_all()`); der
   Fingerabdruck entsteht aus derselben Kopie.
4. `Preview` → Vorschautextur anzeigen, Banner „RAW wird dekodiert …“,
   Regler deaktiviert. Nicht-RAW-Quellen (JPEG/PNG/TIFF) haben keine
   `Preview`-Stufe (`staged.rs:265-269`): bis `Editable` bleibt das alte Bild
   abgedunkelt bzw. der Leerzustand mit Spinner stehen, Banner „Bild wird
   geladen …“ (Entscheidung des Builders).
5. `Editable` → Upload Proxy und Drag-Proxy (`lumen-prepare`). Sobald Upload
   **und** Lesen der Begleitdatei fertig sind, wird bearbeitbar; auf den
   Fingerabdruck wird **nicht** gewartet (Manuel, 2026-11-30). Keine
   Begleitdatei → Standard. Begleitdatei vorhanden und `image.size` gleich
   `StageEvent::FileSize` → ihr Stand wird **vorläufig** per
   `apply_edit_state` übernommen. Größe verschieden → sofort Fall „anderes
   Bild“ (Tabelle unten). Dann Baseline setzen, ersten Render, Regler aktiv,
   Banner weg.
5a. `Fingerprint` → Abgleich mit `image.fingerprint` (siehe „Fingerabdruck
   später prüfen“). Der erste Autosave dieses Bildes wartet auf das Ergebnis.
6. `Full` → Vollbild für Neuaufbau behalten.
7. `Failed(UnsupportedCompression(HE*))` → HE-Pfad: Vorschau bleibt, HE-Banner,
   nichts bearbeitbar, keine Schreibvorgänge. Andere `Failed` → Fehlerbanner,
   eine eventuell gezeigte Vorschau bleibt (ohne Bearbeitung).

Bis die erste Stufe des neuen Bildes da ist, bleibt das alte Bild abgedunkelt
mit Spinner stehen (alle Bedienelemente aus), damit Blättern nicht flackert.

### Ordner blättern

- Beim Öffnen listet `lumen-io` den Ordner der Datei: nur reguläre Dateien
  mit unterstützter Endung, ohne versteckte Dateien (Punkt am Anfang,
  Windows-Attribut „versteckt“), ohne `*.lumen` und Temp-Dateien. Sortierung
  natürlich (groß/klein egal, Zahlenfolgen numerisch: `DSC_2` vor `DSC_10`),
  Gleichstand nach Bytes des Namens. Kein rekursives Lesen.
- **← / →** (ohne Modifikator) springt zum vorigen/nächsten Bild. Kein
  Umbruch am Ende (Lightroom-Verhalten); am Rand passiert nichts.
- Die Liste wird beim Blättern neu gelesen, wenn sich die Änderungszeit des
  Ordners geändert hat; die Position folgt dem aktuellen Dateinamen.
- Existiert das Ziel nicht mehr: Liste neu lesen, Fehlerbanner „Datei nicht
  mehr vorhanden: …“, Position bleibt beim nächsten vorhandenen Nachbarn.

**Bildwechsel (Blättern, Öffnen, Drag & Drop, Beenden):**

1. `history.flush()` (offener Schub wird ein Schritt; für die Datei ohne
   Bedeutung, aber sauber).
2. Weicht der Stand von der Baseline ab, sofort Schreibauftrag an `lumen-io`
   (ohne Entprellung). Die Warteschlange ist strikt geordnet; der Auftrag
   enthält den kompletten Stand, ein späterer Fehler wird dem Bild zugeordnet
   und im Speicherstatus gemeldet, auch wenn schon ein anderes Bild offen ist.
3. `StagedOpen::cancel()`, auslaufen lassen bis `Finished`, höchstens ein
   auslaufender Worker; ausstehende Uploads der alten Generation werden
   verworfen; Vollbild freigeben.
   *Nachtrag N3-Plan (Builder-Ruling 2, Manuel kann überstimmen):* ursprünglich
   „`cancel()` und fallen lassen“. Fallen lassen würde den `Fingerprint`
   verlieren, auf den ein Schreibauftrag des alten Bildes wartet. Nach
   `cancel()` liefert `poll()` nur noch `FileSize`/`Fingerprint` und dann
   `Finished`; der abgebrochene Worker liegt so lange im einzigen
   Auslauf-Platz (Punkt 4).
4. Höchstens **ein** aktiver und **ein** auslaufender Decode-Worker
   (`is_finished`). Sind beide belegt, wartet die neue Ladung; es zählt nur
   das zuletzt gewünschte Bild.
5. Gedrückt gehaltene Pfeiltaste: die Position wandert sofort (Positionszeile,
   Titel), geöffnet wird erst nach 150 ms ohne weiteren Schritt. Ein einzelner
   Tastendruck öffnet ohne Verzögerung.

## Begleitdatei `.lumen`

### Name und Ort

- Neben dem Foto: **voller Dateiname + `.lumen`**, z. B.
  `DSC_0001.NEF.lumen`, `IMG_0042.jpg.lumen`. Groß/Kleinschreibung des
  Originals bleibt.
- **Nie** werden `DSC_0001.xmp` (Lightroom) oder `DSC_0001.NEF.xmp`
  (darktable) gelesen oder geschrieben. XMP für Bewertungen/Labels ist N6 (gelockert fuer `xmp:Rating`/`xmp:Label`, siehe N6-Spec Abschnitt XMP).
- **Genau eine Begleitdatei je Bild.** Ausweichordner, wenn der Ordner nicht
  beschreibbar ist (Karte, Netzlaufwerk, schreibgeschützter Ordner):
  - Linux: `$XDG_DATA_HOME/lumen/sidecars/` (Standard
    `~/.local/share/lumen/sidecars/`)
  - Windows: `%LOCALAPPDATA%\Lumen\sidecars\` (lokales Profil, **nicht**
    Roaming)
  - über `lumen_sidecar::app_dirs::data_dir()` (siehe „Daten- und
    Konfigordner“, kein `dirs`); der Ordner wird bei Bedarf angelegt (Linux
    0700)
  - Dateiname: erste 32 Hex-Zeichen von SHA-256 über den **absoluten,
    kanonischen Pfad** des Fotos (Bytes des `OsStr`; unter Windows UTF-16LE),
    plus `.lumen`. Im Ausweich-Fall steht der Pfad zusätzlich in der Datei.
- **Suche beim Öffnen:** zuerst neben dem Foto, dann im Ausweichordner.
  Gibt es beide (Ordner war früher schreibgeschützt), gewinnt die mit dem
  neueren `savedAt`. Ist der Ordner jetzt beschreibbar, wird beim nächsten
  Schreiben neben das Foto geschrieben und die Ausweichdatei gelöscht.
- **Beschreibbar** heißt: Der Schreibversuch scheitert nicht mit
  `PermissionDenied`, `ReadOnlyFilesystem` bzw. unter Windows
  `ERROR_ACCESS_DENIED`/`ERROR_WRITE_PROTECT`. Diese Fehler schalten **still**
  auf den Ausweichordner um (gemerkt je Ordner für die Sitzung). Andere Fehler
  (voll, Netz weg) sind echte Fehler: Wiederholung und Speicherstatus.

### Daten- und Konfigordner (Manuel, 2026-11-30)

Kein `dirs`-Crate: `dirs 6.0.0` → `dirs-sys 0.5.0` → `option-ext 0.2.0` ist
MPL-2.0, unbedingt (`dirs-sys-0.5.0/Cargo.toml:31`), und steht nicht auf der
Allow-Liste. Stattdessen ein kleines eigenes Modul `lumen_sidecar::app_dirs`,
das auch die App für `settings.toml` nutzt:

| | Daten (`data_dir()`) | Konfiguration (`config_dir()`) |
|---|---|---|
| Linux | `$XDG_DATA_HOME/lumen`, sonst `~/.local/share/lumen` | `$XDG_CONFIG_HOME/lumen`, sonst `~/.config/lumen` |
| Windows | `SHGetKnownFolderPath(FOLDERID_LocalAppData)` + `\Lumen` | dasselbe, `%LOCALAPPDATA%\Lumen` |

- XDG-Variablen zählen nur, wenn sie gesetzt, nicht leer und absolut sind
  (XDG-Regel); `~` kommt aus `HOME`.
- Windows über `windows-sys` (`SHGetKnownFolderPath`, Puffer mit
  `CoTaskMemFree` freigeben). Local statt Roaming, damit Begleitdateien und
  Einstellungen nicht mit dem Profil wandern.
- Fehlt `HOME` bzw. scheitert `SHGetKnownFolderPath`, gibt es keinen
  Ausweichordner: Ein nötiges Ausweichen wird dann ein echter Speicherfehler
  (Speicherstatus), Einstellungen bleiben nur im Speicher (Entscheidung des
  Builders).
- **Tests** lenken über die Umgebungsvariable `LUMEN_DATA_DIR` um (ersetzt
  `data_dir()` vollständig, auch unter Windows). Entscheidung des Builders:
  ebenso `LUMEN_CONFIG_DIR` für `config_dir()`. Die XDG-Regeln selbst werden als
  reine Funktion mit der Umgebung als Parameter getestet (kein Umbiegen der
  Prozess-Umgebung im Test).

### Format (Version 1)

UTF-8, LF, 2 Leerzeichen Einzug, abschließender Zeilenumbruch, Schlüssel in
dieser Reihenfolge. Zahlen über `serde_json` mit `float_roundtrip`.

```json
{
  "lumenSidecar": 1,
  "writer": "Lumen 0.1.0",
  "savedAt": "2026-11-30T14:03:12.345Z",
  "image": {
    "fileName": "DSC_0001.NEF",
    "size": 30411264,
    "fingerprint": "sha256:9f2c…(64 Hex)"
  },
  "editState": {
    "adjustments": {
      "exposure": 0.35, "contrast": 0.1, "highlights": -0.2, "shadows": 0.15,
      "whites": 0, "blacks": 0, "temperature": 0.05, "tint": 0,
      "vibrance": 0.2, "saturation": 0, "sharpness": 0, "noiseReduction": 0,
      "highlightRecovery": 0, "localContrast": 0, "processVersion": 2,
      "hsl": null,
      "toneCurve": { "points": [ { "x": 0, "y": 0 }, { "x": 0.5, "y": 0.56 }, { "x": 1, "y": 1 } ] }
    },
    "masks": [],
    "crop": { "x0": 0, "y0": 0, "x1": 1, "y1": 1 },
    "straightenAngle": 0,
    "lensCorrection": { "distortion": 0, "vignette": 0, "tcaR": 0, "tcaB": 0 },
    "lensProfileId": null,
    "manualLensOverride": false
  }
}
```

| Feld | Typ | Bedeutung |
|---|---|---|
| `lumenSidecar` | Ganzzahl | Formatversion, heute 1 |
| `writer` | String | App und Version, nur Information |
| `savedAt` | String | RFC 3339 UTC mit Millisekunden, Zeitpunkt des Schreibens |
| `image.fileName` | String | Dateiname des Fotos beim Schreiben (Information für N6, nicht Schlüssel) |
| `image.path` | String | nur im Ausweichordner: absoluter Pfad des Fotos |
| `image.size` | Ganzzahl | Bytes der Bilddatei |
| `image.fingerprint` | String | `sha256:` + 64 Hex-Zeichen (klein) über **den gesamten Dateiinhalt** |
| `editState` | Objekt | **genau das heutige Edit-State-Format**: `ImageEditState` aus `lumen_core::edit_state` (= Pydantic `ImageEditState`, `GET /images/{id}/edit` ohne `revision`), camelCase, Masken als `PresetMask` (`type: linear/radial`, `mask`, `localAdj`) |

- Ein JSON-Schema wird aus den serde-Typen per `schemars` erzeugt:
  `schemas/lumen-sidecar.schema.json` (Repo-Wurzel, neben
  `lumen-plugin.schema.json`; Builder-Ruling 1 des N3-Plans), neu schreiben mit
  `LUMEN_BLESS=1 cargo test -p lumen-sidecar --test schema` (Muster wie
  `lumen-plugin-manifest`). Diese Spec und das Schema sind die offene
  Formatbeschreibung. `lumen-core` hat heute keine `schemars`-Abhängigkeit
  (`crates/lumen-core/Cargo.toml`). Entscheidung des Builders: `lumen-core`
  bekommt ein optionales Feature `schema` (`schemars` in der
  Workspace-Version), das per `cfg_attr(feature = "schema", derive(JsonSchema))`
  `ImageEditState` und alle enthaltenen Typen ableitet; nur `lumen-sidecar`
  schaltet es ein, App und `lumen-gpu` bauen ohne. Ein Test prüft, dass das
  Schema überall dort `additionalProperties: false` trägt, wo serde
  `deny_unknown_fields` hat.
- **Versionierung:** Unbekannte Schlüssel **auf oberster Ebene und in `image`**
  werden beim Lesen ignoriert und beim Schreiben nicht erhalten (rein additive
  Ergänzungen bleiben Version 1). Jede Änderung an `editState` (neue Felder wie
  `plugins` aus der Plugin-Spec) oder an der Bedeutung eines Feldes erhöht
  `lumenSidecar`. `editState` wird streng gelesen (`deny_unknown_fields`, dann
  `Validate`, dann `normalized()`).
- **„Neuere Version“ oder „defekt“** wird nicht an serde-Fehlertexten
  erkannt (`ImageEditState` hat `deny_unknown_fields`, `edit_state.rs:35`; die
  Meldung allein trennt „unbekannt“ nicht sicher von „kaputt“). Entscheidung
  des Builders, Lesen in Stufen: (1) ganze Datei als `serde_json::Value`;
  kein JSON → defekt. (2) `lumenSidecar` fehlt, ist keine Ganzzahl oder < 1 →
  defekt; > 1 → neuere Version. (3) `editState` rekursiv gegen die bekannten
  Schlüssel prüfen, abgeleitet aus dem erzeugten Schema (alle Objekte mit
  `additionalProperties: false`): ein unbekannter Schlüssel irgendwo →
  neuere Version. (4) Erst dann streng typisiert lesen und `Validate`; jeder
  Fehler dort → defekt.
- **Fingerabdruck (Manuel, 2026-11-30):** SHA-256 über die ganze Datei,
  gerechnet über die Kopie aus `read_all()`, die `lumen-open` für den Decode
  ohnehin im Speicher hält (siehe lumen-raw); kein zweites Lesen der Datei.
  Ganze Datei statt Ausschnitt, weil N6 ohnehin einen Inhalts-Hash je Bild
  braucht und Teilhashes bei Kameras mit gleichem Kopf kollidieren können.
  Die Bearbeitung wartet **nicht** auf den Hash (Ablauf je Bild, Schritt 5).

### Fingerabdruck später prüfen

- **Keine Begleitdatei:** Der Hash wird erst zum Schreiben gebraucht; der
  erste Autosave wartet auf ihn.
- **Begleitdatei mit gleicher Größe**, Stand vorläufig angewendet; dann kommt
  der Hash:
  - **gleich:** nichts weiter, Autosave frei.
  - **verschieden, Nutzer hat noch nichts geändert:** wie Fall „anderes
    Bild“: Stand auf Standard (`apply_edit_state(Standard)`, Verlauf leer),
    Banner „anderes Bild“ mit „Trotzdem anwenden“.
  - **verschieden, Nutzer hat schon bearbeitet:** Banner „Die Bearbeitung
    gehört evtl. zu einer anderen Datei.“ mit „Trotzdem behalten“ und
    „Verwerfen“. Der Autosave bleibt bis zur Antwort angehalten. „Trotzdem
    behalten“: alte Datei nach `.bak` umbenennen (wie unten), dann normal mit
    dem neuen Fingerabdruck schreiben. „Verwerfen“ (Entscheidung des
    Builders): Standard-Stand per `apply_external_edit` (ein Undo-Schritt,
    Strg+Z holt die Arbeit zurück), danach wie Fall „anderes Bild“.
    Wechselt der Nutzer das Bild oder beendet, ohne zu antworten, gilt
    „Trotzdem behalten“ (Entscheidung des Builders: keine Arbeit geht
    verloren, die alte Datei liegt als `.bak` daneben).
- **Bildwechsel vor dem Hash:** Der Hash rechnet zu Ende (siehe lumen-raw),
  ein ausstehender Schreibauftrag wartet auf ihn. Kommt keiner (Lesefehler,
  Panik), wird nicht geschrieben, und der Speicherstatus meldet den Fehler.

### Wann geschrieben wird

- **Nur nach einer Nutzeränderung.** Baseline = serialisierter `editState`
  nach dem Laden bzw. nach dem letzten erfolgreichen Schreiben. Öffnen allein
  schreibt nie, auch nicht, wenn `normalized()` den geladenen Stand
  verändert (PV fehlt → 1).
- Entprellt **1 200 ms** nach der letzten Änderung (`AUTOSAVE_DEBOUNCE_MS`,
  gleitend, keine Höchstwartezeit). Entspricht der Stand der Baseline (z. B.
  nach Undo bis zum Anfang), wird nichts geschrieben.
- **Sofort** bei Bildwechsel, bei Fokusverlust des Fensters und beim Beenden.
- Ein Auftrag zur Zeit je Bild; währenddessen neue Änderungen warten, danach
  wird nur der neueste Stand geschrieben.
- Fehler: Wiederholung nach 2, 5, 10, 30 s (dann alle 30 s); Speicherstatus
  sichtbar. Ein Zustand auf Standardwerten (nach „Alles zurücksetzen“) wird
  geschrieben, nicht gelöscht.
- Beim Beenden (`close_requested` im `logic()`): Schließen mit
  `ViewportCommand::CancelClose` aufhalten, alle offenen Aufträge schreiben
  (höchstens 3 s), dann schließen. Scheitert das Schreiben, Dialog
  „Bearbeitung von DSC_0001.NEF konnte nicht gespeichert werden.“ mit
  „Trotzdem beenden“ / „Abbrechen“. `App::on_exit` schreibt als letztes Netz
  synchron, falls noch etwas offen ist.

### Atomar schreiben

1. Temp-Datei im **selben Ordner**: `.DSC_0001.NEF.lumen.<pid>.<zähler>.tmp`.
2. Inhalt schreiben, `sync_all()`.
3. Vor dem Umbenennen prüfen, ob die Zieldatei sich seit dem letzten Lesen
   oder Schreiben geändert hat (Konflikt, siehe unten).
4. `std::fs::rename` auf den Zielnamen (Linux: atomar; Windows: ersetzt das
   Ziel; die heutige std versucht zuerst ein Umbenennen mit POSIX-Semantik
   über `SetFileInformationByHandle(FileRenameInfoEx)` und fällt sonst auf
   `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` zurück, für Lumen gleiches
   Verhalten). Unter Linux danach `fsync` des Ordners (Fehler ignoriert, z. B.
   auf Netzlaufwerken).
5. Scheitert das Umbenennen unter Windows wegen einer Sperre (Virenscanner,
   Sync-Dienst), wird nach der Wiederholungsfolge erneut versucht; die
   Temp-Datei wird bei jedem Fehlschlag gelöscht.
- Beim Ordnerlisten löscht `lumen-io` eigene Temp-Dateien
  (`.*.lumen.*.tmp`), die älter als 10 Minuten sind. Andere Dateien werden nie
  gelöscht.
- Das Foto selbst wird nie geöffnet zum Schreiben (Lesen über `RawSource`,
  Hashen schreibgeschützt).

### Lesen, Prüfen, Ausnahmen

| Fall | Erkennung | Verhalten |
|---|---|---|
| keine Datei | — | Standard-Stand (PV 2) |
| passend | Format ok, Größe gleich (vorläufig), später Fingerabdruck gleich | `apply_edit_state` |
| anderes Bild | Größe verschieden (sofort) oder Fingerabdruck verschieden, bevor der Nutzer etwas geändert hat (sonst siehe „Fingerabdruck später prüfen“) | Stand **nicht** anwenden; Banner „Die Bearbeitungsdatei gehört zu einer anderen Bildversion (Inhalt geändert).“ mit Knopf „Trotzdem anwenden“ (`apply_external_edit`). Bei der ersten Nutzeränderung wird die alte Datei nach `DSC_0001.NEF.lumen.bak` umbenannt (ersetzt ein älteres `.bak`), dann neu geschrieben |
| neuere Version | `lumenSidecar` > 1 oder unbekannter Schlüssel in `editState` (Stufen 2–3 unter Versionierung) | nie überschreiben, Autosave für dieses Bild aus; Banner „Diese Bearbeitung stammt aus einer neueren Lumen-Version. Änderungen an diesem Bild werden nicht gespeichert.“ |
| defekt | kein JSON, `lumenSidecar` fehlt oder ungültig, Typfehler bei nur bekannten Schlüsseln, `Validate` scheitert | Standard-Stand; Banner „Die Bearbeitungsdatei ist beschädigt und wird bei der nächsten Änderung ersetzt (Sicherung: ….lumen.bak).“; vor dem ersten Schreiben nach `.bak` umbenennen |
| nicht lesbar | E/A-Fehler | wie „neuere Version“ (nicht überschreiben), Text „… kann nicht gelesen werden …“ |

### Konflikt: Datei ändert sich auf der Platte

Die App merkt sich von der Begleitdatei Länge, Änderungszeit und SHA-256 des
zuletzt gelesenen oder geschriebenen Inhalts. Geprüft wird vor jedem
Schreiben, beim Zurückkehren des Fensterfokus und beim Öffnen.

- **Keine ungespeicherte eigene Änderung:** fremden Stand per
  `apply_external_edit` übernehmen (ein Undo-Schritt, Strg+Z holt den eigenen
  zurück), neue Baseline = fremder Stand, Banner „Die Bearbeitung wurde
  außerhalb von Lumen geändert und neu geladen.“
- **Ungespeicherte eigene Änderung:** der eigene Stand wird geschrieben (die
  aktive Sitzung gewinnt), der fremde Stand bleibt bis zum Bildwechsel im
  Speicher. Banner „Die Bearbeitung wurde auch außerhalb von Lumen geändert.
  Deine Version wurde gespeichert.“ mit Knopf „Fremde Version übernehmen“
  (`apply_external_edit`, wird danach normal gespeichert).
- Eine gelöschte Begleitdatei ist kein Konflikt; beim nächsten Schreiben
  entsteht sie neu.

### Was N6 damit macht (Manuel, 2026-11-30)

- Der Import liest vorhandene `.lumen`-Dateien und übernimmt `editState` in
  den Katalog (`edits`), und N6 **schreibt die Begleitdatei weiter**. Der Fingerabdruck erlaubt es, eine Begleitdatei nach
  Umbenennen oder Verschieben dem Bild wieder zuzuordnen (Inhalts-Hash in
  `images`), auch für Dateien im Ausweichordner (über `image.path`, sonst über
  den Fingerabdruck).
- Die Begleitdatei bleibt die portable Kopie der Bearbeitung neben dem Foto;
  der Katalog wird Index und Cache. Einzelheiten (Schreibreihenfolge,
  Konflikte zwischen Katalog und Datei) legt die N6-Spec fest.
- Builder-Entscheidung 4 der Desktop-Spec („keine XMP-Sidecars, Edits nur im
  Katalog“) ist dort mit einem Nachtrag vom 2026-11-30 auf diese Entscheidung
  umgestellt. XMP bleibt v1-frei für Edits; XMP für Bewertungen/Labels ist N6.

## Tastenbelegung

Zuordnung als reine Funktion `lumen_core::editor::keys::editor_key_action`
(liefert Befehls-IDs, siehe Plugin-Nahtstellen). Erkennung über die
**logische** Taste von egui/winit (Tastaturlayout beachtet). „Strg“ heißt
unter Windows und Linux `Ctrl` (`Modifiers::command`).

| Taste | Befehl | Bedingung |
|---|---|---|
| Esc | `builtin.escape` | siehe Esc-Reihenfolge |
| `0` (ohne Strg/Umschalt/Alt) | `builtin.edit.reset_all` | Einzeltaste, mit bearbeitbarem Bild |
| `\` gedrückt | `builtin.view.bypass_on` | Einzeltaste, ohne Wiederholung; **Modifikatoren egal** (deutsches Layout: AltGr+ß, unter Windows Strg+Alt) |
| `\` losgelassen | `builtin.view.bypass_off` | **nie gesperrt** |
| Fenster verliert Fokus | `builtin.view.bypass_off` | immer |
| Strg+O | `builtin.file.open` | immer außer Texteingabe/Dialog |
| Strg+Z | `builtin.edit.undo` | auch bei fokussiertem Regler |
| Strg+Umschalt+Z, Strg+Y | `builtin.edit.redo` | auch bei fokussiertem Regler |
| `?`, F1 | `builtin.help.shortcuts` | `?` ist Einzeltaste; F1 nicht |
| `+`, `=` (ohne Strg) | `builtin.view.zoom_in` | Einzeltaste |
| `-` (ohne Strg) | `builtin.view.zoom_out` | Einzeltaste |
| Strg+0 | `builtin.view.reset` | mit Bild; braucht `zoom_with_keyboard = false` (siehe Zoom) |
| ← / → (ohne Modifikator) | `builtin.nav.prev` / `builtin.nav.next` | nicht bei Fokus auf Regler, Kurvenpunkt, Split-Balken; nicht bei offenem Menü/Popup; bei Fokus auf Knopf oder Sektionskopf gewinnt das Blättern (siehe „Fokus und Pfeiltasten“) |
| Umschalt+Pfeile | Schwenken 40 px | Viewport fokussiert, mit Bild |

Nicht belegt in N3, aber reserviert (Konfliktschicht kennt sie): `R` (Crop,
N4), `P` (Presets, N7), Strg+E (Export, N8).

**Sperrlogik** (in dieser Reihenfolge, wie `useKeyboardShortcuts.ts:21-85`):

1. Texteingabe fokussiert (`ctx.egui_wants_keyboard_input()`): alles
   gesperrt außer `\`-loslassen. (N3 hat keine Textfelder; die Regel gilt für
   später.)
2. Modaler Dialog offen (Hilfe, Beenden-Dialog): nur dessen eigene Tasten
   und Esc.
3. Offenes Menü oder Popup (egui `Popup`/Menü offen, App-Flag
   `popup_open`): alles außer Esc gesperrt; Esc schließt zuerst das Popup.
4. **Einzeltasten** (`0 \ ? + = -`) gesperrt, wenn ein Regler, ein
   Kurvenpunkt oder der Split-Balken fokussiert ist (alle drei
   `Role::Slider`, wie `isSliderFocused`, `useKeyboardShortcuts.ts:57-64`), oder der Nutzer Einzeltasten ausgeschaltet hat
   (`settings.toml: single_key_shortcuts = false`, Schalter im Hilfe-Dialog
   „Einzeltasten-Kürzel aktiv“). Strg-Kürzel bleiben aktiv.
5. Fokussierte Widgets verbrauchen ihre Tasten zuerst (Regler: Pfeile,
   Bild↑/↓, Pos1/Ende, Enter, Entf; Kurvenpunkt; Split-Balken; Bypass-Knopf:
   Leertaste/Enter halten).

**Fokus und Pfeiltasten in egui** (Entscheidung des Builders): egui
verschiebt den Fokus mit den Pfeiltasten und löscht ihn mit Esc
(`egui-0.37.0/src/memory/mod.rs:581-601`), wenn das fokussierte Widget keinen
passenden `EventFilter` hat. Darum:

- Regler, Kurvenpunkte und Split-Balken setzen bei Fokus
  `set_focus_lock_filter` mit `horizontal_arrows` und `vertical_arrows`; die
  Pfeile bleiben beim Widget.
- ←/→ (ohne Modifikator) und Esc wertet die App in `App::raw_input_hook` aus,
  also bevor egui sie sieht, mit dem Fokus des vorigen Frames. Greift dort
  `builtin.nav.*` oder eine Esc-Stufe 2–3, wird das Ereignis aus
  `raw_input.events` entfernt: Blättern gewinnt so bei fokussiertem Knopf oder
  Sektionskopf über egui-Fokuswandern, und Esc nach Dialog oder Pipette lässt
  den Fokus stehen. ↑/↓ und Tab bleiben egui-Fokusnavigation.
- Esc ohne Wirkung (Stufe 5) wird ebenfalls entfernt, damit Esc wie im Web den
  Fokus nicht löscht. Nur bei offenem egui-Menü oder -Popup (Stufe 1) bleibt
  Esc bei egui, das es schließt.

**Esc-Reihenfolge** (äußeres gewinnt, nur eine Wirkung je Druck):
1. offenes Menü/Popup schließen;
2. modaler Dialog schließen;
3. WB-Pipette beenden;
4. Vergleich bleibt (Web: Esc beendet ihn nicht);
5. sonst nichts. (N4 fügt „Crop-Modus verlassen“ nach der Pipette ein.)

Der Hilfe-Dialog „Tastenkürzel“ listet genau diese Tabelle (aus der Keymap
erzeugt, nicht von Hand gepflegt), dazu den Einzeltasten-Schalter.

## Barrierefreiheit

- AccessKit über das eframe-Feature `accesskit` (Linux: AT-SPI über zbus,
  Windows: UIA).
- **Stabile Test-IDs:** Jedes bedienbare Element bekommt eine feste ID mit
  **exakt** dem Namen seiner Web-`data-testid` (Manuel, 2026-11-30), gesetzt als AccessKit
  `author_id` über `ctx.accesskit_node_builder(id, |n| n.set_author_id(...))`.
  Das Label bleibt deutscher Klartext für Screenreader. Tests suchen über die
  `author_id` (Hilfsfunktion `by_test_id` auf dem kittest-Baum). Gibt
  `accesskit 0.25.2`/kittest `author_id` nicht her, nimmt der Builder das
  eindeutige Label plus Rolle und hält die Liste unten trotzdem als Konstanten.
- Feste IDs (vollständig als Konstanten in `app/lumen/src/ui/ids.rs`), Namen
  aus dem Web:
  - Viewport: `editor-canvas` (`Canvas.tsx:444`).
  - Werkzeugleiste (`EditorToolbar.tsx:98-238`): `editor-bypass`,
    `editor-auto-tone`, `editor-auto-wb`, `editor-compare-toggle`,
    `editor-wb-picker`, `editor-reset-view`, `editor-undo`, `editor-redo`,
    `editor-help`.
  - Regler (`Slider.tsx:125-169`): `slider-<key>` (z. B. `slider-exposure`),
    `slider-<key>-value`, `slider-<key>-thumb`.
  - Sektionen (`EditorSidebar.tsx:227`, `:323`, `:336`): Kopfzeilen
    `editor-section-licht-toggle`, `editor-section-farbe-toggle`,
    `editor-section-hsl-toggle`, `editor-section-tone-curve-toggle`.
  - HSL (`HslPanel.tsx`): `hsl-panel`, `hsl-axis-<hue|saturation|luminance>`,
    `hsl-row-<axis>-<channel>`, `hsl-slider-<axis>-<channel>` (`:119`),
    `hsl-reset`.
  - Tonkurve (`ToneCurvePanel.tsx`): `tone-curve-panel`, `tone-curve-svg`
    (Fläche), `tone-curve-point-<i>`, `tone-curve-add-point` (`:313`),
    `tone-curve-reset`.
  - Seitenleiste: `editor-reset-all` (`EditorSidebar.tsx:515`),
    `process-version-notice`, `process-version-upgrade` (`:232-237`),
    `histogram` (`Histogram.tsx:43`).
  - Vergleich (`CompareSplitOverlay.tsx`): `compare-overlay`, `compare-bar`
    (`:107`).
  - Banner (`EditorBanners.tsx`): `editor-error`, `editor-error-dismiss`,
    `editor-decoding`, `editor-camera-info`; Speicherstatus
    `autosave-status` (`Editor.tsx:438`).
  - Ohne Web-Gegenstück, daher neue Namen im selben Stil (Entscheidung des
    Builders): `editor-he-notice`, `editor-pending-stages`,
    `editor-sidecar-notice`, `editor-restart-notice`,
    `editor-software-notice`, `editor-open-file` (Leerzustand),
    `editor-folder-position`, `editor-menu-<datei|bearbeiten|ansicht|plugins|hilfe>`.
- Regler und Kurvenpunkte: `Role::Slider` mit Wert, Bereich, Wertetext.
  Selbst gezeichnete Elemente (Spur, Kurve, Split, Symbolknöpfe) bekommen
  `widget_info` und nehmen am egui-Fokus teil (keine eigene Fokuslogik).
- Banner: Live-Region (`Polite`, Fehler `Assertive`). Der Speicherstatus ist
  eine `Polite`-Region, die nur bei Zustandswechsel neuen Text bekommt.
- Fokus-Reihenfolge: Menüleiste, Viewport, Seitenleiste (von oben), Werkzeugleiste.
- Fokusring sichtbar (2 px Bernstein).
- Ein Orca-Durchlauf (Linux) mit Öffnen, Regler, Kurvenpunkt, Bypass, Undo
  gehört zur Abnahme; Befunde gehen ins Ledger.

## Schriften, Umlaute, Symbole

- `default_fonts` aus. Eingebettet (`include_bytes!`, `fonts.rs`):
  Noto Sans Regular und SemiBold (Proportional), Noto Sans Mono (Monospace),
  Noto Sans Symbols 2 als Rückfall in beiden Familien (★ ⚑ ✖ ↶ ↷ für N3/N6).
  Lizenz `OFL.txt` in `assets/fonts/`, im Dialog „Über Lumen“ genannt und im
  Paket ausgeliefert.
- Test `alle_ui_texte_haben_glyphen`: Jedes Zeichen aller Konstanten aus
  `strings.rs` und `ids`-Labels muss in den geladenen Schriften vorhanden sein
  (egui `Fonts`-Abfrage ohne Fenster). Damit fällt Tofu im CI auf.
- egui zeichnet eigene Symbole (Aufklapp-Dreieck, ComboBox-Pfeil,
  Häkchen) als Formen; der Builder prüft beim Abschalten von `default_fonts`,
  dass kein Widget einen Emoji-Glyphen braucht, und ersetzt ihn sonst.
- Alle UI-Texte stehen in `strings.rs` (keine verstreuten Literale), deutsch
  mit Umlauten und typografischen Anführungszeichen. Kommentare ohne Umlaute.

## Fehlerbehandlung

| Fall | Verhalten |
|---|---|
| Kein passender GPU-Adapter beim Start | `run_native` scheitert → Text „Lumen braucht eine Grafikkarte mit Vulkan (Linux) oder DirectX 12 (Windows). Es wurde keine passende gefunden.“ **immer auf stderr** und zusätzlich per `rfd::MessageDialog`, Exit-Code 1. stderr ist Pflicht, weil `rfd` ohne `gtk3` unter Linux nur zenity nutzt und ohne zenity still nichts zeigt (`rfd-0.17.2/src/backend/xdg_desktop_portal.rs:297-330`) |
| Software- oder GL-Adapter | Entscheidung des Builders: Die App fordert nur Vulkan (Linux) bzw. DX12 (Windows) an (`wgpu::Backends::VULKAN \| DX12` in der Instanz von `WgpuSetup::CreateNew`), GL wird nie gewählt. Ist der Adapter ein Software-Rasterer (`DeviceType::Cpu`, oder der Name enthält llvmpipe, lavapipe, SwiftShader bzw. „Microsoft Basic Render Driver“ = WARP), startet die App trotzdem, zeigt das Banner „Software-Rendering“ und schreibt den Adapter auf stderr; `LUMEN_DIAG` nennt ihn. Nicht abbrechen, weil die Windows-VM (DX12-WARP) und CI darauf laufen |
| Decode-Fehler (`RawError`) | Fehlerbanner mit eigenem deutschem Text je Variante aus `strings.rs`, nicht dem `Display`-Text: der ist ASCII-umschrieben („unterstuetzt“, „beschaedigt“, „fuer“, `lumen-raw/src/error.rs:15-19`), und `Io` hängt den englischen OS-Text an. Entscheidung des Builders: Abbildung in der App, `lumen-raw` bleibt unverändert. `Io` „Die Datei kann nicht gelesen werden.“, `Unsupported` „Dieses Dateiformat wird nicht unterstützt.“, `Corrupt` „Die RAW-Datei ist beschädigt.“, `OutOfMemory` „Zu wenig Arbeitsspeicher, um dieses Bild zu öffnen.“, `TooLarge` „Das Bild ist zu groß (höchstens 16 384 Pixel je Kante).“, `UnsupportedCompression` bei HE wörtlich `HE_UNSUPPORTED_MESSAGE`, sonst „Diese Kompression wird nicht unterstützt.“, `Cancelled` zeigt nichts. Technische Details (`detail`, LibRaw-Code, OS-Text, Maße) werden als „(Details: …)“ angehängt, nicht übersetzt. Vorschau bleibt, falls vorhanden; Blättern geht weiter |
| HE/HE★ | HE-Banner (Info), Vorschau, nichts bearbeitbar, kein Schreiben |
| Format nicht unterstützt | „Dieses Dateiformat wird nicht unterstützt.“ + `detail` |
| `TooLarge`, `OutOfMemory` | Fehlerbanner, Bild bleibt leer |
| Worker-Panik | „Interner Fehler beim Dekodieren.“ |
| `GpuError::TextureTooLarge` | Proxy ist auf 2560 begrenzt; tritt es trotzdem auf: Fehlerbanner |
| **Device lost** oder unbehandelter wgpu-Fehler | in jedem `logic()` `gpu.is_lost()` bzw. Flag aus `on_uncaptured_error` prüfen. Dann: alle Begleitdateien sofort schreiben (blockierend, max. 3 s), Fenster zeigt „Grafikfehler – Lumen startet neu …“, Neustart per `std::process::Command::new(current_exe())` mit dem aktuellen Bildpfad und `LUMEN_RESTARTS=n+1`, dann Exit. Ab dem zweiten Neustart innerhalb von 60 s kein weiterer, sondern eine Fehlerseite mit der Ursache. Nach dem Neustart: Banner „Lumen wurde nach einem Grafikfehler neu gestartet.“ Der Undo-Verlauf geht dabei verloren (akzeptiert) |
| Große Puffer (Upload, Readback) | in `push_error_scope(OutOfMemory/Validation)` geklammert; Fehler → Banner statt Panik |
| Begleitdatei | siehe dort |
| Dateidialog nicht verfügbar | Fehlerbanner mit Hinweis auf Kommandozeile |
| Ordner nicht lesbar | Blättern aus (Positionszeile „– von –“), Bild selbst bleibt offen |

Fehler-Texte sind Konstanten in `strings.rs`; technische Details
(`detail`, wgpu-Meldung) werden angehängt, nicht übersetzt.

## Einstellungen

`settings.toml` im Konfigurationsordner (`app_dirs::config_dir()`: Linux
`$XDG_CONFIG_HOME/lumen/` bzw. `~/.config/lumen/`, Windows
`%LOCALAPPDATA%\Lumen\`, siehe „Daten- und Konfigordner“), gelesen beim Start, geschrieben entprellt
(1 s) und beim Beenden, atomar wie die Begleitdatei. Inhalt N3:
`single_key_shortcuts` (true), `sections.<panelId>` (offen/zu),
`last_folder`. Unbekannte Schlüssel bleiben erhalten. Defekte Datei → Standard
und Warnung auf stderr, beim nächsten Schreiben ersetzt. Keine
eframe-`persistence`.

## Teststrategie

- **Reine Logik (`lumen-core`)**: `editor_store`-Vektoren gegen TS (oben);
  Unit-Tests für `slider_keys`, `curve_keys` (inkl. `largest_gap_midpoint`),
  `view` (Anker-Zoom, Grenzen, Bildschirm ↔ UV, Split), `keys` (jede Zeile der
  Tastentabelle, jede Sperrregel, Esc-Reihenfolge, `\` mit AltGr,
  Shift+0 ≠ Reset), Flächenmittelung für Auto-Ton.
- **`lumen-raw`**: `notify` wird je Ereignis und beim Ende gerufen, auch nach
  Panik; `poll()` liefert `Finished` erst nach Worker-Ende (inkl.
  `lumen-hash`); `is_finished`; `Fingerprint` gleich `sha256sum` der Datei,
  `FileSize` gleich Dateigröße, für RAW und JPEG; `cancel()` lässt den Hash zu
  Ende laufen; die Datei wird nur einmal gelesen (Zähler am Test-`RawSource`).
- **`lumen-gpu`**: Stufe 7c gegen Golden `curve-s` (`UMSETZBAR_N3`,
  `GEPRUEFT_N3 = 56`, auf anv, llvmpipe, radv, DX12-WARP); Identitätskurve
  ändert das Bild höchstens um die LUT-Quantisierung (Test gegen
  `toneCurve: null`); LUT-Upload nur bei Änderung; Bypass = Quelle;
  Uniform-Layout 160 Byte; `ReadbackPass` Ganzbild und Einzeltexel gegen
  `render_to_rgba8`; `pending_stages` ohne `ToneCurve`.
- **`lumen-sidecar`**: Rundreise (Schreiben → Lesen = gleicher Stand, Bytes
  stabil), Snapshot einer Beispieldatei (insta), Schema per `LUMEN_BLESS`,
  jede Zeile der Ausnahmetabelle, atomares Schreiben (Abbruch zwischen Temp
  und Rename lässt die alte Datei heil), Ausweichordner mit schreibgeschütztem
  Temp-Ordner (`chmod 0555`; als root SKIP mit Zählung), Rückkehr in den
  beschreibbaren Ordner mit Löschen der Ausweichdatei, Konflikt beider Arten,
  fremde Dateien (`.xmp`, andere Namen) bleiben unberührt (Ordner-Inventar
  vorher/nachher). Der Ausweichordner wird dabei per `LUMEN_DATA_DIR` auf einen
  zweiten Temp-Ordner gelenkt. Erkennung „neuere Version“ gegen „defekt“ (jede
  Stufe einzeln, unbekannter Schlüssel tief in `editState`). `app_dirs`:
  XDG-Regeln als reine Funktion (gesetzt, leer, relativ, fehlend), unter
  Windows `LocalAppData` im Selbsttest.
- **Autosave (App, ohne GPU)**: mit Fake-Uhr: kein Schreiben beim Öffnen,
  1 200 ms Entprellung, sofort bei Bildwechsel/Fokusverlust/Beenden, Baseline,
  Wiederholungsfolge, ein Auftrag zur Zeit; erster Autosave wartet auf den
  Fingerabdruck; alle Zweige von „Fingerabdruck später prüfen“ (gleich,
  verschieden ohne/mit Nutzeränderung, Bildwechsel ohne Antwort =
  „Trotzdem behalten“, Größe verschieden sofort).
- **UI (`egui_kittest =0.37.0`, Feature `eframe`)**: Die App hängt hinter einem Trait
  `Renderer` (echt: wgpu; Test: Attrappe, die Parameter mitschreibt und eine
  feste Textur liefert). Szenarien: Regler ziehen ohne Pause > 250 ms → ein
  Undo-Schritt, mit Pause > 250 ms → zwei, Drag-Proxy an/aus; Druck ohne
  Bewegung → ein Schritt ohne Änderung; `Strg+0` setzt die Ansicht zurück
  (kommt trotz egui an); ←/→ bei fokussiertem Knopf blättert, ohne dass der
  Fokus wandert; Esc bei fokussiertem Regler lässt den Fokus stehen; `\` bei
  fokussiertem `compare-bar` gesperrt; ein Mausrad-Ereignis = genau ein
  Zoomschritt; Entf auf Kurven-Endpunkt ohne Wirkung; Doppelklick-Reset; Tastenschritte; `0` bei fokussiertem
  Regler sperrt; Strg+Z bei fokussiertem Regler geht; `\` halten/loslassen;
  Pipette Klick außerhalb/innerhalb; Kurvenpunkt hinzufügen/entfernen per
  Klick, Doppelklick, Entf; HSL-Achse wechseln; Vergleich an, Balken mit
  Pfeilen; Blättern mit ←/→ inkl. Sperre bei Regler-Fokus; HE-Bild:
  alles deaktiviert, Banner-Text wörtlich; alle IDs aus `ids.rs` existieren und
  tragen ein Label. Kittest läuft ohne Fenster und ohne GPU, also auch in CI.
- **Render über den App-Pfad** (`app/lumen/tests/render_path.rs`, echte GPU
  über `Gpu::headless`): App-Logik öffnet ein Fixture aus dem Korpus, setzt
  über Aktionen die Sets `combo-pv2`, `hsl-mix`, `curve-s`, rendert in
  `out_full` und vergleicht mit dem Golden (gleiche Toleranz und ΔE-Modus wie
  `goldens.rs`). Damit ist gezeigt, dass Zustand → `DevelopParams` → Shader in
  der App gleich bleibt.
- **Benchmark-Gate:** Ablauf bleibt. Geändert (Manuel, 2026-11-30):
  `editable_ms` Reference 1 250 ms mit eigenem Warnziel `editable_target_ms`
  500 ms, testbox 2 000 / 1 000 ms (F8, Unit-Test in `gate.rs` für das
  entkoppelte Ziel); das Frame-Set für `core_p95` bekommt die Kurve aus
  `curve-s` (`FRAME_ADJUSTMENTS` = „combo-pv2 + vibrance 0.3 + HSL aus hsl-mix
  + Kurve aus curve-s“), damit tb-ci die Stufe 7c mit < 8 ms auf der UHD 630
  erzwingt. `ci.sh` ruft es weiter auf testbox.
- **F9 und Leistung in der App:** `LUMEN_DIAG=frames lumen DATEI` rendert
  nach dem Öffnen 200 Frames mit `combo-pv2` + HSL + Tonkurve im laufenden
  Fenster und schreibt `lumen-diag.json` (`timestamps`, `core_p95_ms`,
  `drag_p95_ms`, `ui_cpu_p95_ms`, Adapter). Gemessen wird manuell auf
  CachyTop (Radeon 680M, echte KDE-Sitzung, Bildschirm an; Manuel,
  2026-11-30); Ergebnis ins Ledger. Abnahme F9: `timestamps: true`,
  `core_p95_ms` nicht null und < 8. testbox bleibt headless (keine Sitzung,
  kein Dummy-Stecker, kein Headless-Compositor); die Grenze auf der UHD 630
  prüft dort `lumen-bench` im Gate (siehe oben).
- **Windows:** `desktop/scripts/build-windows.sh` baut zusätzlich `lumen.exe`
  und die App-Testbinaries; `install.bat` führt die kittest-Binaries aus und
  ruft `lumen.exe --selftest repo\tests-fixtures\…\<fixture>` auf. Der
  Selbsttest öffnet ein Fenster, lädt das Bild, rendert über DX12-WARP,
  schreibt eine Begleitdatei in einen Temp-Ordner, liest sie zurück, prüft
  den Render gegen das Golden und schreibt `selftest.json`; fehlt die Datei
  oder steht ein Fehler darin, ist der Lauf FAILED. Ein egui-Fenster unter
  Windows wird damit erstmals geprüft.
- `make -C desktop ci` umfasst die App (clippy `-D warnings` von Anfang an,
  `cargo deny` mit den neuen Crates).

## Plugin-Nahtstellen (Plugin-Spec PS:2358 für N3)

- **Befehlsbus** (`commands.rs`): `Command { id, title, menu_path, context,
  enabled_when, source }`, `register`, `dispatch`. Alle eingebauten Aktionen
  aus Werkzeugleiste, Menü und Tasten laufen als `builtin.*`-Befehl darüber
  (IDs siehe Tastenbelegung). `enabled_when` nutzt den vorhandenen
  Ausdrucks-Auswerter aus `lumen-plugin-manifest` mit den Bezeichnern
  `editor`, `library`, `selection` (in N3: `editor = true`, `library = false`,
  `selection` = Bild offen). Fortschritt nach 300 ms gilt erst mit Jobs (N11).
  *Nachtrag N3-Plan (Builder-Ruling 14):* `selection` bleibt „Bild offen“, auch
  bei HE. Eingebaute Bearbeitungsbefehle tragen zusätzlich ein nur für
  `builtin.*` geltendes Flag `needs_editable`, das der Bus gegen
  `CommandEnv::editable` prüft (für Plugin-Ausdrücke unsichtbar). Bei HE ist
  `selection = 1`, `editable = false`: Bearbeiten, Bypass und Vergleich sind aus,
  Zoom bleibt.
- **Menüleiste** mit leerem „Plugins“-Menü (siehe Layout). Plugins dürfen
  später nur dort einfügen.
- **Seitenleiste aus `PanelDesc`:** `lumen-plugin-api` bekommt die Rust-Typen
  `PanelDesc { id, title, location, after, nodes }`, `Node { parent, widget,
  visible, enabled }` und `Widget` passend zur vorhandenen WIT
  (`wit/since_v0.1.0/lumen-plugin.wit:126-129`). Die eingebauten Sektionen
  (`builtin.light`, `builtin.color`, `builtin.hsl`, `builtin.curve`,
  Ort `editor.right`) sind solche Daten und werden vom selben
  `DeclarativePanel` gezeichnet. N3 implementiert nur die Widgets, die die
  eingebauten Sektionen brauchen: `Section`, `Slider`, `Button`, `Label`,
  `Choice{Segmented}`, `Curve`, `Separator`; der Rest folgt, wenn Plugins
  kommen. Der Renderer liefert je Regler Undo, Doppelklick-Reset,
  Tastenschritte, Drag-Proxy-Signal und AccessKit gratis.
  - **Dynamik über `describe`** (Plugin-Spec PS:791-792,
    `describe(panel, params) -> list<node>`; `node.visible` selbst ist
    statisch): Die eingebauten Panels haben eine Host-Funktion `describe`, die
    bei Änderung ihrer `describe-affects`-Params neue Knoten liefert, genau
    der Weg, den Plugins auch haben. **HSL-Achsen:** `Choice{Segmented}` auf
    den reinen UI-Param `builtin.hsl.axis`; `describe` liefert die acht Regler
    der gewählten Achse mit `visible: true`, die übrigen mit `false`.
    **PV1-Hinweis:** `Label` + `Button` (Befehl
    `builtin.edit.upgrade_process_version`) in `builtin.light`, sichtbar genau
    bei `processVersion == 1`. Kein Host-interner Umschalter, keine Ausnahme im
    Renderer (Entscheidung des Builders; ersetzt den früheren Rückfall, der
    PS:764-765 „Was die eingebauten brauchen, bekommen Plugins auch“
    widersprach).
  - **„Punkt hinzufügen“ fokussiert den neuen Punkt:** Das ist Verhalten des
    `Curve`-Widgets selbst (Fußzeile, Fokus und Tasten gehören zum gemeinsamen
    Kurveneditor) und gilt damit für Plugin-Kurven gleich; keine WIT-Angabe
    nötig.
  - **HSL-Farbpunkte:** `slider-w` hat keine Farbe (`lumen-plugin.wit:122-129`).
    Entscheidung des Builders: additives optionales Feld `swatch:
    option<string>` (`#rrggbb`) an `slider-w` bzw. `Widget::Slider { swatch:
    Option<Rgb> }`, damit Plugins es auch bekommen. Die WIT `since_v0.1.0` ist
    noch nicht veröffentlicht (Plugins ab N11); Plugin-Spec-Beispiel,
    Rust-Typen und WIT werden in N3 zusammen geändert (Sync-Tests). Geht als
    Hinweis ins Ledger und an Manuel, blockiert N3 nicht.
  - Das Histogramm ist kein Panel, sondern fester Kopf der Seitenleiste.
- **Tastenbelegung mit Konfliktschicht** (`keymap.rs`): Taste → Befehls-ID;
  eingebaute Belegungen gewinnen; vorgeschlagene (Plugin-)Belegungen sind
  standardmäßig aus. N3 hat keine Vorschläge, die Schicht und ihre Tests
  (Konflikt wird gelistet, eingebaut gewinnt) existieren aber.
- **Stufen-Abzeichen-Komponente** (neutral/Bernstein/Rot) als Widget mit
  Test, in N3 noch ohne Nutzer.
- **Ereignisse** (für den späteren EventBus): `image-opened` (nach
  `Editable`), `edit-changed` (bei jedem History-Commit, also 250 ms gebündelt),
  `interaction` (Zeitstempel der letzten interaktiven Änderung: Ziehen,
  Tastenschritt, Mausrad, Doppelklick-Reset, Undo/Redo, Schwenk/Zoom) als
  einfacher interner Kanal; der GPU-Scheduler aus N6 liest daraus.
- **Edit-State ohne Plugin-Werte:** Plugin-Werte kommen nie in
  `adjustments`; ein späteres `editState.plugins` erhöht `lumenSidecar`.

## Abnahme

- [ ] `make -C desktop ci` grün auf testbox, `ci.sh` grün bis auf die bekannten
      Gate-Punkte; Goldens 56/56 inkl. DX12-WARP.
- [ ] Z6III-NEF öffnen (Dialog, Kommandozeile, Drag & Drop unter X11 und
      Windows): Vorschau < 150 ms, bearbeitbar ≤ 1 250 ms auf der Referenz
      (ohne Warten auf den Fingerabdruck).
- [ ] Alle Regler, HSL, Tonkurve von Hand bedient (Maus und Tastatur) auf
      CachyTop; ziehen ohne Ruckeln, Loslassen scharf.
- [ ] `lumen-diag.json` auf CachyTop (680M, KDE, Bildschirm an) mit
      `timestamps: true`, `core_p95_ms` < 8 mit aktiver Tonkurve (F9 im Ledger
      geschlossen); `lumen-bench --gate testbox` mit Kurve im Frame-Set:
      `core_p95` < 8 ms auf der UHD 630.
- [ ] Bypass, Vergleich, Auto-Ton, Auto-WB, Pipette, Zoom/Schwenk, Undo/Redo
      wie in dieser Spec.
- [ ] Blättern durch einen Ordner mit 100 NEFs per gehaltener Pfeiltaste: kein
      Hänger, Speicher bleibt beschränkt (≤ 2 laufende Decodes), alle
      Bearbeitungen in `.lumen` neben den Fotos, keine anderen Dateien neu.
- [ ] Ordner auf schreibgeschütztem Medium: Bearbeitung landet still im
      Ausweichordner und wird beim Wiederöffnen gefunden.
- [ ] HE-NEF: Vorschau + wörtlicher Text, nichts bearbeitbar, keine
      Begleitdatei.
- [ ] Orca-Durchlauf und Windows-Selbsttest dokumentiert.

## Offen für den Builder

Entscheidet der Builder selbst und trägt es im N3-Ledger ein:

- Feines Theming (Grautöne, Abstände, Schriftgrößen), Symbole als Formen oder
  aus Noto Sans Symbols 2.
- Drag-Proxy-Faktor (0,5, min. 960) nach Messung anpassen, solange Loslassen
  scharf bleibt.
- Granularität der wgpu-Fehlerbereiche und die genaue
  `on_uncaptured_error`-Anbindung in wgpu 30.
- Reihenfolge von `notify` am vorhandenen `EndeWaechter` und die genaue
  Verdrahtung von `lumen-hash` in `lumen-raw`.
- Ob `out_before` bei Proxy-Neuaufbau neu gerendert oder verworfen und beim
  nächsten Frame nachgezogen wird.
- Aufteilung von `app.rs` in Untermodule, solange `ui()` keine Arbeit
  anstößt, die länger als ein Frame-Bruchteil dauert.
- Einzelheiten des Dialogs „Über Lumen“ (Version, Lizenzen, Schriften).

Geht an Manuel (blockiert N3 nicht): Drag & Drop unter Wayland (eigener
Abschnitt unten, inzwischen entschieden: (a)); additives WIT-Feld `swatch` für die HSL-Farbpunkte; jede
neue Lizenz außerhalb der Liste.

## Drag & Drop unter Wayland (entschieden)

> **Manuel 2026-11-30: (a).** Nativ Wayland ohne Drag & Drop; (c) beim nächsten winit-Sprung erneut prüfen.
> Ursprüngliche Abwägung: winit 0.30.13 liefert unter Wayland
> keine Drag-&-Drop-Ereignisse (nur X11, Windows, macOS). Optionen:
>
> - **(a)** Nativ Wayland **ohne** Drag & Drop. Öffnen nur per Dateidialog und
>   Kommandozeile; der Leerzustand nennt unter Wayland nur diese beiden Wege.
>   Volle Schärfe bei gebrochener Skalierung.
> - **(b)** XWayland erzwingen (`WINIT_UNIX_BACKEND=x11`), damit Drag & Drop
>   über X11 geht. Preis: Bei gebrochener Skalierung (z. B. 125 %, 150 %) wird
>   unscharf hochskaliert. Hinweis: winit 0.30 wertet `WINIT_UNIX_BACKEND`
>   nicht mehr selbst aus (seit 0.29 entfernt); die App würde die Variable
>   lesen und über `EventLoopBuilderExtX11::with_x11()` in eframes
>   `event_loop_builder` umschalten.
> - **(c)** Nativ Wayland, und später prüfen, ob winit master/0.31 Drag & Drop
>   unter Wayland kann, oder Drag & Drop über das XDG-Portal nachrüsten.
>
> **Empfehlung des Builders: (a)** für jetzt; (c) wird beim nächsten
> winit-Sprung erneut geprüft. Unter X11
> und Windows ist Drag & Drop Pflicht.

## Entscheidungen Manuel

Verbindlich, Stand 2026-11-30:

1. N3 ist eine **neue eframe-App-Crate `desktop/app/lumen`** (nicht der Spike).
   Der Editor-Zustand ist reine Logik, nach `lumen-core` portiert, wo er rein
   ist, und gegen TS vektorgeprüft, wo TS ihn hat.
2. **Layout wie der Web-Editor:** Bild in der Mitte (GPU, Zoom/Schwenk,
   ziehbarer Vergleichs-Split), rechte Seitenleiste (Histogramm, Sektionen für
   Grundregler/Ton, Kurve, HSL), Werkzeugleiste unten (Bypass, Vergleich,
   Auto-Ton, Auto-WB, Pipette, Undo/Redo).
3. **Öffnen** per Dateidialog, Drag & Drop und Kommandozeile; Pfeiltasten
   blättern durch die anderen Bilder im selben Ordner (kein Katalog bis N6).
4. **Autosave** (entprellt, sofort bei Bildwechsel und Beenden) in eine
   Begleitdatei `<datei>.lumen` neben dem Foto (z. B. `DSC_0001.NEF.lumen`):
   Inhalt = heutiges Edit-State-JSON plus Inhalts-Fingerabdruck des Bildes,
   damit N6 nach Umbenennen wieder zuordnen kann; genau eine Begleitdatei je
   Bild; Format offen in der Spec dokumentiert. Ist der Ordner nicht
   beschreibbar (Karte, Netzlaufwerk), still in den App-Datenordner
   ausweichen. Nie fremde `.xmp`-Namen schreiben (`DSC_0001.xmp` = Lightroom,
   `DSC_0001.NEF.xmp` = darktable). XMP für Bewertungen/Labels ist N6 (gelockert fuer `xmp:Rating`/`xmp:Label`, siehe N6-Spec Abschnitt XMP).
5. **Drag-Proxy:** kleinerer Proxy, solange ein Regler gezogen wird, scharf
   beim Loslassen. **Tonkurve als GPU-Stufe 7c** in N3. **F9** (Zeitstempel im
   laufenden eframe-Fenster) wird in N3 verifiziert.
6. **Tastenkürzel** aus dem Web-Editor inklusive Sperre in Textfeldern,
   Undo-Bündelung 250 ms wie heute.
7. **Nicht in N3:** Crop/Masken (N4), Schärfen/Rauschen/lokaler
   Kontrast/Lichterrettung (N5), Bibliothek (N6), Export (N8).
8. **F8 angenommen (2026-11-30):** bearbeitbare Stufe ~1,15 s auf der
   Referenz (680M) ist bekannte v1-Grenze; das Reference-Gate für „bearbeitbar“
   wird entsprechend angehoben (Spec-Nachtrag + Gate-Wert), testbox bleibt.
9. **Aus der Recherche:** Tempo und Stabilität vor Funktionsmenge;
   aufgeräumte Seitenleiste (keine darktable-artige Modulflut); klare Meldung
   für Nikon HE/HE★ (nicht bearbeitbar, eingebettete Vorschau sichtbar).
10. UI-Texte deutsch mit echten Umlauten; Code-Kommentare deutsch ohne
    Umlaute; Testbeschreibungen deutsch ohne Umlaute.

Rulings zur Spec-Prüfung (2026-11-30):

11. **Fingerabdruck (R1):** bearbeitbar, sobald `Editable` und das Lesen der
    Begleitdatei fertig sind. Fingerabdruck = SHA-256 über die schon im
    Speicher liegende `read_all()`-Kopie (kein zweites Lesen). Mit
    Begleitdatei zuerst Größe vergleichen, Hash, sobald fertig; Abweichung
    nach Nutzeränderung → Banner „Die Bearbeitung gehört evtl. zu einer
    anderen Datei.“ mit „Trotzdem behalten“/„Verwerfen“; der erste Autosave
    wartet auf das Hash-Ergebnis.
12. **F9 (R2)** wird auf CachyTop (Radeon 680M, echte KDE-Sitzung, Bildschirm
    an) mit `LUMEN_DIAG=frames` verifiziert; testbox bleibt headless. Die
    harte UHD-630-Grenze für `core_p95` erzwingt `lumen-bench` in `ci.sh`.
13. **Bench-Frame-Set (R3)** bekommt die Tonkurve (`curve-s`); reißt das auf
    der UHD 630 die 8 ms, ist es ein in N3 zu behebender Fehler.
14. **Kein `dirs` (R4):** eigenes Modul für Daten-/Konfigordner, Linux XDG mit
    Standardpfaden, Windows `FOLDERID_LocalAppData` per `windows-sys`; Tests
    lenken per `LUMEN_DATA_DIR` um.
15. **`.lumen` statt „Edits nur im Katalog“ (R5):** Builder-Entscheidung 4 der
    Desktop-Spec per Nachtrag geändert; N6 importiert `.lumen` und schreibt
    sie weiter. Plugin-Spec: Server-Migration heißt 017 statt 015.
16. **Test-IDs (R6)** = exakte Web-`data-testid`-Namen als AccessKit
    `author_id`.
17. **F8-Warnziel entkoppelt (R7):** `editable_target_ms` explizit je Profil,
    Reference 500 ms, Grenze 1 250 ms.
18. **Drag & Drop unter Wayland (R8):** entschieden: (a) (Manuel 2026-11-30,
    Abschnitt „Drag & Drop unter Wayland (entschieden)“); (c) beim nächsten
    winit-Sprung erneut prüfen.

## Entscheidungen des Spec-Autors (zum Gegenlesen)

Wo die Vorgaben Spielraum ließen:

1. Begleitdatei-Logik als eigene Crate `lumen-sidecar` (für N6 wiederverwendbar).
2. Fingerabdruck = SHA-256 über die ganze Datei, aus der `read_all()`-Kopie auf `lumen-hash` (Ruling 11); Ereignisse `FileSize`/`Fingerprint` in `lumen-raw`.
3. Ausweichdatei benannt nach SHA-256 des kanonischen Pfads; `image.path` nur dort.
4. Konflikt: aktive Sitzung gewinnt, fremder Stand per Knopf als Undo-Schritt übernehmbar.
5. Fremder Fingerabdruck oder defekte Datei: nicht anwenden, `.bak` vor dem Überschreiben.
6. Autosave-Entprellung 1 200 ms wie im Web, zusätzlich bei Fokusverlust.
7. `full: true` und Vollbild behalten, damit der Proxy-Neuaufbau ohne neuen Decode geht.
8. Drag-Proxy immer aktiv, halbe Kante (min. 960), eigene Textur und eigenes Messfenster.
9. Bypass und Tonkurven-Flag in den vorhandenen Uniform-Padding-Feldern (160 Byte bleiben).
10. Vergleich rendert „Vorher“ per Bypass-Render statt statischem Schnappschuss.
11. Auto-Ton/WB und Pipette über asynchronen Readback des entwickelten Bildes.
12. Reference-Gate „bearbeitbar“ = 1 250 ms, Warnziel 500 ms eigenes Feld (Ruling 17).
13. Sektionen heißen wie im Web (Licht, Farbe, Farben (HSL), Tonkurve); HSL-Achse „Farbton“ statt „Hue“.
14. Crop/Masken/Presets/Export-Knöpfe ausgeblendet, nicht ausgegraut.
15. HSL-Regler bekommen Doppelklick-Reset und Regler-Tasten (Web: nicht).
16. Neue Taste Strg+0 (Ansicht zurücksetzen, egui-`zoom_with_keyboard` aus) und F1 (Hilfe).
17. ←/→ ohne Umbruch am Ordnerende; 150 ms Verzögerung nur bei gehaltener Taste.
18. `lumen-raw` bekommt `notify`, `poll()`, `is_finished()`.
19. Wayland-Drag-&-Drop: offen für Manuel, Empfehlung (a) nativ ohne D&D (Ruling 18).
20. `default_fonts` aus, Noto Sans + Mono + Symbols 2 eingebettet; deny-Liste unverändert.
21. Device-Lost: Begleitdateien schreiben, Selbst-Neustart, höchstens einmal je 60 s.
22. Einstellungen in `settings.toml` statt eframe-`persistence`.
23. Test-IDs als AccessKit `author_id` mit exakt den Web-testid-Namen (Ruling 16); neue Namen nur ohne Web-Gegenstück.
24. `apply_external_edit` als neue Aktion (Snapshot, Verlauf bleibt).
25. Masken im Zustand als `MaskInstance` mit IDs, Wire-Umwandlung nur an der Grenze; Vektoren vergleichen die Wire-Form.
26. ←/→ und Esc in `raw_input_hook` vor egui ausgewertet; Fokus-Sperrfilter an Regler, Kurvenpunkt, Split-Balken.
27. Mausrad: ein Zoomschritt je rohem `MouseWheel`-Ereignis; kein Touchpad-Pinch unter Linux (winit 0.30).
28. `RawError`-Texte in `strings.rs` neu formuliert (Umlaute), Details angehängt; `lumen-raw` unverändert.
29. Nur Vulkan/DX12; Software-Adapter laufen mit Info-Banner; GPU-Fehlermeldung immer auch auf stderr.
30. GNOME-Rahmen über winit-Feature `wayland-csd-adwaita-notitle`.
31. `lumen-core`-Feature `schema` für `JsonSchema`; „neuere Version“ gegen „defekt“ über `Value` und Schema-Schlüssel.
32. HSL-Achsen und PV1-Hinweis über `describe`; HSL-Farbpunkte über additives WIT-Feld `swatch`.
33. Web-Wortlaut übernommen: „Wiederherstellen“, „RGB-Histogramm“, „(max 8)“, Split-Balken als Slider, 32 px Rand, stone-950, Speicherfehlertext, kein „Gespeichert“.
