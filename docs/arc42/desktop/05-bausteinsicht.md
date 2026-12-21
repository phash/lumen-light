# 5. Bausteinsicht

Dieses Kapitel zerlegt Lumen Desktop statisch. Ebene 1 zeigt die Crates des
Cargo-Workspace `desktop/`. Ebene 2 öffnet jedes Crate und nennt die
wichtigsten Module. Laufzeitabläufe stehen in der
[Laufzeitsicht](06-laufzeitsicht.md), Querschnittsthemen wie Threads,
Fehlerbehandlung und Barrierefreiheit in den
[Querschnittlichen Konzepten](08-querschnittliche-konzepte.md).

Stand: Branch `feat/n11` (Phasen N0 bis N11).

## 5.1 Whitebox Gesamtsystem (Ebene 1)

### Übersicht

Der Workspace umfasst `crates/*`, `tools/*` und `app/*`
([`desktop/Cargo.toml`](../../../desktop/Cargo.toml)). `spikes/*` gehört nicht
dazu (eigene Workspaces, nicht in `make ci`). Alle Versionen sind mit `=x.y.z`
gepinnt.

Die Abhängigkeiten im Graphen stammen aus den `[dependencies]` der einzelnen
`Cargo.toml`-Dateien (nur Workspace-interne Crates, ohne
`dev-dependencies`).

```mermaid
graph TD
    app["app/lumen<br/>(Binary lumen)"]
    bench["tools/bench<br/>(Binary lumen-bench)"]
    catalog["lumen-catalog"]
    export["lumen-export"]
    gpu["lumen-gpu"]
    sidecar["lumen-sidecar"]
    core["lumen-core"]
    raw["lumen-raw"]
    sys["libraw-sys"]
    manifest["lumen-plugin-manifest"]
    api["lumen-plugin-api"]
    net["lumen-net"]

    app --> core
    app --> raw
    app --> gpu
    app --> sidecar
    app --> catalog
    app --> export
    app --> manifest
    app --> api
    app --> net

    bench --> core
    bench --> raw
    bench --> gpu
    bench --> export
    bench --> catalog

    catalog --> core
    catalog --> raw
    catalog --> sidecar
    catalog --> export

    gpu --> core
    gpu --> raw
    sidecar --> core
    export --> raw
    raw --> sys
    manifest --> api
```

Auffällig:

- `lumen-core` hat keine Workspace-Abhängigkeit. Es ist reine Logik ohne I/O
  und ohne GPU.
- `lumen-catalog` hängt nie an `lumen-gpu` oder egui. Von `lumen-export`
  nutzt es nur `EXPORT_DIR` (Export-Unterordner nie im Katalog) und
  `rename_noreplace` (Kamera-Import).
- `lumen-export` kennt weder GPU noch egui noch Katalog. Es hängt nur an
  `lumen-raw` (Bildtyp `Rgb16Image`).
- Nur `lumen-raw` spricht `libraw-sys` an.
- `lumen-net` (N9) hat keine Workspace-Abhängigkeit (nur `lumen-core` als
  `dev-dependency` für den Vertragstest) und kennt weder egui noch GPU noch
  Katalog. Nur die App nutzt es, über den Port `NetPort`.
- Die Plugin-Crates haben keinen Host. Die App nutzt sie heute für deklarative
  Panels und den Ausdrucks-Auswerter des Befehlsbusses.

### Begründung

- **`lumen-core` ohne I/O und GPU.** Die Desktop-Spec legt `lumen-core` als
  „rein, kein I/O, kein GPU“ an. Alle reinen Module aus
  `frontend/src/{editor,library}` werden 1:1 portiert. Der TS-Code bleibt das
  Orakel, Referenzvektoren prüfen den Port. Dadurch sind Editor- und
  Bibliothekslogik ohne Fenster und ohne GPU testbar.
- **Katalog GPU-frei (A15).** Der Katalog kennt keine GPU. Die App beauftragt
  entwickelte Vorschaubilder (`thumb_jobs.rs`), der Katalog speichert nur das
  Ergebnis.
- **Export als App-Job (E6).** Export ist ein App-Job, kein Katalog-Job. So
  bleibt der Katalog GPU-frei. `lumen-export` enthält nur den Teil ohne GPU;
  das Rendern in Kacheln liegt in `lumen-gpu`.
- **Nur `lumen-raw` spricht LibRaw an.** Die einzige Stelle mit
  `unsafe`-FFI ist `lumen-raw::handle`.
- **Plugin-Crates ohne Host.** Manifest- und API-Format stehen fest, bevor es
  einen Plugin-Host gibt. Die App nutzt davon heute nur Panels und Ausdrücke.

Belege: [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md)
(Abschnitt „Architektur“), [N6-Spec](../../superpowers/specs/2026-12-05-n6-catalog-design.md)
(A15), [N8-Spec](../../superpowers/specs/2026-12-11-n8-export-design.md) (E6).
Leistungsgrenzen je Baustein stehen in den
[Qualitätsanforderungen](10-qualitaetsanforderungen.md), offene Punkte in
[Risiken und technische Schulden](11-risiken-technische-schulden.md).

### Enthaltene Bausteine

| Baustein | Zweck | Ablage |
|---|---|---|
| `libraw-sys` | FFI-Bindings an LibRaw 0.22.3, statisch gebaut, OpenMP schaltbar | `desktop/crates/libraw-sys` |
| `lumen-raw` | Format-Erkennung, Decode in Stufen, Metadaten, eingebettete Vorschauen, SHA-256 | `desktop/crates/lumen-raw` |
| `lumen-gpu` | Entwicklung über wgpu 30: WGSL-Pipeline, Vorpässe, Scheduler, Vorschaubild- und Export-Renderer | `desktop/crates/lumen-gpu` |
| `lumen-core` | Reine Editor- und Bibliothekslogik, Port von `frontend/src/{editor,library}` | `desktop/crates/lumen-core` |
| `lumen-sidecar` | Begleitdatei `.lumen`, atomares Schreiben, Daten-/Konfig-/Cache-Ordner | `desktop/crates/lumen-sidecar` |
| `lumen-catalog` | SQLite-Katalog, Import, Kamera-Import, Watcher, XMP, Vorschaubild-Cache, Presets, Batch | `desktop/crates/lumen-catalog` |
| `lumen-export` | Export-Optionen, Namen, Verkleinern, Kodieren, Schreiben ohne Überschreiben | `desktop/crates/lumen-export` |
| `lumen-net` | Marketplace-Client: Wire-Typen, HTTPS, Anmeldung (PKCE, Loopback), Token-Ablage im Schlüsselbund, Netz-Thread `lumen-net` | `desktop/crates/lumen-net` |
| `lumen-plugin-manifest`, `lumen-plugin-api` | Manifest-, Paket- und Signaturformat, WIT-Paket, deklarative Panels | `desktop/crates/lumen-plugin-*` |
| `tools/bench` | Leistungsmessung und Gates (`lumen-bench`) | `desktop/tools/bench` |
| `app/lumen` | Die Desktop-App (eframe/egui 0.37): Editor, Bibliothek, Lupe, Vergleich, Presets, Export, Marketplace | `desktop/app/lumen` |

### Wichtige Schnittstellen zwischen den Bausteinen

| Schnittstelle | Anbieter | Nutzer | Inhalt |
|---|---|---|---|
| `open_staged(path, opts, registry) -> StagedOpen` | `lumen-raw` | App (Loader, Lupe `lumen-loupe-open`), Bench | Stufen `Preview` → `Editable` → `Full` als `StageEvent` |
| `DecoderRegistry::with_builtin()` | `lumen-raw` | App (u. a. Export-Worker, direkt über `RawSource`/`DecodeMode`), Katalog, Bench | LibRaw plus `image`-Crate, Antwortprüfung `check_answer` |
| `lumen_core::Adjustments`, `ImageEditState` | `lumen-core` | alle | Wire-Typen des Bearbeitungsstands (camelCase wie Web/Pydantic) |
| `DevelopParams` → `Developer` | `lumen-gpu` | App, Bench | `DevelopParams` (Adjustments, Bypass, Geometrie, Masken, Rauschmodell); Regler kommen als typisiertes `Adjustments`, nie als JSON (Ruling 6) |
| `GpuScheduler` | `lumen-gpu` | App (Editor, Vorschaubild-Renderer `thumb_jobs`, Lupen-Prefetch, Export-Worker), Bench | Tor für Hintergrund-Submits, `Admit` |
| `Catalog` + `CatalogEvent` | `lumen-catalog` | App (über `CatalogPort`), Bench | Asynchrone Aufrufe, Ergebnisse über `poll()` |
| `SidecarStore` (Schreiben), `load` (Lesen) | `lumen-sidecar` | `SidecarStore`: App (`lumen-io` u. a.); `load`: App und Katalog (`sidecar_sync`) | Lesen und Schreiben der `.lumen`-Datei; der Katalog schreibt sie nie |
| `ExportOptions`, `resize_to`, `encode`, `write_new`/`write_new_in` | `lumen-export` | App (`export_worker`, `write_new_in`), Bench (`write_new`) | Export ohne GPU-Teil |
| `Net` + `NetRequest`/`NetEvent` | `lumen-net` | App (über `NetPort`, `net_bridge::LazyNet`) | Aufträge per Kanal, Antworten über `poll()` aus `logic()`, `NetEvent::LoginState` für den Anmeldestand |
| `encode_preview_under` | `lumen-export` | App (Vorschaubild beim Veröffentlichen) | JPEG ohne EXIF unter einer Byte-Grenze (Stufen 1600/85 bis 1280/75) |

## 5.2 Ebene 2: die Crates

### 5.2.1 `libraw-sys`

**Zweck.** Rohe FFI-Bindings an die C-API von LibRaw (`libraw/libraw.h`).
LibRaw liegt als Git-Submodul unter `vendor/LibRaw` und wird in `build.rs`
statisch gebaut. bindgen erzeugt die Bindings.

**Schnittstelle.** Die generierten `libraw_*`-Funktionen, dazu
`OPENMP: bool`, `set_num_threads(n)`, `max_threads()`.

**Ablage.** `desktop/crates/libraw-sys/src/lib.rs`, `build.rs`.

**Hinweise.** OpenMP steuert `LUMEN_OPENMP` (unset/1 = an, 0 = aus). Unter
Windows (MSVC) braucht der Build `LUMEN_LIBOMP_DIR`. Lizenz von LibRaw:
LGPL-2.1 oder CDDL.

### 5.2.2 `lumen-raw`

**Zweck.** Bildquellen öffnen und in 16-bit-sRGB dekodieren, ohne dass
etwas an `ui()` hängt.

| Modul | Verantwortung |
|---|---|
| `probe` | Format per Magic Bytes und TIFF-Inhalt (`detect_format`, `refine_format`, `SourceFormat`, `RawFormat`). Die Endung zählt nur bei reinem TIFF-Kopf. |
| `source` | `RawSource`: mmap nur für Kopf und Vorschau, Decode auf einer Kopie (`read_all`). Schutz vor SIGBUS bei gezogener Karte (F7). |
| `decoder` | `Decoder`-Trait, `ImageSink`, `DecoderRegistry`, `TaskCx` (Abbruch, Threadzahl), `check_answer` (Maße, max. 16384², Orientierung) |
| `libraw_decoder`, `handle` | LibRaw-Decoder; `handle` ist die einzige Stelle mit `unsafe`-FFI |
| `image_decoder` | JPEG/PNG/TIFF über das `image`-Crate, EXIF-Orientierung angewandt |
| `staged` | `open_staged`, `StagedOpen`, `StageEvent`, `OpenOptions`, `Notify`: drei Stufen auf eigenem Worker-Thread |
| `decode`, `downscale`, `proxy` | `decode` (`half_size` oder voll), `box_downscale` (1:1-Port aus `rawPixels.ts`), `proxy_long_edge` / `drag_proxy_long_edge` |
| `meta`, `meta_registry` | `RawMeta` (LibRaw bzw. kamadak-exif), `MetadataReader`-Trait und `MetadataRegistry` (Plugin-Nahtstelle, F6) |
| `thumb`, `tiff`, `head` | Eingebettete JPEG-Vorschau, eigener TIFF-Leser (Makernote, DNG, Aufnahmedatum), Kopf-Leser für den Karten-Scan ohne LibRaw und ohne mmap |
| `compression` | Nikon-Kompression aus der Makernote; HE/HE★ = `UnsupportedCompression` mit festem Text |
| `hash` | SHA-256 als Strom, einzige SHA-Stelle des Crates, abbrechbar |
| `threads`, `alloc` | Threadzahl des Decodes; glibc-malloc-Konfiguration für App und Bench |

**Ablage.** `desktop/crates/lumen-raw/src/`.

### 5.2.3 `lumen-core`

**Zweck.** Reine Editor- und Bibliothekslogik als Rust-Port der
Web-Oberfläche. Kein I/O, keine GPU. Der TS-Code in `frontend/src` ist das
Orakel. Referenzvektoren aus `frontend/scripts/vectors` liegen in
`tests/fixtures`.

| Bereich | Module | Verantwortung |
|---|---|---|
| Bearbeitungsstand | `adjustments`, `edit_state`, `mask`, `mask_serializer`, `validate` | `Adjustments`, `ImageEditState`, Masken-Typen und Wireformat, Wertebereich-Prüfung mit Nutzertexten |
| Bildmathematik | `tonemap`, `tone_curve`, `lens`, `lens_profile`, `transform`, `histogram` | Tonstufe PV1/PV2 als CPU-Referenz, Tonkurven-LUT, Objektivkorrektur, 18 Lensfun-Profile, UV-Transform |
| Automatik | `auto_adjust`, `auto_straighten`, `suggest_preset`, `genre_label` | Auto-Ton, Auto-WB, WB-Pipette, Auto-Begradigen (Sobel + Hough), Genre-Tipp |
| Editor | `editor::{state, actions, defaults, keys, slider_keys, curve_keys, overlay, view, view_window}`, `history`, `overlay_keys` | `EditorState` mit Store-Aktionen, Undo/Redo, Tastentabelle `BINDINGS`, Overlay-Mathematik, Zoom/Schwenk, Zoom-Kachelplan der Lupe |
| Bibliothek | `library::{query, filter, selection, keys, shortcut_gate, meta, view_prefs, zoom, loupe, compare}` | Referenz-Abfrage (Semantik von `GET /images`), Filter, Auswahl, Einzeltasten, Lupen- und Vergleichszustand |
| Presets | `presets`, `profile_groups`, `profile_yaml`, `batch` | 20 Default-Presets, Gruppen aus `edit-groups.json`, YAML-Format `lumenProfile: 1`, Batch-Merge |
| Hilfen | `js`, `util::natural`, `formats`, `sched` | JS-Zahlensemantik, natürliche Sortierung, `SUPPORTED_EXT`, `CpuBudget` |

**Datenquellen.** Per `include_str!` aus `schemas/` (seit N9):
`schemas/edit-groups.json`, `schemas/adjustments.schema.json`,
`schemas/lensfun-profiles.json`. Die Default-Presets kommen aus
`schemas/default-presets.json`.

**Ablage.** `desktop/crates/lumen-core/src/`.

### 5.2.4 `lumen-gpu`

**Zweck.** Bildentwicklung auf der GPU über wgpu 30. Port des
Fragment-Shaders aus `frontend/src/editor/shaders.ts` nach WGSL.

| Modul | Verantwortung |
|---|---|
| `device` | `Gpu` (`headless()`, `from_parts`, `share`, `is_lost`), Quelltextur |
| `pipeline` | `Developer` (`new`, `new_lazy`, Render, `evict_source`), `PassKind`, Kostenvorhersage `predict_pass_ms` |
| `params`, `masks` | `DevelopParams` und Uniform-Puffer aus `Adjustments`; `pack_masks`, `MaskSlot` |
| `shader`, `variant` | `develop_wgsl()` = per Codegen erzeugtes Prelude aus `lumen-core` + `develop.wgsl`; Pipeline-Varianten (`Variant::COUNT` 16) |
| `denoise`, `denoise_pass` | Rauschmodell auf der CPU (`estimate_noise`, `NoiseModel`), Starlet-Pässe auf der GPU |
| `detail`, `mask_effect`, `lru` | Detail-Cache, Masken-Wirkungs-Textur, LRU mit zwei Plätzen |
| `sched` | `GpuScheduler`, `Admit`, `submit_background_or_stop` |
| `thumb` | `ThumbRenderer`, `ThumbJob`: entwickelte Vorschaubilder im Hintergrund |
| `export` | `ExportRenderer::render` in Kacheln, `source_window`, 16-bit-Readback (`half_to_u16`) |
| `sharpness`, `sharpness_overlay` | Schärfemessung und Schärfe-Overlay der Lupe (N7); seit N11 `measure_with_threads` (Thread-Deckel), Urteil `verdict_stats`/`verdict` (`SHARP_MIN_BLOCKS`) und `judge_file` (Datei → Urteil auf der CPU, für `lumen-sharp-batch`) |
| `histogram`, `readback`, `timer` | Histogramm per Compute-Shader, asynchroner Readback, `GpuTimer` für `core_p95` |
| `frame_sets`, `adapter`, `half`, `error` | Frame-Sets der Gates, Adapter-Beschreibung, Float16, `GpuError` |

**Shader.** `src/shaders/`: `develop.wgsl`, `shared.wgsl`,
`mask_effect.wgsl`, `denoise.wgsl`, `detail_cache.wgsl`,
`detail_at_hw.wgsl`, `detail_at_load4.wgsl`, `histogram.wgsl`,
`sharpness_overlay.wgsl`.

**Ablage.** `desktop/crates/lumen-gpu/src/`.

### 5.2.5 `lumen-sidecar`

**Zweck.** Die Begleitdatei `<Dateiname>.lumen` neben dem Foto und die
Ordner der App.

| Modul | Verantwortung |
|---|---|
| `format`, `read` | Format Version 1 (`lumenSidecar: 1`), Lesen in Stufen: neuer, defekt, gültig (`Parsed`, `parse`) |
| `locate` | Name neben dem Foto (`beside_path`), Ausweichordner (`fallback_path`) |
| `store` | `SidecarStore` (`write`, `write_fallback`, `backup`, `disk_state`), `load`, `Loaded`, `DiskState` |
| `atomic` | `write_atomic`, auch für `settings.toml` |
| `app_dirs` | `data_dir()`, `config_dir()`, `cache_dir()` ohne das Crate `dirs` |
| `time` | `savedAt` als RFC 3339 UTC mit Millisekunden |

**Schema.** [`schemas/lumen-sidecar.schema.json`](../../../schemas/lumen-sidecar.schema.json).

**Ablage.** `desktop/crates/lumen-sidecar/src/`.

### 5.2.6 `lumen-catalog`

**Zweck.** Zentraler SQLite-Katalog der App (N6, erweitert in N7). Alle
Methoden von `Catalog` kehren sofort zurück. Ergebnisse kommen als
`CatalogEvent` über `poll()`.

```mermaid
graph LR
    subgraph App
        port["CatalogPort"]
    end
    subgraph catalog_sg["lumen-catalog"]
        cat["Catalog"]
        w["writer<br/>lumen-catalog-w"]
        r["reader<br/>lumen-catalog-read"]
        jobs["jobs<br/>lumen-job-N"]
        imp["import / walk"]
        card["card / card_import"]
        vol["volumes<br/>lumen-volumes"]
        watch["watch<br/>lumen-watch"]
        rec["reconcile"]
        side["sidecar_sync / xmp"]
        thumbs["thumbs<br/>thumbs.sqlite"]
        db[("catalog.sqlite")]
    end
    port --> cat
    cat --> w
    cat --> r
    w --> db
    r --> db
    cat --> jobs
    jobs --> imp
    cat --> card
    vol --> card
    watch --> rec
    rec --> w
    w --> side
    jobs --> thumbs
```

| Modul | Verantwortung |
|---|---|
| `catalog`, `events` | `Catalog` (Handle, `open`, `poll`), `CatalogEvent`, `FolderNode` |
| `db`, `schema` | Datei, Sperre `catalog.lock`, Migrationen, Sicherung; `ImageRow` |
| `writer`, `reader` | Einziger Schreiber `lumen-catalog-w`; Lese-Thread `lumen-catalog-read` mit eigener Verbindung |
| `query` | Bibliotheks-Abfragen als SQL; Referenz ist `lumen_core::library::query` |
| `import`, `walk`, `jobs`, `hash_job`, `prio` | Referenz-Import in drei Phasen, Job-Pool `lumen-job-N`, Hash-Job, niedrige Thread-Priorität |
| `card`, `card_import` | Kartenerkennung (`DCIM/`), Kamera-Import nach `<Fotowurzel>/JJJJ/JJJJ-MM-TT/` |
| `volumes` (+ `linux`, `windows`) | Volume-Identität, Art, online/offline |
| `watch`, `reconcile` | Watcher mit Entprellung 750 ms, Abgleich Verzeichnis ↔ Katalog |
| `sidecar_sync`, `own_writes`, `pending` | `.lumen` ↔ Katalog, angemeldete eigene Schreibvorgänge, `pending_writes` |
| `xmp` | Bewertung und Label in `<base>.xmp` |
| `thumbs` | `ThumbCache` (`thumbs.sqlite`, 400er als BLOB, 1600er als Dateien) |
| `edits`, `edit_hash` | `read_edit` ohne den Schreiber, Edit-Hash (SHA-256 über kompaktes JSON) |
| `presets`, `batch` | Lokale Presets (`PresetRow`, `PresetOrigin`), Batch-Apply und Rückgängig (N7) |
| `lumen_dir` | Lumen-Ordner (N11): Zielprüfung `check_target`/`check_move_target` (im aktuellen Ordner oder Cache, Karte, Netz, nicht leer, fremder/neuerer Katalog, Schreibprobe) und Verschieben (`plan_move`, `copy_and_verify` mit SHA-256 und `integrity_check`, `finish_move`, `discard_move`, `delete_moved_parts_except`) |
| `hooks`, `ids` | Interne Hook-Registries (`ImportHook`, `ActionHook`), Kennungen `ImageId`, `FolderId`, `JobId` … |

**Schema.** `PRAGMA application_id` = `0x4C554D4E`. Migrationen
`migrations/001_init.sql`, `migrations/002_presets.sql` (N7: Presets,
Tombstones, Batch-Rückgängig) und `migrations/003_marketplace.sql` (N9: Autor,
Veröffentlichungs- und Download-Zeit, Konto-Merkmal, höchstens ein
heruntergeladenes Preset je Server-ID) und `migrations/004_sharpness.sql` (N11:
`images.sharp_verdict`, `sharp_version`, `sharp_size`, `sharp_mtime_ns`, `sharp_sha256`, `sharp_at` =
Urteil des Schärfe-Checks samt Datei-Stand zur Messzeit); `KNOWN_VERSION` 4. Seit N11 öffnet
`Catalog::open_with_mode(paths, OpenMode::MustExist, …)` nur einen vorhandenen Katalog und legt bei
fehlendem Ordner nichts an (`OpenError::Missing`); `sharpness_candidates` (Leser) und `set_sharpness`
(Schreiber, nur `sharp_*`) bedienen den Schärfe-Lauf der App.

**Ablage.** `desktop/crates/lumen-catalog/src/`, `migrations/`.

### 5.2.7 `lumen-export`

**Zweck.** Alles am Export, was keine GPU braucht (N8).

| Modul | Verantwortung |
|---|---|
| `options` | `ExportOptions`, `Preset` (drei Vorgaben Web/Voll/TIFF), `Format`, `Size`, `MetaMode`, `Target` |
| `naming` | `stem_of`, `target_dir`, `EXPORT_DIR`; Kollision `-2`, `-3`, nie überschreiben |
| `resize` | `resize_to`: Box bis 2x, dann Lanczos3 |
| `encode`, `exif`, `icc` | JPEG/PNG 8 bit, TIFF 16 bit Deflate; EXIF aus Einzelfeldern; sRGB-ICC (`SRGB_ICC`) |
| `write` | `write_new`, `write_new_in`, `DirMode`, `ExportError`, `rename_noreplace` |

**Ablage.** `desktop/crates/lumen-export/src/`.

### 5.2.8 Plugin-Crates

**Zweck.** Formate des Plugin-Systems ohne Host. Lizenz MIT OR Apache-2.0.

| Crate | Module | Verantwortung |
|---|---|---|
| `lumen-plugin-manifest` | `model`, `validate`, `caps`, `expr`, `ids`, `paths`, `signatures`, `license`, `text` | `parse_manifest`, `validate`, `json_schema`; Ausdrucks-Minisprache für `enabled-when`/`skip-when`; Ed25519-Signaturen (`SIGNATURES`) |
| `lumen-plugin-api` | `lib`, `ui` | WIT-Paket `lumen:plugin` (`wit/since_v0.1.0/`), `LocalizedStr`, deklarative Panels (`PanelDesc`) |

Sync-Tests lesen Codeblöcke direkt aus der
[Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md).
Manifest-Schema: [`schemas/lumen-plugin.schema.json`](../../../schemas/lumen-plugin.schema.json).

**Ablage.** `desktop/crates/lumen-plugin-manifest/`, `desktop/crates/lumen-plugin-api/`.

### 5.2.9 `tools/bench` (`lumen-bench`)

**Zweck.** Leistungsmessung und harte Gates (Profile `testbox` und
`reference`).

| Modul | Verantwortung |
|---|---|
| `main`, `measure` | Decode-Stufen über `open_staged`, GPU-Zeit des Develop-Passes über `GpuTimer` (`core_p95`) |
| `gate` | Grenzen je Profil, Prüfung eines Messergebnisses; reine Funktionen |
| `catalog` | `lumen-bench catalog`: Katalog-Gates G1–G10 |
| `catalog_batch` | `lumen-bench catalog-batch` (`batch_apply_1000_ms`, N7) |
| `loupe` | Lupen-Gates (`prefetch_render_ms`, `zoom_tile_ms`, `zoom_tile_denoise_ms`, `sharpness_ms`, `sharpness_overlay_ms`) |
| `export` | `export_ms`, `export_web_ms`, `export_bg_core_p95` |
| `sharp_calib` | `lumen-bench sharpness-calib ORDNER [--labels]` (Kalibrierung Schwelle × `min_blocks`) und `sharp-batch DATEI` (Bericht `sharp_batch_ms_p50/p95`, `vmhwm_mb`, N11) |

Die Grenzwerte stehen in den [Qualitätsanforderungen](10-qualitaetsanforderungen.md).

**Ablage.** `desktop/tools/bench/src/`.

### 5.2.10 `app/lumen`

**Zweck.** Die Desktop-App (Binary `lumen`). `lib.rs` trägt alle Module,
`main.rs` ist dünn, damit Tests `LumenApp` per egui_kittest steuern. Arbeit
läuft nur in `logic()` und auf eigenen Threads. `ui()` zeichnet nur.

```mermaid
graph TD
    main["main / cli"] --> app["app: LumenApp&lt;R: Renderer&gt;"]
    app --> cmd["commands: CommandBus<br/>+ keymap"]
    app --> view["view: Bibliothek | Editor"]
    app --> bridge["catalog_bridge: CatalogPort<br/>RowCache, Textur-LRU, thumb_io"]
    app --> lib["library/"]
    app --> loupe["loupe/"]
    app --> ui["ui/"]
    app --> render["render: Renderer<br/>WgpuRenderer"]
    app --> loader["loader"]
    app --> io["io_worker (lumen-io)"]
    app --> exp["export_worker (lumen-export)"]
    app --> auto["autosave / session / start_state"]
    main --> self["selftest"]
    main --> diag["diag / diag_headless / diag_loupe"]
    bridge --> catalog[("lumen-catalog")]
    render --> gpu[("lumen-gpu")]
    exp --> export[("lumen-export")]
    io --> sidecar[("lumen-sidecar")]
    loader --> raw[("lumen-raw")]
    loupe --> raw
    cmd --> manifest[("lumen-plugin-manifest")]
    ui --> api[("lumen-plugin-api")]
    lib --> core[("lumen-core")]
    loupe --> core
    ui --> core
```

Das Diagramm ist ein Auszug: Es zeigt die wichtigsten Kanten, nicht jede
Abhängigkeit. `lumen-core` nutzen fast alle Module der App.

#### Kern

| Baustein | Zweck | Schnittstelle | Ablage |
|---|---|---|---|
| App | Bildsitzung, Laden in Stufen, Ordner blättern, `logic()`/`ui()` | `LumenApp<R: Renderer>`, `AppDeps`, `setup_context` | `src/app.rs`, `src/app/` |
| Befehlsbus | Jede Aktion aus Werkzeugleiste, Menü, Tasten und Bannern läuft als Befehls-ID. Freischaltung nach Kontext, `needs_editable`, Masken-Kontingent, `enabled_when`. | `CommandBus::{builtin, register, dispatch, is_enabled, menu}`, `Command`, `CommandContext`, `CommandEnv` | `src/commands.rs` |
| Tastenbelegung | Taste → Befehls-ID mit Konfliktschicht; Tabelle aus `lumen_core::editor::keys::BINDINGS` | `Keymap`, `Conflict` | `src/keymap.rs`, `src/input.rs` |
| Ereignisse | Interne Ereignisse für den späteren EventBus (`image-opened`, `edit-changed`, `interaction`) | `EventBus`, `AppEvent` | `src/events.rs` |
| Renderer | GPU-Anbindung hinter einem Trait; genau ein `Developer` auf dem UI-Thread; Attrappe für kittests | `Renderer`, `WgpuRenderer`, `Target`, `PrepareJob` | `src/render.rs`, `src/render/fake.rs`, `src/device.rs` |
| Laden | Besitzt das aktive `StagedOpen` | `Loader`, `LoaderEvent` | `src/loader.rs` |
| Parameter | Bearbeitungsstand → Render-Parameter, gleich für Editor und Hintergrund-Renderer | `params_for_state(state, noise) -> DevelopParams` | `src/params.rs` |
| Startzustand | Eine Regel für Editor und Export: Katalog-Zeile > passende Begleitdatei > Standard | `start_state`, `default_state_for`, `StartHint` | `src/start_state.rs` |
| I/O | Thread `lumen-io`: Ordner auflisten, Begleitdatei und YAML-Profile lesen/schreiben, der Reihe nach | `IoWorker`, `IoJob`, `IoResult` | `src/io_worker.rs` |
| Autosave, Sitzung | Autosave in die Begleitdatei, Banner und Fehlertexte je Bild | — | `src/autosave.rs`, `src/session.rs` |
| Lebenszyklus | Beenden, Grafikfehler, Neustart (seit N11 auch nach dem Verschieben des Lumen-Ordners, `move_restart_env`) | — | `src/lifecycle.rs` |
| Lumen-Ordner (N11) | Startmodus aus den Wurzeln (`start_mode`: `Open(CreateIfMissing\|MustExist)` oder `AwaitFolder`), Ordnerwahl für Onboarding/„nicht erreichbar“/Verschieben, Kurzläufer `lumen-dir-check`, `lumen-dir-move`, `lumen-dir-clean` | `StartMode`, `FolderPurpose`, `CatalogOpener` | `src/storage.rs`, `src/app.rs`, `src/catalog_bridge.rs` |
| Schärfe-Lauf (N11) | Thread `lumen-sharp-batch`: ein Bild zugleich, `judge_file`, Pause unter Lupe/Vergleich/Export, Thread-Deckel aus `CpuBudget`; Rückfrage mit Dauer, Jobleiste | `SharpBatchPort`, `SharpBatch`, `SharpEvent` | `src/sharp_batch.rs`, `src/app/sharp.rs`, `src/ui/sharp_dialog.rs` |
| Einstellungen, Texte | `settings.toml`; alle UI-Texte; Schriften; Thema | — | `src/settings.rs`, `src/strings.rs`, `src/fonts.rs`, `src/theme.rs` |

#### Katalog-Brücke

| Baustein | Zweck | Schnittstelle | Ablage |
|---|---|---|---|
| `CatalogPort` | Einziger Zugang der App zum Katalog. Echter Lauf: `lumen_catalog::Catalog`; kittests: `FakeCatalog` | Trait mit u. a. `query`, `fetch_rows`, `set_meta`, `upsert_edit`, `read_edit`, `import_folder`, `apply_batch`, `undo_batch`, Preset-Methoden, `store_thumb`, `want_1600` | `src/catalog_bridge.rs`, `tests/common/fake_catalog.rs` |
| `RowCache` | LRU mit 2 000 Zeilen, einziger Lesepfad für Zeilen in `ui()`; optimistische Meta-Änderungen | `peek` | `src/catalog_bridge/row_cache.rs` |
| Textur-LRU | Vorschaubild-Texturen, Budget nach Bytes | `TEX_BUDGET`, `TEX_BUDGET_MAX` | `src/catalog_bridge/textures.rs` |
| `thumb_io` | Vier Threads `lumen-thumb-io-{i}`: 400er-BLOB aus `thumbs.sqlite` bzw. 1600er-Datei unter `thumbs/` (ab 480 Gerätepixeln, falls vorhanden), dekodieren, per Box-Filter auf Anzeigegröße verkleinern | — | `src/catalog_bridge/thumb_io.rs` |
| Vorschaubild-Aufträge | Entwickelte Vorschaubilder anstoßen | — | `src/thumb_jobs.rs` |

#### `library/` (Bibliothek, N6)

Feste Blöcke, kein `PanelDesc`.

| Modul | Verantwortung |
|---|---|
| `state`, `states`, `pages` | Zustand gegenüber dem Katalog (`handle` aus `logic()`); Kopf, Leer-, Lade-, Fehlerzustände; Seiten für Katalogfehler |
| `grid`, `list`, `tile`, `tile_widgets`, `anchor`, `navigation` | Virtualisiertes Raster mit Roving-Fokus, Listenansicht, Kachel-Abzeichen, Scroll-Anker, Pfeiltasten-Navigation |
| `filter_bar`, `sources`, `meta_controls`, `batch_bar`, `job_bar` | Filterleiste (seit N11 mit „Schärfe“), Quellenleiste mit Ordnerbaum, Sterne/Label/Markierung, Stapelleiste, Jobleiste (seit N11 mit „Schärfe 12/480“) |
| `sharpness_mark` | Schärfe-Rahmen (zwei 2-px-Striche innen, über dem Label-Balken) und Haken/Kreuz an Kachel und Zeile (N11) |
| `import_ui`, `card_dialog`, `remove` | Ordner-Import, Kamera-Import-Dialog, Entfernen aus dem Katalog |
| `more_actions` | Slot „Weitere Aktionen“ für spätere Plugin-Bibliotheksaktionen (N7) |

#### `loupe/` (Lupe und Vergleich, N7)

| Modul | Verantwortung |
|---|---|
| `mod`, `ui`, `app` | Lupe als Bereich unter Menüleiste und Reitern (seit N11; vorher Vollbild-Dialog); Zeichnen; Verdrahtung `tick_loupe` in `logic()`; Menü unter der Lupe nach der Positivliste `MENU_UNDER_OVERLAY` |
| `open`, `prep`, `prefetch` | Decode auf `lumen-loupe-open`, Upload auf `lumen-loupe-prep`, Vorab-Laden des Fensters {aktuell, Nachbar, anderer} |
| `zoom` | Nativer 1:1-Zoom (ein Ausgabepixel = ein Bildschirmpixel) |
| `sharpness` | Schärfe-Overlay für Lupe und Vergleich (`SharpnessView`) |
| `compare`, `compare_app` | Zustand und Verdrahtung des Vergleichs zweier Bilder |

Logik dazu liegt in `lumen_core::library::{loupe, compare}` und
`lumen_core::editor::view_window`.

#### `ui/` (Zeichnen)

| Bereich | Module |
|---|---|
| Editor | `viewport`, `toolbar`, `sidebar`, `panels` (`DeclarativePanel`), `slider` (`LumenSlider`), `curve`, `histogram`, `mask_list`, `overlay/{crop, linear, radial}`, `compare` (Vorher/Nachher-Split), `banners`, `suggestion` |
| Vergleich (Bibliothek) | `library_compare` (Port von `CompareView.tsx`) |
| Presets | `preset_dialog` (Liste aus dem Katalog, Anwenden, YAML, Löschen), `step_checkboxes` |
| Batch | `batch_apply` (Dialog `batch-apply-modal`, Toast `batch-toast`); Ablauf in `src/app/batch.rs` |
| Export | `export_dialog` (Vorgabe, Format, Größe, Metadaten, Ziel) |
| Rahmen | `menubar` (Einträge aus dem `CommandBus`), `help`, `about`, `quit` |
| Barrierefreiheit | `ids` (Test-IDs = Web-`data-testid`), `a11y`, `announce` (`editor-announce`), `badge` |

Eingebaute Sektionen der Seitenleiste stehen als `PanelDesc`-Daten in
`src/builtin_panels.rs`.

#### Export, Selbsttest, Diagnose

| Baustein | Zweck | Schnittstelle | Ablage |
|---|---|---|---|
| Export-Worker | Threads `lumen-export` (Steuerung, Stapel-Queue, Render über `GpuScheduler`, `resize_to`, `encode`, `write_new_in`, Fortschritt, Abbruch) und `lumen-export-decode` (voller Decode des nächsten Bildes); höchstens 2 Bilder in der Pipeline | `ExportBackend` (`start`, `cancel`, `poll`, `running`, `set_card_roots`), `ExportWorker`, `ExportEvent`, `ExportProgress`, `ExportJobs` | `src/export_worker.rs` |
| Selbsttest | `lumen --selftest PFAD` → `selftest.json`; `--selftest-catalog ORDNER` → `catalog-selftest.json` | `selftest::run`, `SelftestReport` | `src/selftest.rs`, `src/selftest/catalog.rs` |
| Diagnose | `LUMEN_DIAG=frames` im Fenster; `library` und `loupe` ohne Fenster auf einer Offscreen-Textur | `diag_headless::run`, `Offscreen` | `src/diag.rs`, `src/diag_headless.rs`, `src/diag_loupe.rs` |
| Kommandozeile, Öffnen | `lumen [PFAD]`, Dateidialog und Drag & Drop | — | `src/cli.rs`, `src/main.rs`, `src/open_ui.rs`, `src/folder.rs` |

#### `marketplace/` (Marketplace, N9)

| Baustein | Zweck | Ablage |
|---|---|---|
| `NetPort`, `LazyNet` | Einziger Zugang der App zum Netz; startet `lumen-net` erst beim ersten Auftrag. kittests: `FakeNet` | `src/net_bridge.rs`, `tests/common/fake_net.rs` |
| `state`, `ui` | Bereich Marketplace (`View::Marketplace`, `builtin.view.marketplace`): Liste mit Genre/Sortierung/Weiterblättern, Detail, Herunterladen in den Katalog (`add_marketplace_preset`) | `src/marketplace/` |
| `previews` | Vorschaubilder dekodieren auf `lumen-mkt-img`, eigene Textur-LRU (48 MiB) | `src/marketplace/previews.rs` |
| `account` | Anmelden/Abmelden (`builtin.account.*`), Handle, „Meine veröffentlichten Presets“ mit Zurückziehen, Melden | `src/marketplace/account.rs` |
| `publish`, `preview_render`, `app/publish` | Veröffentlichen aus dem Preset-Dialog: Formular, Vorschaubild auf `lumen-export`, Handle, Upload; Server-ID am Preset (`set_preset_remote`) | `src/marketplace/publish.rs`, `src/marketplace/preview_render.rs`, `src/app/publish.rs` |

### 5.2.11 `lumen-net`

**Zweck.** Alles, was die App mit dem Server spricht (N9). Kein egui, keine GPU,
kein Katalog.

| Modul | Verantwortung |
|---|---|
| `wire` | Serde-Typen des Wire-Vertrags (`Meta`, `PresetSummary`, `PresetPage`, `PresetDownload`, `PublishRequest`, `Profile`, `OwnPreset`, `ApiError`), Fixtures `schemas/fixtures/marketplace/` |
| `client` | `ServerUrl` (nur `https://` außer Loopback), HTTP über `ureq` 3 + rustls (ring) mit Wurzeln aus dem Betriebssystem (`rustls-platform-verifier`), Zeitlimits 10 s/30 s (Veröffentlichen 120 s), keine Weiterleitungen, Größengrenzen |
| `worker` | `Net` (Thread `lumen-net`), `NetRequest`/`NetEvent`, Abbruch älterer Aufträge |
| `auth`, `pkce`, `loopback`, `browser` | PKCE S256, OIDC-Discovery unter `<Server>/auth/realms/lumen` (Endpunkte am selben Ursprung), Loopback-Empfänger `lumen-net-login` auf `127.0.0.1`, System-Browser (`lumen-net-browser`), Erneuern, Widerruf beim Abmelden, Konto-Merkmal |
| `token_store` | `TokenStore`: `KeyringStore` (Dienst `lumen`, Eintrag je Server; Linux Secret Service über libdbus, Windows Credential Manager), Rückfall `MemoryStore` |
| `error` | `NetError` mit fertigen deutschen Texten, Server-Fehlerformat `{"detail": {"code", "message"}}` |

Tests: `tests/client_local.rs`, `tests/auth_flow.rs` (gespielter Keycloak),
`tests/wire_fixtures.rs`, `tests/token_store.rs` (nie der echte Schlüsselbund)
und `tests/e2e_stack.rs` (`#[ignore]`, echter Stack über
`desktop/scripts/n9-e2e.sh`).

**Ablage.** `desktop/crates/lumen-net/src/`.

## 5.3 Verweise

- Gesamtentwurf: [Desktop-Spec](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md)
- Je Phase: [N3](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md),
  [N4](../../superpowers/specs/2026-12-01-n4-geometry-masks-design.md),
  [N5](../../superpowers/specs/2026-12-04-n5-detail-design.md),
  [N6](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
  [N7](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md),
  [N8](../../superpowers/specs/2026-12-11-n8-export-design.md)
- Plugin-System: [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md)
- Schnittstellen wie gebaut: Ledger unter [`docs/superpowers/plans/`](../../superpowers/plans/)
  (z. B. [N7-Ledger](../../superpowers/plans/2026-12-05-n7-ledger.md))
