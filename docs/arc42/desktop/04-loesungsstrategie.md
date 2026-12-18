# 4. Lösungsstrategie

Dieses Kapitel fasst die tragenden Entscheidungen zusammen und zeigt, wie sie die
Qualitätsziele erreichen. Die einzelnen Entscheidungen mit Kontext und Alternativen
stehen in [Architekturentscheidungen](09-architekturentscheidungen.md). Die Bausteine
beschreibt die [Bausteinsicht](05-bausteinsicht.md), die Abläufe die
[Laufzeitsicht](06-laufzeitsicht.md).

## 4.1 Ausgangslage

Der Web-Editor trägt nicht: Ein RAW mit 25–60 MB muss erst hochgeladen werden, bevor man
es sieht. Lumen wird deshalb eine Desktop-App für Linux und Windows, komplett in Rust.
Bilder bleiben auf der eigenen Platte. Manuels Vorgabe: **Unter Linux muss die App sehr
performant sein.**
Quelle: [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
Abschnitt „Intent und Warum“.

## 4.2 Qualitätsziele und Lösungsansätze

| Qualitätsziel | Lösungsansatz | Details |
|---|---|---|
| Leistung unter Linux (Regler ≤ 1 Frame, Öffnen ohne Warten) | Native App mit egui + wgpu, kein WebView; gestaffeltes Öffnen; Arbeit nie in `ui()`; Vorpässe mit Cache; harte Leistungs-Gates | 4.3.2, 4.3.3, 4.3.5, 4.3.7 |
| Look-Gleichheit zum Web-Editor (Presets sehen gleich aus) | `lumen-core` als 1:1-Port mit TS-Vektoren als Orakel; WGSL-Port mit gleicher Rechenreihenfolge, Konstanten per Codegen; Goldens aus dem WebGL-Renderer | 4.3.1, 4.3.2 |
| Originale bleiben unangetastet, keine Datenverluste | Bearbeitung in Begleitdatei und Katalog, nie im Original; atomares Schreiben; ein Schreiber-Thread; Sicherung vor Migration | 4.3.4, 4.3.6 |
| Bedienbarkeit trotz Hintergrundarbeit | `GpuScheduler` als Tor für Hintergrund-Submits, `CpuBudget` für Worker-Pools | 4.3.5 |
| Testbarkeit | reine Logik ohne I/O und GPU, Port-Schnittstelle zum Katalog mit Fake, kittest-Szenarien über Web-Test-IDs | 4.3.1, 4.3.5, 4.3.9 |
| Keine Cloud, kein Konto für die Nutzung | lokaler SQLite-Katalog, lokale Presets mit mitgelieferten Defaults | 4.3.6 |

Die Anti-Ziele der Desktop-Spec gelten als Fehlschlag, auch wenn die App technisch läuft:
träge Regler unter Linux, abweichender Look bestehender Presets, geänderte Original-RAWs,
Netzverkehr ohne Zutun, Kontozwang.

## 4.3 Kernentscheidungen

### 4.3.1 `lumen-core`: reine Logik, TS-Code als Orakel

Alle reinen Module aus `frontend/src/editor` und `frontend/src/library` sind nach Rust
portiert, ein Modul je TS-Modul. `lumen-core` hat kein I/O und keine GPU. Der TS-Code ist
das Orakel:

- `frontend/scripts/vectors/<modul>.ts` ruft die echten TS-Funktionen auf und schreibt
  `desktop/crates/lumen-core/tests/fixtures/<modul>.json`.
- Je Modul prüft ein Rust-Test `tests/<modul>.rs` gegen diese Vektoren.
- Seit N9 ist das TS-Orakel mit dem Web-Editor entfernt: die Vektoren sind eingefroren, Rust ist die
  Wahrheit, neue Logik bekommt Rust-Tests statt Vektoren.
- JS-Zahlensemantik nur über `lumen_core::js`, nie `f64::max`.
- Datenquellen per `include_str!` aus `schemas/` (seit N9): `schemas/edit-groups.json`,
  `schemas/adjustments.schema.json`, `schemas/lensfun-profiles.json`.

**Wirkung:** Presets, YAML (`lumenProfile: 1`) und Edit-State bleiben wire-kompatibel
(camelCase). Logikfehler fallen als Vektor-Abweichung auf, nicht erst im Bild.
Quelle: Plan N1 `../../superpowers/plans/2026-11-28-n1-lumen-core.md`, Ledger
`../../superpowers/plans/2026-11-29-n1-ledger.md`.

### 4.3.2 GPU-Pipeline in WGSL, Konstanten per Codegen

`lumen-gpu` portiert den Fragment-Shader aus `shaders.ts` nach WGSL, mit der Rechenreihenfolge
des GLSL. Eine Aufteilung in Pässe oder ein Pass-Cache ist nur erlaubt, wo sie mathematisch
identisch ist und die Goldens weiter treffen.

- Shader-Konstanten (Tonemap, Temperatur-/Tönungs-Gains, HSL, Masken-Limits, Linsen-Gains)
  leben einmal in `lumen-core`. `lumen_gpu::shader::develop_wgsl()` setzt sie als
  generiertes Prelude vor `develop.wgsl`. Die Klasse der Sync-Fehler zwischen TS und
  Shader-Literalen entfällt.
- Die Kette ist: TS → `lumen-core` per Vektoren, `lumen-core` → WGSL per Codegen.
- Goldens kommen aus dem WebGL-Renderer (`frontend/golden/`, Toleranz max 2/255,
  ΔE2000 im Mittel je Bild < 1).
- Varianten per WGSL-`override` (`MASK_STAGE`, `TCA_STAGE`, `LENS_STAGE`, `DETAIL_STAGE`)
  halten den Shader je Bearbeitung schlank.
- Teure Stufen laufen als Vorpass nur bei Cache-Fehlschlag: Entrauschen, Detail-Cache,
  Masken-Wirkungs-Textur.

**Wirkung:** Look-Gleichheit ist messbar abgesichert. Die Frame-Kosten beim Regelzug sinken,
weil gleichbleibende Teile aus Caches gelesen werden.
Quelle: [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
Abschnitt „lumen-gpu“ mit Nachtrag N2 (Ruling 5).

```mermaid
flowchart LR
  TS["TS-Module (frontend/src)"] -- "Vektoren (pnpm vectors)" --> CORE["lumen-core (Rust)"]
  CORE -- "Codegen Prelude" --> WGSL["develop.wgsl"]
  WEBGL["WebGL-Renderer"] -- "pnpm golden" --> GOLD["tests-fixtures/goldens"]
  WGSL --> GPU["lumen-gpu Developer"]
  GOLD -. "Vergleich max 2/255" .-> GPU
```

### 4.3.3 Gestaffeltes Öffnen: Preview → Editable → Full

`lumen_raw::open_staged` liefert auf einem eigenen Worker-Thread drei Stufen:

1. `StageEvent::Preview`: die kleinste ausreichende eingebettete JPEG-Vorschau.
2. `StageEvent::Editable`: Proxy = `box_downscale(voller Decode, proxy_long_edge(Anzeige, DPR))`.
3. `StageEvent::Full`: dieselben Pixel in voller Auflösung, ohne zweiten Decode.

Der Proxy kommt aus dem vollen Decode, nicht aus `half_size` (Entscheidung F3: der
`half_size`-Proxy wich bis 84/255 ab). Er wird nie gegen den vollen Decode getauscht, weil
Schärfen, Entrauschen und lokaler Kontrast in Texeln rechnen. `cancel()` oder Drop beendet
ohne weitere Stufe. LibRaw läuft standardmäßig mit OpenMP.

```mermaid
sequenceDiagram
  participant UI as UI-Thread (logic)
  participant W as lumen-open
  UI->>W: open_staged(src, cfg)
  W-->>UI: Preview (eingebettetes JPEG)
  W-->>UI: Editable (Proxy aus vollem Decode)
  W-->>UI: Full (gleiche Pixel)
```

**Wirkung:** Man sieht sofort ein Bild und kann bald bearbeiten. Der Preis ist, dass
„bearbeitbar“ am vollen Decode hängt; Manuel hat das als v1-Einschränkung angenommen (F8,
Reference-Grenze 1 250 ms).
Quelle: [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
Abschnitt „lumen-raw“ mit Nachträgen N2 und N3.

### 4.3.4 Begleitdatei `.lumen` statt Datenbank als einzige Wahrheit

Die Bearbeitung liegt als offenes JSON-Format `<exakter Dateiname>.lumen` neben dem Foto
(`lumenSidecar: 1`, Edit-State, SHA-256-Fingerabdruck). Ab N6 gilt: **Der Katalog ist zur
Laufzeit die Quelle der Bearbeitung, die Begleitdatei die portable Kopie.** Beide werden bei
jedem Speichern geschrieben, zuerst der Katalog, dann die Datei.

- Autosave entprellt 1 200 ms, sofort bei Bildwechsel, Fokusverlust und Beenden, nie beim
  bloßen Öffnen.
- Neuere Version oder unlesbar: nie überschreiben. Defekt: vorher `.bak`.
- Ordner nicht beschreibbar: Ausweichordner `<data_dir>/sidecars/`.
- Scheitert die Datei, bleibt eine Zeile `pending_writes('sidecar')` mit Neuversuch.

**Wirkung:** Bearbeitungen überleben einen verlorenen Katalog und wandern mit dem Ordner.
Originale werden nie geschrieben.
Quelle: [N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md), Abschnitt
„Begleitdatei `.lumen`“; [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
Abschnitt „Begleitdatei `.lumen` und Katalog“.

### 4.3.5 Threads: `logic()`/`ui()`-Trennung, ein Schreiber im Katalog

**App:** eframe ruft `logic()` bei jedem `request_repaint`, auch wenn KWin keine
Frame-Callbacks schickt. Deshalb gilt: **Nichts hängt an `ui()`.**

- `logic()` leert Kanäle, tickt den Verlauf, rendert bei `dirty`, pollt das Gerät und prüft
  Autosave-Fristen.
- `ui()` zeichnet nur und übersetzt Eingaben in Aktionen. Jede Aktion läuft als
  `builtin.*`-Befehl über den `CommandBus`.
- Genau ein `Developer` auf dem UI-Thread; Uploads laufen auf `lumen-prepare`.
- Hintergrund-GPU-Arbeit (Vorschaubilder, Export) geht durch `GpuScheduler`
  (`MAX_BG_SUBMIT_MS` 4 ms je Submit, höchstens einer in Arbeit).

**Katalog:** `lumen-catalog-w` ist der einzige Schreiber, `lumen-catalog-read` liest. Die App
spricht nur über `Catalog::poll()` aus `logic()` und den Port `catalog_bridge::CatalogPort`.
Die kittests der Bibliothek laufen gegen einen Fake dieses Ports.

```mermaid
flowchart LR
  subgraph UI["UI-Thread"]
    L["logic()"] --> R["Developer.render"]
    U["ui()"] -- "Aktion / CommandBus" --> L
  end
  P["lumen-prepare"] -- "Upload" --> R
  O["lumen-open"] -- "StageEvent" --> L
  L -- "Anfrage" --> CW["lumen-catalog-w"]
  L -- "Anfrage" --> CR["lumen-catalog-read"]
  CW -- "CatalogEvent via poll()" --> L
  CR -- "CatalogEvent via poll()" --> L
```

**Wirkung:** Kein Frame wartet auf Platte, Decode oder Datenbank. Schreibkonflikte in SQLite
entfallen, weil es nur einen Schreiber gibt.
Quelle: [N3-Spec](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md), Abschnitt
„Threads und Frame-Schleife“; [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
Abschnitte „Threads“ und „GPU-Scheduler“.

### 4.3.6 Ein zentraler SQLite-Katalog mit Sperre und Sicherung

`data_dir()/catalog.sqlite` (rusqlite bundled, WAL, `synchronous=NORMAL`, `foreign_keys`).
Eine exklusive Sperre `catalog.lock` verhindert eine zweite Instanz. Vor jeder Migration und
höchstens einmal je 24 h beim sauberen Schließen entsteht eine Sicherung per `VACUUM INTO`
(letzte 3 bleiben). Ein Katalog mit höherer `user_version` wird nie geöffnet. Fremde Dateien
erkennt `application_id` 0x4C554D4E. Der Vorschaubild-Cache liegt getrennt in
`cache_dir()/thumbs.sqlite`.

**Wirkung:** Filter über 10 000 Bilder ohne Vollscan, ein Backup-Ziel, kein Datenverlust bei
Versionswechsel.
Quelle: [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md), Abschnitte
„Ansätze“, „Datenmodell“, „Start, Katalog öffnen, Migration“.

### 4.3.7 Leistungs-Gates als harte Grenzen

Leistung ist Abnahmekriterium. „Wenn ein Ziel verfehlt wird, ist das ein Fehler, kein
Detail.“ `lumen-bench --gate testbox|reference` und `lumen-bench catalog` prüfen Zeiten mit
Exit 1. Grenzen werden nicht gelockert. Beispiele (testbox):

| Gate | Grenze |
|---|---|
| Öffnen Vorschau / bearbeitbar / voll | 300 / 2 000 / 3 000 ms |
| `core_p95` | < 8 ms |
| `edit_p95` | < 8,8 ms |
| `heavy_p95` | < 9,6 ms |
| `detail_p95` | < 9,6 ms |
| `export_bg_core_p95` | < 8 ms |

Auf Software-Adaptern (WARP, lavapipe) oder ohne GPU-Zeitstempel ist ein Frame-Gate ein FEHLER.
Nur mit `--allow-software` (Windows-VM) wird es als SKIP gezählt.
Die vollständige Liste steht in [Qualitätsanforderungen](10-qualitaetsanforderungen.md).
Quelle: `CLAUDE.md`, Abschnitt „Benchmark-Gate“; N2-Ledger Ruling 12. Entscheidung:
[ADR-23](09-architekturentscheidungen.md#adr-23-lumen-bench---gate-statt-criterion-als-abnahme).

### 4.3.8 Speicher und Upload

Die App setzt als erste Zeile in `main` eine feste glibc-mmap-Schwelle von 16 MiB
(`lumen_raw::alloc::configure()`) und gibt nach jedem vollen Decode und beim Schließen von
Lupe/Vergleich Speicher per `malloc_trim(0)` zurück. `lumen-bench` nutzt dieselbe
Konfiguration. Die Umrechnung unorm16 → Half beim Upload läuft per F16C, wenn die CPU es
kann, sonst über eine LUT.
Quelle: [N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Abschnitt
„Umsetzung Task 16“.

### 4.3.9 Zerlegung in Crates

Der Cargo-Workspace `desktop/` trennt Logik, Decode, GPU, Dateiformate, Katalog und App in
eigene Crates. Die Richtung der Abhängigkeiten ist Teil der Architektur:

- `lumen-core` hat kein I/O und keine GPU. Alle anderen Crates dürfen es nutzen.
- `lumen-gpu` hängt an `lumen-core` (Konstanten per Codegen, 4.3.2) und `lumen-raw`.
- `lumen-catalog` hängt nie an `lumen-gpu` oder egui.
- `lumen-export` hat keine GPU, kein egui und keinen Katalog; `lumen-catalog` nutzt es nur
  für `EXPORT_DIR`.
- Nur die App `app/lumen` und `lumen-bench` setzen alles zusammen.
- `lumen-plugin-manifest` und `lumen-plugin-api` existieren ohne Host.

```mermaid
flowchart TD
    app["app/lumen"] --> gpu["lumen-gpu"]
    app --> catalog["lumen-catalog"]
    app --> export["lumen-export"]
    app --> sidecar["lumen-sidecar"]
    app --> raw["lumen-raw"]
    app --> core["lumen-core"]
    app --> plugin["lumen-plugin-api / lumen-plugin-manifest"]
    bench["tools/bench (lumen-bench)"] --> gpu
    bench --> catalog
    bench --> export
    gpu --> core
    gpu --> raw
    catalog --> core
    catalog --> raw
    catalog --> sidecar
    catalog --> export
    export --> raw
    sidecar --> core
    raw --> sys["libraw-sys"]
```

Die Kanten stammen aus den `[dependencies]` der `Cargo.toml`-Dateien; `lumen-bench` nutzt
zusätzlich `lumen-core` und `lumen-raw` (der Übersicht halber weggelassen).
Details stehen in der [Bausteinsicht](05-bausteinsicht.md).
Quelle: `CLAUDE.md`, Abschnitt „Desktop (Phase N)“; `desktop/*/Cargo.toml`.

## 4.4 Technologieauswahl

| Bereich | Wahl | Quelle |
|---|---|---|
| Sprache | Rust, Toolchain per `rust-toolchain.toml`, Versionen `=x.y.z` gepinnt | Desktop-Spec |
| UI | eframe/egui 0.37, AccessKit | Desktop-Spec, Builder-Entscheidung 1; N3 Ansatz A |
| GPU | wgpu 30 (Vulkan unter Linux, DX12 unter Windows), WGSL | Desktop-Spec |
| RAW-Decode | LibRaw 0.22.3 statisch per FFI, unter LGPL-2.1; OpenMP Standard | Desktop-Spec, N2 Ruling 10 |
| Katalog | SQLite (rusqlite bundled, WAL) | N6-Spec |
| Watcher | `notify` + Debouncer | N6 O4 = a |
| Export | `image` (JPEG/PNG), `tiff` | N8 E3 |
| Plugins (später, N11) | WASM-Komponenten + WGSL-Passes + native Stufe | Plugin-Spec |

## 4.5 Organisatorische Entscheidungen

| Thema | Entscheidung |
|---|---|
| Vorgehen je Meilenstein | Spec in `docs/superpowers/specs/`, Plan und Ledger in `docs/superpowers/plans/`. Der Plan hält Builder-Rulings fest, das Ledger den Stand je Task und die gemessenen Werte („Interfaces as built“). |
| Entscheidungen | Manuel entscheidet offene Fragen. Der Spec-Autor entscheidet Builder-Details selbst und markiert sie. Offene Punkte stehen als „offen bei Manuel“ in Spec und Ledger. |
| Wo gebaut und getestet wird | Builds, Tests und Benchmarks laufen auf testbox über `tb-run`, nicht auf dem Entwicklungsrechner. |
| CI | `tb-ci` auf testbox ruft das Root-`ci.sh` auf (Desktop-, Frontend- und Backend-Gates). Desktop-Teil: `make -C desktop ci` = `cargo fmt --check`, `clippy -D warnings`, `cargo test`, `cargo deny`; danach ein Lauf `lumen-bench --gate testbox --retry-red-frames --runs 5`. GitHub Actions sind abgeschaltet. |
| Windows | `desktop/scripts/build-windows.sh` baut per cargo-xwin auf testbox, `tb-win` startet die Windows-VM. Die VM hat keine GPU (DX12-WARP), prüft also nur die Funktion. |
| Leistung als Abnahme | Harte Gates mit Exit 1 (4.3.7). Serien (`bench5.sh`, `bench-catalog.sh`) nur auf ruhiger testbox; ein roter Einzellauf wird einmal wiederholt. |
| Abnahme | Je Meilenstein eine Abnahme durch Manuel, als eigener Task im Plan. |

Quelle: `CLAUDE.md`, Abschnitte „Workflow“ und „Desktop (Phase N)“;
[N7-Spec](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md), Rahmenpunkte 3 und 5.
