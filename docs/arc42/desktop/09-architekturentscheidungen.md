# 9. Architekturentscheidungen

Dieses Kapitel listet die tragenden Entscheidungen der Phase N (N0 Spike bis N8 Export) als
Architecture Decision Records (ADR). Jede ADR nennt Status, Kontext, Entscheidung,
Konsequenzen und die Quelle. Entscheidungen von Manuel sind als solche markiert; Builder- und
Spec-Autor-Entscheidungen ebenso. Den Überblick, wie die Entscheidungen zusammenwirken, gibt
die [Lösungsstrategie](04-loesungsstrategie.md).

Pfade der Quellen sind relativ zu `docs/arc42/desktop/`.

**Status-Werte.** „Angenommen“ = von Manuel entschieden. „Umgesetzt“ = Builder- oder
Spec-Autor-Entscheidung, im Code umgesetzt. „Angenommen, Bau später“ = entschieden, aber
noch nicht gebaut. Offene Teilpunkte stehen als „offen bei Manuel“ dabei.

## Übersicht

| Nr. | Entscheidung | Meilenstein | Entschieden von | Status |
|---|---|---|---|---|
| [ADR-01](#adr-01-native-rust-app-mit-egui-und-wgpu-statt-tauri) | Native Rust-App mit egui und wgpu statt Tauri | Spec | Manuel | Angenommen |
| [ADR-02](#adr-02-libraw-per-ffi-unter-lgpl-21) | LibRaw per FFI unter LGPL-2.1 | Spec, N0 | Manuel / Builder | Angenommen |
| [ADR-03](#adr-03-openmp-standardmäßig-an-geschaltet-per-umgebungsvariable) | OpenMP standardmäßig an, per Umgebungsvariable | N0, N2 | Builder (Ruling 10) | Umgesetzt |
| [ADR-04](#adr-04-proxy-aus-dem-vollen-decode) | Proxy aus dem vollen Decode | N2, N3 | Manuel (F3, F8) | Angenommen |
| [ADR-05](#adr-05-lumen-core-als-reine-logik-mit-ts-vektoren-als-orakel) | `lumen-core` als reine Logik, TS-Vektoren als Orakel | N1 | Spec / Builder | Umgesetzt |
| [ADR-06](#adr-06-shader-konstanten-per-codegen-aus-lumen-core) | Shader-Konstanten per Codegen | N2 | Builder (Ruling 5) | Umgesetzt |
| [ADR-07](#adr-07-masken-wirkungs-textur-gecacht) | Masken-Wirkungs-Textur (gecacht) | N4 | Manuel (E2 = A) | Angenommen |
| [ADR-08](#adr-08-entrauschen-als-starlet-wavelet-mit-garrote) | Entrauschen als Starlet-Wavelet mit Garrote | N5 | Manuel (1b, 4b, Runde 3 = a) | Angenommen |
| [ADR-09](#adr-09-begleitdatei-lumen-neben-dem-foto) | Begleitdatei `.lumen` neben dem Foto | N3, N6 | Manuel | Angenommen |
| [ADR-10](#adr-10-zentraler-sqlite-katalog-mit-sperre-und-sicherung) | Zentraler SQLite-Katalog mit Sperre und Sicherung | N6 | Manuel / Spec-Autor | Angenommen |
| [ADR-11](#adr-11-inhalts-hash-sha-256-als-hintergrundjob) | Inhalts-Hash SHA-256 als Hintergrundjob | N6 | Spec-Autor | Umgesetzt |
| [ADR-12](#adr-12-katalog-entscheidungen-o1o5) | Katalog-Entscheidungen O1–O5 | N6 | Manuel | Angenommen |
| [ADR-13](#adr-13-gpuscheduler-als-tor-für-hintergrund-submits) | `GpuScheduler` als Tor für Hintergrund-Submits | N6 | Spec-Autor (A18) | Umgesetzt |
| [ADR-14](#adr-14-lupe-cache-sofort-dann-live-nachbarn-vorab-entwickelt) | Lupe: Cache sofort, dann live, Nachbarn vorab entwickelt | N7 | Spec-Autor (A3) | Umgesetzt |
| [ADR-15](#adr-15-nativer-11-zoom-über-die-n8-kachel-naht) | Nativer 1:1-Zoom über die N8-Kachel-Naht | N7 | Manuel (O2, O4) / Builder | Angenommen |
| [ADR-16](#adr-16-presets-lokal-mit-default-json-und-builtin_key) | Presets lokal mit Default-JSON und `builtin_key` | N7 | Manuel (O1 = c) | Angenommen |
| [ADR-17](#adr-17-batch-apply-in-einer-katalog-transaktion) | Batch-Apply in einer Katalog-Transaktion | N7 | Spec-Autor (E2), Manuel (O3 = b) | Angenommen |
| [ADR-18](#adr-18-allokator-feste-mmap-schwelle-16-mib-und-malloc_trim) | Allokator: feste mmap-Schwelle 16 MiB + `malloc_trim` | N7 | Builder (Ruling B) | Umgesetzt |
| [ADR-19](#adr-19-upload-umrechnung-unorm16--half-per-f16c) | Upload-Umrechnung unorm16 → Half per F16C | N7 | Builder (Fix-Runde 4) | Umgesetzt |
| [ADR-20](#adr-20-export-in-kacheln-über-dieselbe-gpu-pipeline) | Export in Kacheln über dieselbe GPU-Pipeline | N8 | Manuel (A, E11) / Spec-Autor | Angenommen, Teile offen |
| [ADR-21](#adr-21-export-schreibt-nie-über-vorhandene-dateien) | Export schreibt nie über vorhandene Dateien | N8 | Spec-Autor (E8, E17–E21) | Umgesetzt, Teile offen |
| [ADR-22](#adr-22-plugin-system-wasm-komponenten--wgsl-passes--native-stufe) | Plugin-System: WASM + WGSL-Passes + native Stufe | Plugin-Spec | Manuel | Angenommen, Bau später |
| [ADR-23](#adr-23-lumen-bench---gate-statt-criterion-als-abnahme) | `lumen-bench --gate` statt criterion als Abnahme | N2 | Builder (Ruling 12) | Umgesetzt |
| [ADR-24](#adr-24-alle-aktionen-als-befehle-über-den-commandbus-seitenleiste-aus-paneldesc) | Alle Aktionen über den `CommandBus`, Seitenleiste aus `PanelDesc` | N3 | Plugin-Spec / N3-Spec | Umgesetzt |
| [ADR-25](#adr-25-test-ids--web-data-testid-als-accesskit-author_id) | Test-IDs = Web-`data-testid` als AccessKit-`author_id` | N3 | Manuel | Angenommen |
| [ADR-26](#adr-26-app-spricht-mit-dem-katalog-nur-über-den-port-catalogport) | App spricht mit dem Katalog nur über den Port `CatalogPort` | N6 | Builder (Plan-Ruling 3) | Umgesetzt |
| [ADR-27](#adr-27-installer-startet-ohne-adminrechte-uac-nur-für-für-alle) | Installer startet ohne Adminrechte, UAC nur für „Für alle“ | N11 | Manuel (Spec) / Builder (Spike) | Umgesetzt, UAC-Abnahme offen |
| [ADR-28](#adr-28-menü-unter-lupe-und-vergleich-nach-positivliste) | Menü unter Lupe und Vergleich nach Positivliste | N11 | Spec / Builder (Task 7) | Umgesetzt |
| [ADR-29](#adr-29-schärfe-urteil-aus-dem-größten-scharfen-bereich-mit-messversion) | Schärfe-Urteil aus dem größten scharfen Bereich, mit Messversion | N11 | Spec / Builder (Task 8, vorläufig) | Umgesetzt, Kalibrierung offen |

---

## ADR-01 Native Rust-App mit egui und wgpu statt Tauri

**Status.** Angenommen.

**Kontext.** Der Web-Editor zwingt zum Hochladen jedes RAW (25–60 MB). Drei Wege wurden
ausgearbeitet und begutachtet: A · Tauri + React/WebGL, B · Tauri + Rust/wgpu-Pipeline,
C · native Rust-App (egui + wgpu). A und B hängen unter Linux an WebGL in WebKitGTK
(NVIDIA-DMABUF, Software-Fallback, kopierende IPC).

**Entscheidung.** C, native Rust-App mit eframe/egui und wgpu. Manuel: „es muss unter
Linux sehr performant sein.“ egui statt iced (API in Bewegung) und Slint (eigene DSL,
GPLv3 bzw. kommerziell). N3 setzt die App als neue Crate `app/lumen` auf; der Spike
`spikes/ui-proto` bleibt Referenz.

**Konsequenzen.**
- Beste Latenz, kein WebView, eine Pipeline für Vorschau und Export.
- UI komplett neu (~20 % Wiederverwendung als Spezifikation), geschätzt 4–6 Monate.
- egui 0.37 bricht API pro Minor; Quellen lesen statt Web-Beispiele.
- Keine macOS-Version in v1.

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„Ansätze“ und „Entscheidungen des Builders“ 1;
[N0-Ergebnis](../../superpowers/specs/2026-11-27-n0-spike-results.md) S1/S4/S5;
[N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md), „Ansätze“.

## ADR-02 LibRaw per FFI unter LGPL-2.1

**Status.** Angenommen.

**Kontext.** Der Look bestehender Presets darf sich nicht ändern (Anti-Ziel). Der Web-Editor
dekodiert mit libraw-wasm. LibRaw ist dual LGPL-2.1/CDDL-1.0 lizenziert; CDDL ist laut FSF
GPL-inkompatibel.

**Entscheidung.** LibRaw 0.22 vendored, statisch gebaut (`cc` + `bindgen`) als `libraw-sys`,
mit den Einstellungen von `RAW_DECODE_SETTINGS` (Kamera-WB, sRGB, Auto-Helligkeit
`autoBrightThr` 0.005, 16 bit). LibRaw statt rawler (Builder-Entscheidung 2). Lizenz:
LGPL-2.1 (Manuel, 2026-11-27).

**Konsequenzen.**
- Gleicher Look wie im Web (N0 S3: Parität MAE ≤ 6/65535).
- LibRaw ist Git-Submodule; bindgen braucht libclang mit Resource-Headern.
- Nikon HE/HE★ dekodiert LibRaw 0.22.3 nicht. Manuel fotografiert verlustfrei; HE/HE★ ist
  kein v1-Ziel (Kandidat für ein Decoder-Plugin).

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„Rahmenbedingungen“ und „lumen-raw“;
[N0-Ergebnis](../../superpowers/specs/2026-11-27-n0-spike-results.md), S3, „Was Manuel
entscheiden muss“ 6, „Nachtrag: Z6III HE/HE★“.

## ADR-03 OpenMP standardmäßig an, geschaltet per Umgebungsvariable

**Status.** Umgesetzt.

**Kontext.** Im Spike verfehlte der volle Decode des Z6III das Ziel < 1,5 s (1 757 ms, S3
gelb). Mit OpenMP sank er auf 0,89 s (680M); Fuji X-Trans von ~8,5–10,6 s auf ~2,6 s. Ein
Cargo-Feature als Standard ließe sich über `workspace = true` nicht zuverlässig abschalten.

**Entscheidung.** OpenMP ist Standard, ohne Cargo-Features. `libraw-sys/build.rs` liest
`LUMEN_OPENMP` (unset/1 = an, 0 = aus). Linux linkt System-`libgomp`. Windows (MSVC) braucht
`LUMEN_LIBOMP_DIR` mit der LLVM-`libomp`; ohne bricht der Build ab, statt still `libomp140`
zu linken. Thread-Deckel je Decode über `TaskCx::max_threads`.

**Konsequenzen.**
- S3 grün; Bedingung des Go für N1.
- `libomp.dll` wird unter Windows mit ausgeliefert.
- Unter OpenMP waren zwei Half-Decodes einer X-Trans-Datei nicht bitgleich. Seit F3 (Proxy
  aus dem vollen Decode, ADR-04) ist der volle Decode auch auf X-Trans bitgleich
  (`lumen-raw/tests/staged.rs`, `proxy_aus_vollem_decode`).

**Quelle.** [N0-Ergebnis](../../superpowers/specs/2026-11-27-n0-spike-results.md), „Nachtrag:
LibRaw mit OpenMP“, „Nachtrag: OpenMP unter Windows“;
[Plan N2](../../superpowers/plans/2026-11-29-n2-raw-gpu.md), Ruling 10;
[N2-Ledger](../../superpowers/plans/2026-11-29-n2-ledger.md), Task 8.

## ADR-04 Proxy aus dem vollen Decode

**Status.** Angenommen.

**Kontext.** Die Desktop-Spec sah Stufe 2 als `half_size`-Decode vor. Der `half_size`-Proxy
wich bis 84/255 bzw. mittleres ΔE2000 bis 6,4 vom vollen Decode ab (2×2-Binning statt AHD,
andere Auto-Helligkeit) und verfehlt damit die Golden-Toleranz.

**Entscheidung.** Qualität vor Tempo (Manuel F3): Stufe 2 = voller Decode, dann
`box_downscale` auf die Proxy-Kante (`proxy_long_edge(Anzeige, DPR)`, max. 2560). Stufe 3
liefert dieselben Pixel ohne zweiten Decode. Der Proxy wird nie gegen den vollen Decode
getauscht. F8 (Manuel, 2026-11-30): „bearbeitbar“ mit ~1,15 s auf der Referenz ist eine
bekannte v1-Einschränkung; Reference-Gate 1 250 ms, testbox 2 000 ms, „Ziel < 0,5 s“ bleibt
Warnung.

**Konsequenzen.**
- Der Proxy bleibt in der Golden-Toleranz und gleicht dem verkleinerten vollen Decode
  (`lumen-gpu/tests/proxy_parity.rs`).
- Das ursprüngliche Ziel „bearbeitbar < 1 s“ ist auf der Referenz nicht erreicht.

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„Leistungsziele“ (Nachträge N2, N3) und „lumen-raw“ (Nachtrag N2);
[N2-Ledger](../../superpowers/plans/2026-11-29-n2-ledger.md), Task 8.

## ADR-05 `lumen-core` als reine Logik mit TS-Vektoren als Orakel

**Status.** Umgesetzt.

**Kontext.** Presets, YAML und Edit-State müssen zwischen Web und Desktop gleich bleiben.
Die Logik (Tonemap, Tonkurve, Transform, Linse, Auto-Ton, Profilgruppen, Tasten) liegt im
TS-Frontend.

**Entscheidung.** Alle reinen Module aus `frontend/src/{editor,library}` werden 1:1 nach
`lumen-core` portiert (kein I/O, kein GPU). Der TS-Code ist das Orakel: `pnpm vectors`
erzeugt JSON-Vektoren aus den echten TS-Funktionen, je Modul prüft ein Rust-Test dagegen,
`LUMEN_VECTORS_CHECK=1` scheitert bei Drift. Datendateien bleiben bis N9 an ihrem Ort
(`backend/schemas/`, `infra/lensfun/`) und kommen per `include_str!` (Builder-Ruling 1). Nachtrag N9:
Dateien liegen jetzt in `schemas/`, das TS-Orakel ist entfernt, die Vektoren sind eingefroren.

**Konsequenzen.**
- Abweichungen fallen als Vektor-Fehler auf, nicht erst im Bild.
- TS-Logik ändern heißt Vektoren neu schreiben (auf testbox) und Rust nachziehen.
- Fixture-Budget 2 MiB ist fast voll.
- JS-Zahlensemantik nur über `lumen_core::js`.

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„lumen-core“ mit Nachtrag N1; [Plan N1](../../superpowers/plans/2026-11-28-n1-lumen-core.md).

## ADR-06 Shader-Konstanten per Codegen aus `lumen-core`

**Status.** Umgesetzt.

**Kontext.** Im Web leben Konstanten (Masken-Limits, HSL-Gains, Tonemap, `DISTORTION_GAIN`,
`VIGNETTE_GAIN`) doppelt in TS und als GLSL-Literal, abgesichert nur durch Sync-Tests.

**Entscheidung.** `lumen-gpu` hängt an `lumen-core`. `develop_wgsl()` = generiertes Prelude
(`const NAME: f32 = …;`) + `develop.wgsl`, das diese Konstanten nicht selbst deklariert. Der
PV1-Block ist als insta-Snapshot eingefroren (Ruling 5).

**Konsequenzen.**
- Die Klasse der Sync-Fehler entfällt; der Text-Sync-Test `wgsl_sync.rs` ist weg.
- `develop.wgsl` allein ist kein gültiges Modul.
- Prüfung über `lumen-gpu/tests/wgsl_codegen.rs`.

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„lumen-gpu“, Nachtrag N2 (Ruling 5).

## ADR-07 Masken-Wirkungs-Textur (gecacht)

**Status.** Angenommen.

**Kontext.** Das harte Gate `edit_p95` (Linse + 1 Verlauf + 1 Radial) lag nach der Leiter
der Gegenmaßnahmen bei 9,21 ms schlechtester / 8,89 ms Mittel. Masken kosteten ~1,1 ms je
Frame; ein Geometrie-Pass (Ansatz D) sparte nichts.

**Entscheidung.** Manuel E2 = A (2026-12-02): Ansatz C′. Ein eigener Pass `mask-effect`
rendert `Σ m·local` in eine `Rgba16Float`-Textur (Bindung 8), nur bei Cache-Fehlschlag
(Schlüssel: Zielgröße, gepackte Masken, UV-Matrix). Develop liest je Pixel einen Wert.
`edit_p95`-Grenze < 8,8 ms (+10 %).

**Konsequenzen.**
- Reglerzug mit Masken kostet nur noch das Lesen.
- LRU mit 2 Einträgen (voll + Drag-Proxy); Cache leert sich bei Geräteverlust und OOM.
- Linse/Vignette lösen keinen Pass aus.

**Quelle.** [N4-Spec](../../superpowers/specs/2026-12-01-n4-geometry-masks-design.md),
Ansatz-Tabelle, „Nachtrag E2“, „Masken-Wirkungs-Textur“.

## ADR-08 Entrauschen als Starlet-Wavelet mit Garrote

**Status.** Angenommen.

**Kontext.** Der Web-Editor entrauscht mit einem 3×3-Bilateral. Für N5 sollte das Ergebnis
deutlich besser werden, ohne die Frame-Gates zu reißen.

**Entscheidung.** Manuel 1b: Entrauschen neu als lineares, unverkleinertes À-trous-Wavelet
(B3-Spline, „Starlet“) mit kalibrierter nicht-negativer Garrote und kantengeführter
Chroma-Schwelle; drei Regler Luminanz, Farbe, Detail (5a). 4b: ersetzt überall, keine
Prozessversion 3. Rauschmodell auf der CPU (`estimate_noise(img, 2)`), nach Spike-Runde 3 = a
ein sigma je Klasse, Stufe i = `sigma · k_i`, kein Stufenmodell, keine sigma-Karte. Als
Vorpass mit Cache (`denoised`, `Rgba16Float`).

**Konsequenzen.**
- Alte Web-Bearbeitungen mit `noiseReduction > 0` sehen nach dem Import (N9) anders aus.
- Neue harte Gates `denoise_drag_ms` ≤ 16, `denoise_proxy_ms` ≤ 114, `detail_p95` < 9,6 ms.
- Ziehen an den Reglern rendert auf einem 960er-Ziehbild.
- Golden `noise-max` ist dauerhaft „ersetzt“.

**Quelle.** [N5-Spec](../../superpowers/specs/2026-12-04-n5-detail-design.md), „Entscheidungen
von Manuel“ und „nach dem Spike“, „Entrauschen (neu)“.

## ADR-09 Begleitdatei `.lumen` neben dem Foto

**Status.** Angenommen.

**Kontext.** Ursprünglich sollten Edits nur im Katalog liegen (Builder-Entscheidung 4). Der
Katalog kam aber erst mit N6; N3 musste Bearbeitungen schon vorher behalten.

**Entscheidung.** Manuel (Nachtrag N3): `<exakter Dateiname>.lumen` neben dem Foto, offenes
JSON (`lumenSidecar: 1`, `image` mit SHA-256-Fingerabdruck, `editState`), Schema
`schemas/lumen-sidecar.schema.json`. Nie `.xmp` für Edits. Ab N6 ist der Katalog zur Laufzeit
die Quelle, die Begleitdatei die portable Kopie; beide werden bei jedem Speichern
geschrieben.

**Konsequenzen.**
- Bearbeitungen wandern mit dem Ordner und überleben einen Katalogverlust.
- Regeln gegen Datenverlust: neuere Version nie überschreiben, defekt → `.bak`,
  Ausweichordner bei nicht beschreibbarem Ordner, nie beim bloßen Öffnen schreiben.
- Watcher-Ereignisse eigener Schreibvorgänge müssen erkannt werden (A61).

**Quelle.** [N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md),
„Begleitdatei `.lumen`“; [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
„Begleitdatei `.lumen` und Katalog“.

## ADR-10 Zentraler SQLite-Katalog mit Sperre und Sicherung

**Status.** Angenommen.

**Kontext.** Alternativen waren ein Katalog je Ordner (schreibt in Fotoordner und auf
Karten) und nur Begleitdateien mit Index im Speicher (jeder Start liest 10 000 Dateien).

**Entscheidung.** Ein zentrales SQLite (`rusqlite` bundled, WAL). Exklusive Sperre
`catalog.lock` per `File::try_lock` (zweite Instanz = Fehlerseite). Eigene Migrationen über
`PRAGMA user_version` (A3): höhere Version wird nie geöffnet, vor jeder Migration
`VACUUM INTO` als Sicherung. Zusätzlich höchstens einmal je 24 h beim sauberen Schließen
(Ruling 11, von Manuel angenommen). Die letzten 3 Sicherungen bleiben. `application_id`
0x4C554D4E schützt fremde Dateien. Ein Schreiber-Thread `lumen-catalog-w`.

**Konsequenzen.**
- Filter und Sortierung als SQL, ein Backup-Ziel.
- Tägliche Sicherung gemessen 21,8–22,6 ms bei 10 000 Bildern.
- Pfade müssen Laufwerkswechsel überleben (Volumes, offline statt „fehlt“).

**Quelle.** [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md), „Katalog-Speicher“,
„Migrationen“, „Start, Katalog öffnen, Migration“, Nachtrag Ruling 11.

## ADR-11 Inhalts-Hash SHA-256 als Hintergrundjob

**Status.** Umgesetzt.

**Kontext.** Der Katalog braucht einen Inhalts-Hash für Verschieben und Duplikate. testbox
ohne SHA-NI schafft ~300 MB/s; ein Hash im Importpfad würde den Import blockieren. BLAKE3
wäre schneller, aber ein zweiter Fingerabdruck neben dem `.lumen`-SHA-256.

**Entscheidung.** Identität = Volume + relativer Pfad. SHA-256 über die ganze Datei als
Hintergrundjob; beim Kamera-Import im selben Kopier-Durchgang.

**Konsequenzen.**
- Import sofort bedienbar; Begleitdateien bleiben zuordenbar.
- Verschieben wird erst nach fertigem Hash erkannt.

**Quelle.** [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md), „Identität eines
Bildes und Inhalts-Hash“.

## ADR-12 Katalog-Entscheidungen O1–O5

**Status.** Angenommen.

**Kontext.** Fünf offene Fragen der N6-Spec, von Manuel am 2026-12-05 beantwortet.

**Entscheidung.**
- **O1 = b:** XMP lesen immer; schreiben nur `xmp:Rating`/`xmp:Label` nach `<base>.xmp`,
  Einstellung `import.xmp_write` Standard an. Nie `<name>.xmp` (darktable), nie andere
  Felder, nie auf Karten-Volumes, nie bei unerwarteter Struktur.
- **O2 = a:** „Entfernen“ nimmt nur aus dem Katalog; Datei, `.lumen`, `.xmp` bleiben.
- **O3 = b:** Auswahl erweitert (Strg+A, Umschalt+Klick/Pfeil, Strg+Klick, Esc).
- **O4 = a:** `notify` mit engen Lizenzausnahmen in `deny.toml` (`notify` CC0-1.0,
  `xxhash-rust` BSL-1.0).
- **O5 = a:** Raster zeigt für unbearbeitete RAWs die eingebettete Kamera-Vorschau.

**Konsequenzen.**
- Neben bewerteten RAWs kann eine neue `<base>.xmp` entstehen (Lockerung der N3-Regel).
- N6 fasst keine Originale an.
- Unbearbeitete RAWs zeigen bis zur ersten Bearbeitung den Kamera-Look; die Lupe springt
  beim ersten Ansehen auf den Lumen-Look (siehe ADR-14).

**Quelle.** [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md), „Entscheidungen
Manuel“ 10–14.

## ADR-13 `GpuScheduler` als Tor für Hintergrund-Submits

**Status.** Umgesetzt.

**Kontext.** Hintergrundarbeit (Vorschaubilder, später Export und Plugins) darf Regler nie
unter 60 Hz drücken. Die Plugin-Spec beschreibt einen Submitter-Thread für alle Submits;
eframe reicht seine Command-Buffer aber auf dem UI-Thread ein.

**Entscheidung.** A18: Der interaktive Pfad bleibt. `lumen_gpu::sched::GpuScheduler` ist nur
ein Tor für Hintergrund-Submits: ≤ 4 ms vorhergesagt je Submit, höchstens einer in Arbeit,
Pause 250 ms nach jeder interaktiven Edit-Änderung, Budget
`min(4 ms, 16,7 ms − interaktiv_p95 − 2 ms)`. Zu teure Aufträge lehnt er mit
`ERR_TOO_EXPENSIVE` ab.

**Konsequenzen.**
- `ThumbRenderer` und `ExportRenderer` teilen Gerät und Queue mit eframe.
- Export-Kacheln werden verkleinert, wenn ein Pass das Budget sprengt (ADR-20).
- Gates G9 `bg_core_p95` und `export_bg_core_p95` prüfen Frames unter Hintergrundlast.

**Quelle.** [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md), „GPU-Scheduler
(minimal für N6)“; [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md),
„Entscheidungen Manuel“ 7.

## ADR-14 Lupe: Cache sofort, dann live, Nachbarn vorab entwickelt

**Status.** Umgesetzt.

**Kontext.** Blättern in der Lupe soll ohne sichtbare Wartezeit gehen. Nur Cache-Vorschau
zeigt den Kamera-Look; immer live entwickeln wartet je Bild auf den Decode.

**Entscheidung.** A3: zuerst das Cache-Bild, dann live entwickelt; Nachbarn werden vorab
dekodiert **und** vorab entwickelt, damit Blättern nur eine fertige Textur tauscht. Eigene
Threads `lumen-loupe-open` (Decode) und `lumen-loupe-prep` (Upload, sigma, Kachel-Schnitt).
Die Editor-Sitzung gibt ihr `Full` ab, solange Lupe oder Vergleich offen sind.

**Konsequenzen.**
- Unbearbeitete RAWs springen beim ersten Ansehen vom Kamera-Look zum Lumen-Look.
- Speicherbudget: `cpu_peak_mb` 738 < 850 mit ruhender Editor-Sitzung.
- Neues Gate `prefetch_render_ms` (Grenze 40 ms auf beiden Profilen).

**Quelle.** [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Ansatz A,
„Gemessene Grenzen“, „Umsetzung Task 16“.

## ADR-15 Nativer 1:1-Zoom über die N8-Kachel-Naht

**Status.** Angenommen.

**Kontext.** Der Editor skaliert ab 100 % den Proxy hoch. Echter 1:1 in voller Größe mit
Entrauschen bräuchte ≈ 1,2 GB VRAM auf der UHD 630. N8 braucht für den Export ohnehin
gekachelte Quellausschnitte mit Rand.

**Entscheidung.** B3: nur den Quellausschnitt hochladen, den der sichtbare Bereich plus Rand
braucht, und genau diesen Bereich entwickeln. In der Umsetzung über die N8-Naht statt eines
eigenen `ViewWindow`: Kachel = `RenderRef { src_size, window: source_window(…), out_size,
out_tile }` + `Developer::render_uncached_ref`, Kachelplan `zoom_tile_plan`. Manuel O2 = a:
1:1 = ein Bildpixel je physischem Bildschirmpixel. O4 = a: nativer 1:1 nur in der Lupe.

**Konsequenzen.**
- Kosten in der Größenordnung des Proxys; Verschieben im gerenderten Bereich kostet keinen
  Pass.
- Eine Code-Strecke für Zoom und Export; Kachel-Parität nach N8-Regel.
- Der Editor zeigt ab 100 % „Vorschau“ und bietet „In der Lupe 1:1 prüfen“.

**Quelle.** [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Ansatz B,
„Entscheidungen Manuel“ 7 und 9, „Weitere Abweichungen und Festlegungen“.

## ADR-16 Presets lokal mit Default-JSON und `builtin_key`

**Status.** Angenommen.

**Kontext.** Die 20 Default-Presets lebten bisher nur in `backend/app/auth.py`. Die App
braucht sie ohne Server; spätere Versionen sollen neue Defaults nachtragen, ohne Nutzer-
Änderungen zu überschreiben.

**Entscheidung.** C3 (Manuel O1 = c): neue Datei `backend/schemas/default-presets.json`
(Builder-Ruling 1, wandert mit N9 nach `schemas/`) mit stabilen Schlüsseln und
`versionAdded`. Beim ersten Katalogstart angelegt als normale, änderbare Presets in der
Tabelle `presets` (Migration `002_presets.sql`) mit `builtin_key`. Spätere Versionen tragen
nur neue Defaults nach; gelöschte bleiben gelöscht (`preset_builtin_tombstones`), geänderte
werden nie überschrieben. Ein Backend-Sync-Test vergleicht JSON und `auth.py`.

**Konsequenzen.**
- Smart-Suggestion findet ihr Preset per `builtin_key`, Umbenennen bricht sie nicht.
- `auth.py` bleibt unverändert bis N9.

**Quelle.** [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Ansatz C,
„Default-Presets: Datenquelle“, „Entscheidungen Manuel“ 6.

## ADR-17 Batch-Apply in einer Katalog-Transaktion

**Status.** Angenommen.

**Kontext.** Der Web-Client schrieb in 200er-Teilen mit Teilerfolg. Lokal gibt es kein
Limit, aber Begleitdateien müssen zum Katalog passen.

**Entscheidung.** E2: alle neuen Stände vorab rechnen und prüfen, dann eine
Katalog-Transaktion, die je Bild auch eine Zeile `pending_writes('sidecar')` anlegt; die
`.lumen`-Dateien schreibt danach der N6-Abarbeiter. Manuel O3 = b: Rückgängig der letzten
Anwendung per Toast (8 s) und Menü ohne Zeitgrenze (`batch_undo`, `batch_undo_items`).

**Konsequenzen.**
- Alles oder nichts, wie der Server (`applied == total`).
- Nach einem Absturz zwischen COMMIT und Dateischreiben geht keine Begleitdatei verloren.
- Keine allgemeine Katalog-Undo-Historie.
- Gate `batch_apply_1000_ms` (testbox 1 500, reference 600).

**Quelle.** [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Ansatz E,
„Entscheidungen Manuel“ 8, „Gemessene Grenzen“.

## ADR-18 Allokator: feste mmap-Schwelle 16 MiB und `malloc_trim`

**Status.** Umgesetzt.

**Kontext.** glibc hebt mmap- und Trim-Schwelle dynamisch an (bis 32 MiB). Freie Blöcke
bleiben dann in den Arenen der ~30 Threads resident; die CPU-Spitze mit offener Lupe lag
über dem Budget von 850 MB.

**Entscheidung.** Ruling B: `lumen_raw::alloc::configure()` setzt die mmap-Schwelle fest auf
16 MiB (nur Linux/glibc) als erste Zeile in `main` von App **und** `lumen-bench`.
`trim()` (`malloc_trim(0)`) nach jedem vollen Decode und beim Schließen von Lupe/Vergleich
(Kurzläufer `lumen-trim`). Ein gesetztes `GLIBC_TUNABLES` mit malloc-Parametern hat Vorrang.

**Konsequenzen.**
- Gemessen 743/744 MB (≤ 850); einzige Variante mit Marge.
- Gates messen die ausgelieferte Konfiguration.
- Trim-Schwelle 16 MiB oder mmap 32 MiB verlangsamten `sharpness_ms`; Änderungen verlangen
  neue Messungen (Diag, BENCH5, Katalog).

**Quelle.** [N7-Ledger](../../superpowers/plans/2026-12-05-n7-ledger.md), Task 16 Fix-Runde 2;
[N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), „Umsetzung Task 16“;
`desktop/crates/lumen-raw/src/alloc.rs`.

## ADR-19 Upload-Umrechnung unorm16 → Half per F16C

**Status.** Umgesetzt.

**Kontext.** `prefetch_render_ms` hatte Ausreißer bis 46,96 ms (rot). Ursache: intel_pstate/HWP
senkt den Kerntakt nach dem GPU-Warten auf ~2 GHz; die Umrechnung dauert dann 21–23 statt
7,5 ms. Parallele Umrechnung mit 4 Threads verschlechterte p95.

**Entscheidung.** Fix-Runde 4: Umrechnung per F16C mit Laufzeiterkennung (avx2 + fma + f16c),
Rundung zum Ungeraden, `v * (1/65535)` statt Division. LUT als Rückfall. Gilt für alle
Uploads (Proxy, `upload_window`, Vorschaubild, Export-Kachel).

**Konsequenzen.**
- Bitgleich zur LUT für alle 65 536 Werte (Test).
- `prefetch_render_ms` schlechtester von 5 = 34,71 ms (Grenze 40), Marge ~5 ms.
- Keine parallele Umrechnung im Upload (Ruling Fix-Runde 3).

**Quelle.** [N7-Ledger](../../superpowers/plans/2026-12-05-n7-ledger.md), Task 16 Fix-Runden 3
und 4; [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), „Umsetzung
Task 16“.

## ADR-20 Export in Kacheln über dieselbe GPU-Pipeline

**Status.** Angenommen; offen bei Manuel: 0,1-%-Toleranz auf Software-Adaptern, Reference-`export_ms` ungemessen.

**Kontext.** Export soll in voller Auflösung über dieselbe Pipeline laufen wie die Vorschau.
Ganze Quellen auf der GPU (mit Entrauschen) sprengen den Speicher; Hintergrund-Submits
müssen unter dem Scheduler-Budget bleiben.

**Entscheidung.** Manuel A (2026-12-11): Dialog mit drei Vorgaben (Web, Voll, TIFF 16).
E4: Kacheln immer. `ExportRenderer` rendert Ausgabe-Kacheln (Start 1024, Halbieren bei
`Admit::TooBig`/OOM bis `EXPORT_TILE_MIN`); je Kachel `source_window` plus
`EXPORT_TILE_BORDER` 64 Texel (Starlet 62 + Detail-Cache 2). Auflösungsabhängiges bezieht sich
auf ganze Quelle bzw. Ausgabe (`RenderRef`). Readback `Rgba16Float` → u16. E11 (Manuel
2026-12-12): Entrauschen im Export unverändert N5-Modell. E5: Verkleinern in sRGB-Werten.

**Konsequenzen.**
- Begrenzter Speicher auch bei großen Sensoren; eine Code-Strecke für Export und Lupen-Zoom.
- Parität Kachel gegen ganzes Bild: Anteil Werte > 1/255 ≤ 0,01 %, je Kachelkante höchstens 2;
  auf Software-Adaptern 0,1 % (Bestätigung durch Manuel offen).
- TIFF 16 hat effektiv ~11 Bit (E13).
- testbox `export_ms` nur Bericht; reference hart < 3 000 ms, noch ungemessen.

**Quelle.** [N8-Spec](../../superpowers/specs/2026-12-11-n8-export-design.md), „Ansätze“,
„Render in Kacheln“, „Entscheidungen des Spec-Autors“, „Nachtrag Umsetzung“.

## ADR-21 Export schreibt nie über vorhandene Dateien

**Status.** Umgesetzt; offen bei Manuel: Kartenwurzeln nur aus dem Katalog, Nutzerordner `Export` (E17).

**Kontext.** Ein Stapel-Export darf keine Dateien zerstören und keine halben Dateien
hinterlassen. Exporte sollen nicht von selbst im Katalog landen.

**Entscheidung.**
- E8: nie überschreiben, Kollision = `-2`, `-3`.
- E20: Temp-Datei `.lumen-<hex>.lumen-tmp` im Zielordner (ältere Reste
  `.<stamm>.<hex>.lumen-tmp` werden mit aufgeräumt), dann `RENAME_NOREPLACE`, Rückfall harter
  Link, zuletzt Platzhalter per `create_new` + `rename`.
- E19: ein fehlender fester Zielordner wird nie angelegt.
- E17: Ordner namens `Export` unterhalb einer Katalogwurzel betreten Import, Watcher und
  Abgleich nie.
- E15: fester Zielordner auf einer erkannten Karte wird abgelehnt.

**Konsequenzen.**
- Inhalt erscheint nie halb; im letzten Rückfall kann bei einem Absturz eine leere Datei
  unter dem Endnamen bleiben.
- Ein Nutzerordner `Export` unterhalb einer Wurzel wird ebenfalls nie importiert.
- Kartenwurzeln kommen nur aus dem Katalog (Entscheidung offen bei Manuel).

**Quelle.** [N8-Spec](../../superpowers/specs/2026-12-11-n8-export-design.md), „Entscheidungen
des Spec-Autors“, „Nachtrag Final-Review“, „Nachtrag Umsetzung“;
`desktop/crates/lumen-export/src/write.rs` (`write_new_in`, `is_own_temp`).

## ADR-22 Plugin-System: WASM-Komponenten + WGSL-Passes + native Stufe

**Status.** Angenommen, Bau später (N11).

**Kontext.** Lumen soll erweiterbar sein (eigene Decoder, eigene Rauschminderung). Plugins
kommen später von Fremden; Fotoordner enthalten private Daten. Untersucht: native DLL,
WASM-Komponenten, Skriptsprache, eigener Prozess.

**Entscheidung.** Manuel (2026-11-28): WASM-Komponenten (wasmtime + WIT) als Standard,
WGSL-Passes als einziger Weg in den Live-Pfad, native C-ABI nur im Entwicklermodus. Kein
Host in N0–N10, nur Nähte; Bau in N11. Oberfläche bleibt deklarativ und vom Host
gezeichnet.

**Konsequenzen.**
- Spec-Beispiele, Code und WIT müssen gemeinsam geändert werden (Sync-Tests lesen die Spec).
- `GpuScheduler` und `CpuBudget` sind schon die Grundlage für Plugin-Budgets.
- Plugin-Crates `lumen-plugin-manifest`, `lumen-plugin-api` existieren ohne Host.

**Quelle.** [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md),
„Ansätze“, „Entscheidungen Manuel (2026-11-28)“.

## ADR-23 `lumen-bench --gate` statt criterion als Abnahme

**Status.** Umgesetzt.

**Kontext.** Die Leistungsziele sind Abnahmekriterien. `criterion` liefert kein Pass/Fail und
keine GPU-Zeitstempel.

**Entscheidung.** Ruling 12: ein eigenes Werkzeug `lumen-bench --gate testbox|reference` mit
Exit 1 bei verfehltem Ziel. testbox 300 / 2 000 / 3 000 ms und `core_p95` < 8 ms hart.
Decode-Grenzen über den Median aus 5 Läufen, ein Fehlschlag wird einmal wiederholt.
„Ziel < 0,5 s“ für „bearbeitbar“ ist nur eine Warnung.

**Konsequenzen.**
- Jeder Meilenstein ergänzt eigene harte Gates (N4 `edit_p95`, N5 `detail_p95`, N8
  `export_bg_core_p95` usw.); die Liste steht in
  [Qualitätsanforderungen](10-qualitaetsanforderungen.md).
- Frame-Gates zählen nur auf Hardware mit Zeitstempeln. Ohne `--allow-software` ist ein
  Software-Adapter ein FEHLER, mit dem Schalter ein gezählter SKIP.
- `ci.sh` macht einen Lauf mit `--retry-red-frames`; ein rotes Frame-Gate zählt nur rot, wenn
  auch die Wiederholung rot ist.

**Quelle.** [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
„lumen-gpu“, Nachtrag N2 (Ruling 12); `desktop/tools/bench/src/gate.rs`
(`frame_skips`, `frame_pruefen`); `CLAUDE.md`, Abschnitt „Benchmark-Gate“.

## ADR-24 Alle Aktionen als Befehle über den `CommandBus`, Seitenleiste aus `PanelDesc`

**Status.** Umgesetzt.

**Kontext.** Plugins sollen später Befehle, Menüeinträge, Tasten und Panels beitragen. Die
Plugin-Spec weist N3 dafür Nahtstellen zu. Eingebautes und Plugins sollen denselben Weg gehen.

**Entscheidung.** Befehlsbus in `commands.rs`: Alle eingebauten Aktionen aus Werkzeugleiste,
Menü und Tasten laufen als `builtin.*`-Befehl darüber. Die Tastentabelle
`lumen_core::editor::keys::BINDINGS` ist die einzige Quelle, auch für den Hilfedialog. Die
eingebauten Sektionen der Seitenleiste sind `PanelDesc`-Daten (`builtin_panels.rs`) und werden
von einem `DeclarativePanel` gezeichnet. Menüleiste mit leerem „Plugins“-Menü.

**Konsequenzen.**
- Plugins brauchen später keinen zweiten Weg für Befehle und Panels.
- Bearbeitungsbefehle tragen das nur für `builtin.*` geltende Flag `needs_editable`.
- Die Bibliothek (N6) nutzt feste Blöcke statt `PanelDesc`.

**Quelle.** [N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md),
„Plugin-Nahtstellen“; [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md);
`CLAUDE.md`, Abschnitt „App `app/lumen` (N3)“.

## ADR-25 Test-IDs = Web-`data-testid` als AccessKit-`author_id`

**Status.** Angenommen.

**Kontext.** Die App braucht stabile Test-IDs für kittest-Szenarien und Barrierefreiheit über
AccessKit. Die Web-App hat bereits `data-testid` als stabile Test-API.

**Entscheidung.** Manuel (2026-11-30): Jedes bedienbare Element bekommt eine feste ID mit
exakt dem Namen seiner Web-`data-testid`, gesetzt als AccessKit-`author_id`. Das Label bleibt
deutscher Klartext für Screenreader. Neue Namen nur ohne Web-Gegenstück (z. B. N6
`card-detected-import`, `source-card-{n}`).

**Konsequenzen.**
- Alle IDs als Konstanten in `app/lumen/src/ui/ids.rs`; `tests/ui_ids.rs` prüft die
  Vollständigkeit.
- Tests suchen über die `author_id` im kittest-Baum.

**Quelle.** [N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md),
„Barrierefreiheit“; `CLAUDE.md`, Abschnitt „App `app/lumen` (N3)“.

## ADR-26 App spricht mit dem Katalog nur über den Port `CatalogPort`

**Status.** Umgesetzt.

**Kontext.** Die Bibliothek soll in kittests ohne echte SQLite-Datei, Watcher und Threads
prüfbar sein. Der Katalog arbeitet asynchron in eigenen Threads.

**Entscheidung.** Plan-Ruling 3 (N6): Die App spricht nur über
`lumen::catalog_bridge::CatalogPort`, implementiert von `lumen_catalog::Catalog` und dem Fake
`tests/common::FakeCatalog`. Ereignisse holt sie nur über `Catalog::poll()` aus `logic()`.

**Konsequenzen.**
- Kittests der Bibliothek laufen gegen den Fake; die echte Integration prüft
  `tests/library_catalog.rs`.
- Jede neue `Catalog`-Methode bzw. `CatalogEvent`-Variante erweitert im selben Commit
  `catalog_bridge.rs` und `tests/common/fake_catalog.rs`.

**Quelle.** [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
„Builder-Rulings des Plans (umgesetzt)“ 3; `CLAUDE.md`, Abschnitt „Katalog `lumen-catalog` (N6)“.

## ADR-27 Installer startet ohne Adminrechte, UAC nur für „Für alle“

**Status.** Umgesetzt (N11 Task 12/13); die UAC-Rückfrage selbst prüft Manuel von Hand.

**Kontext.** N10 installierte nur pro Benutzer. Rechner mit mehreren Konten brauchen eine Installation
„für alle“, ohne dass die übliche Installation Adminrechte verlangt. Lumen selbst darf nie erhöht
laufen, die Datenablage bleibt pro Benutzer.

**Entscheidung.** `RequestExecutionLevel user`; eine eigene nsDialogs-Seite fragt die Art.
„Für alle“ startet das Setup per `ExecShellWait "runas"` mit `/AllUsers /S [/Desktop] /D=` erhöht neu
und prüft danach HKLM (`DisplayVersion`, `InstallLocation`) und `lumen.exe`. `MultiUser.nsh` scheidet
aus: es bietet die Seite nur mit `MULTIUSER_EXECUTIONLEVEL` Admin/Power/Highest an. Registry nur über
`SHCTX` mit `SetRegView 64`. „Lumen starten“ über `explorer.exe`. Ein Artwechsel entfernt die andere
Installation erst im Abschnitt Install; scheitert das, wird nichts installiert (Exit 3). `/S` ohne
Schalter behält die Art der einzigen Installation (Ruling M4).

**Konsequenzen.**
- Abgelehnte UAC lässt die alte Installation unberührt, das Setup kehrt zur ersten Seite zurück.
- Exit-Codes 0/2/3/4 für Verteilwerkzeuge; ohne Adminrechte endet `/S` für „für alle“ mit 4.
- Die VM-golden-Platte hat UAC aus (`EnableLUA=0`): der VM-Test belegt die Abläufe, nicht die Rückfrage.

**Quelle.** [N11-Spec](../../superpowers/specs/2026-12-20-n11-workflow-design.md), Abschnitt 1 und
Nachtrag „Umsetzung“; `desktop/packaging/windows/lumen.nsi`, `desktop/scripts/nsis-test.sh`.

## ADR-28 Menü unter Lupe und Vergleich nach Positivliste

**Status.** Umgesetzt (N11 Task 6/7).

**Kontext.** Lupe und Vergleich waren Vollbild-Modale; Menü und Reiter waren darunter nicht
erreichbar. Als Bereich unter der Menüleiste sind sie erreichbar, aber viele Befehle (Export, Import,
Verschieben, Schärfe prüfen …) würden dann unter einer offenen, verdeckten Ansicht laufen.

**Entscheidung.** Lupe und Vergleich zeichnen in den `CentralPanel` unter `lumen-menu` und
`lumen-view-tabs` (AccessKit `Region`, kein Modal). `commands::MENU_UNDER_OVERLAY` listet die
11 Befehle, die darunter erlaubt sind (Reiter, Beenden, Schärfe-Overlay, Hilfe, Über, XMP schreiben,
Auto-Weiter); jeder andere Menü- und Plugin-Befehl ist aus. Reiter Editor öffnet das Lupenbild,
Bibliothek/Marketplace schließen die Lupe.

**Konsequenzen.**
- Neue Menübefehle sind unter der Lupe automatisch aus; wer sie dort braucht, trägt sie bewusst ein.
- Der Test `menue_unter_lupe_und_vergleich` prüft jede Menü-ID gegen die Liste.

**Quelle.** [N11-Spec](../../superpowers/specs/2026-12-20-n11-workflow-design.md), Abschnitt 3;
`desktop/app/lumen/src/commands.rs`.

## ADR-29 Schärfe-Urteil aus dem größten scharfen Bereich, mit Messversion

**Status.** Umgesetzt (N11 Task 8–11); Schwellen vorläufig, kalibriert nur auf dem Testkorpus.

**Kontext.** Manuel will beim Aussortieren sehen, welche Bilder unscharf sind. Ein Mittelwert über
das Bild bestraft gewollte Unschärfe (Freisteller); ein Bild ist scharf, wenn irgendwo ein
zusammenhängender scharfer Bereich ist.

**Entscheidung.** `judge_file` misst die Schärfe-Heatmap des vollen Decodes (wie das Overlay der
Lupe, 1600 px Kantenmaske). Scharf ist ein Bild, wenn der größte 4-Nachbar-Cluster von Blöcken mit
Wert ≥ `HEAT_HI` (5,0) mindestens `SHARP_MIN_BLOCKS` (4) Blöcke hat; ohne strukturierte Blöcke
`unknown`, sonst `unsharp`. Das Urteil steht mit `SHARPNESS_VERDICT_VERSION`, Größe, mtime und
Inhalts-Hash im Katalog (Migration 004); gültig nur bei gleicher Version und gleicher Datei (Hash, wenn
beide da sind, sonst Größe + mtime). `unknown` zählt nie als unscharf.

**Konsequenzen.**
- Ändert sich die Regel oder ein Wert, steigt die Messversion; alte Urteile gelten als ungeprüft.
- Kalibrierung über `lumen-bench sharpness-calib --labels`; Manuels markierte Menge steht aus.

**Quelle.** [N11-Spec](../../superpowers/specs/2026-12-20-n11-workflow-design.md), Abschnitt 4 und
Nachtrag; Ledger [2026-12-20-n11-ledger.md](../../superpowers/plans/2026-12-20-n11-ledger.md).
