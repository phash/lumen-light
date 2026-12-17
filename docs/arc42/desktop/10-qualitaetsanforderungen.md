# 10. Qualitätsanforderungen

Dieses Kapitel ergänzt die Qualitätsziele aus Kapitel 1 um einen Qualitätsbaum und um prüfbare
Szenarien. Die meisten Szenarien sind als automatische Gates umgesetzt (`lumen-bench`, `make -C desktop ci`,
Windows-Selbsttest). Grundregel aller Phasen: **Grenzen werden nie gelockert.** Ein rotes Gate führt zu
einer Optimierung oder zu einer Entscheidung von Manuel.

Quellen: `desktop/tools/bench/src/gate.rs` (`GateProfile::limits`, `catalog_limits`), CLAUDE.md
Abschnitt „Desktop (Phase N)“, Ledger der Phasen N2–N8 unter
[../../superpowers/plans/](../../superpowers/plans/), N7-Spec Abschnitt „Gemessene Grenzen“
([../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md)).

## 10.1 Qualitätsbaum

```mermaid
graph LR
  Q["Qualität Lumen Desktop"]
  Q --> P["Leistung"]
  Q --> F["Funktionale Treue"]
  Q --> R["Robustheit / Datensicherheit"]
  Q --> B["Barrierefreiheit / Bedienung"]
  Q --> W["Wartbarkeit / Portabilität"]

  P --> P1["Öffnen: Vorschau, bearbeitbar, voll"]
  P --> P2["Interaktive Frames: core, edit, heavy, detail"]
  P --> P3["Bibliothek: Katalog G1–G10"]
  P --> P4["Lupe/Zoom/Schärfe N7"]
  P --> P5["Export N8"]
  P --> P6["Speicherbudget"]

  F --> F1["Look = Web-Renderer: Goldens"]
  F --> F2["Logik = TS-Orakel: Vektoren"]
  F --> F3["Kachel-Export = ganzes Bild"]

  R --> R1["Begleitdatei nie zerstören"]
  R --> R2["Karte nie beschreiben"]
  R --> R3["Katalog: Sperre, Sicherung, Migration"]
  R --> R4["GPU-Verlust, OOM, Panik"]

  B --> B1["Tastatur für jede Aktion"]
  B --> B2["AccessKit-IDs = Web-testids"]
  B --> B3["Ansagen über Live-Regionen"]

  W --> W1["Linux + Windows, gleiche Tests"]
  W --> W2["Schema-/Konstanten-Sync per Codegen und Tests"]
```

## 10.2 Messprofile

| Profil | Rechner | Rolle |
|---|---|---|
| `testbox` | i5-9400, Intel UHD 630 (Mesa anv) | CI-Profil in `ci.sh`; Grenzen etwa 2x Reference (Ruling 12). |
| `reference` | Zielrechner (Spec-Werte) | Abnahmeprofil; wird von Hand gemessen. |

Messregeln:

- `ci.sh` macht genau einen Lauf `lumen-bench --gate testbox --retry-red-frames --runs 5`. Ein rotes
  Frame-Gate wird einmal neu gemessen und zählt nur rot, wenn es auch in der Wiederholung rot ist
  (Manuel 2026-12-09, 4C).
- Serien (`bench5.sh`, `bench-catalog.sh`) starten nur auf ruhiger testbox (`scripts/ruhige-testbox.sh`:
  kein fremder tb-run-Slot, PSI cpu avg300 < 5 %). Ein roter Einzellauf wird einmal wiederholt
  (Manuel 2026-12-07).
- Software-Adapter (DX12-WARP in der Windows-VM) messen keine Leistung. GPU-Gates sind dort nur mit
  `--allow-software` ein gezählter SKIP, sonst FEHLER.

## 10.3 Leistungsgates

Alle Werte in ms, sofern nicht anders angegeben. „hart“ = Exit 1 bei Verfehlen, „Warnung“ = nur
Hinweis, „Bericht“ = nie Exit 1.

### Öffnen und Bearbeiten (`lumen-bench --gate`, Z6III-NEF)

| Gate | Messung | testbox | reference | Art |
|---|---|---|---|---|
| Vorschau (`preview_ms`) | eingebettete Vorschau sichtbar | 300 | 150 | hart |
| bearbeitbar (`editable_ms`) | Proxy bearbeitbar (inkl. Rauschschätzung) | 2 000 | 1 250 (F8) | hart |
| bearbeitbar, Warnziel | `editable_target_ms` | 1 000 | 500 | Warnung |
| voll (`full_ms`) | voller Decode | 3 000 | 1 500 | hart |
| `core_p95` | Frame-Set Kernregler inkl. Tonkurve | 8 | 8 | hart |
| `edit_p95` | `FRAME_EDIT`: Linse D7100-Profil + 1 Verlauf + 1 Radial | 8,8 | 8,8 | hart |
| `heavy_p95` | 4+4 Masken, Linse, TCA | 9,6 | 9,6 | hart |
| `heavy_drag_p95` | Maskenzug auf dem Drag-Proxy | 8 | 8 | hart |
| `detail_p95` | Frame-Set `detail`, alle vier Detailstufen, Caches warm | 9,6 | 9,6 | hart |
| `denoise_drag_ms` | Vorpass + Detail-Cache + Develop auf dem 960er-Ziehbild | 16 | 16 | hart |
| `denoise_proxy_ms` | Entrauschen auf dem Proxy beim Loslassen | 114 | 114 | hart |

Die Frame-Gates prüfen strikt kleiner als die Grenze (`stufe` in `desktop/tools/bench/src/gate.rs`). Ein Messwert genau auf der Grenze ist rot.

### Export (N8)

| Gate | Messung | testbox | reference | Art |
|---|---|---|---|---|
| `export_ms` | Vorgabe Voll, JPEG 92 | Bericht (Mittel der Serie 6 015) | < 3 000 | reference hart |
| `export_web_ms` | Vorgabe Web | Bericht | Bericht | Bericht |
| `export_bg_core_p95` | Frame-Set `core_p95` während eines 5er-Stapel-Exports | < 8 | < 8 | hart |

### Lupe, Zoom, Schärfe, Batch (N7)

| Gate | Messung | testbox | reference | Art |
|---|---|---|---|---|
| `prefetch_render_ms` | Upload 2560 + Develop `frame_edit` | 40 | 40 | hart |
| `zoom_tile_ms` | 1:1-Kachel inkl. `measure_tile` | 250 | 150 | hart |
| `zoom_tile_denoise_ms` | 1:1-Kachel mit Entrauschen | 700 | 350 | hart |
| `sharpness_ms` | Schärfemessung `measure` auf `Full` | 150 | 95 | hart |
| `sharpness_overlay_ms` | Kanten-Pass, warm, nach Vorarbeit | 1,7 | 0,8 | hart |
| `sharpness_tile_ms` | Kachelmaske allein | Bericht | Bericht | Bericht (Manuel 3b) |
| `prefetch_render_denoise_ms` | Vorab-Entwickeln mit `detail`, kalt | Bericht | Bericht | Bericht |
| `catalog-batch` (`batch_apply_1000_ms`) | Preset auf 1 000 Bilder in einer Transaktion | 1 500 | 600 | hart |
| `ZOOM_PEAK_MB` | GPU-Allocator-Delta ab Öffnen der Lupe | 607 MB | 607 MB | Grenze laut Spec |
| CPU-Speicherbudget Lupe | `cpu_peak_mb` (`VmHWM` ab Öffnen der Lupe, inkl. ruhender Editor-Sitzung) | ≈ 850 MB | ≈ 850 MB | Spec-Budget, gemessen mit `LUMEN_DIAG=loupe` |

Messstand Budget: `cpu_peak_mb` 738,0 MB (Erstlauf) und 738,3 MB (Wiederholung) nach N7 Task 16.

### Katalog und Bibliothek (`lumen-bench catalog`, N6)

| Gate | Wert | testbox | reference | Art |
|---|---|---|---|---|
| G1 | `catalog_open_ms` | 500 | 200 | hart |
| G1b | `catalog_open_10k_ms` | 800 | 300 | Warnung |
| G1c | `app_start_ms` | 1 500 | 800 | Warnung |
| G2 | `grid_frame_p95_ms` | 8 | 4 | hart |
| G2b | `grid_frame_max_ms` | 16 | 10 | Warnung |
| G3 | `thumb_visible_p95_ms` (nur Kacheln, die ohne Vorschaubild sichtbar werden) | 400 | 150 | hart |
| G3b | `thumb_cached_p95_ms` (nur sichtbare Kacheln, 12 Sprünge) | 50 | 33 | hart |
| G4 | `import_placeholders_ms` | 2 000 | 1 000 | hart |
| G5 | `import_thumbs_s` (5 000 Bilder; `--quick` 1 000 Bilder = ein Fünftel) | 360 s | 180 s | hart |
| G6 | Kamera-Import gegen Vergleichskopie (`card_copy_pct_of_baseline`) | ≥ 90 %, nur Bericht | ≥ 90 % und ≥ 600 MB/s | reference hart |
| G7 | `query_p95_ms` | 10 | 5 | hart |
| G8 | `meta_batch_ms` | 50 | 25 | hart |
| G9 | `bg_core_p95` (Frame-Set `core_p95` unter Hintergrundlast) | 8 | 8 | hart |
| G9e | `bg_edit_p95` (`FRAME_EDIT` unter Last) | 8,8 | 8,8 | hart |
| G9b | `bg_frame_latency_p95` | 12 | 10 | hart |
| G10 | `rss_delta_mb` (10 000 Bilder gegen leere App) | 400 MB | 400 MB | Warnung |

G6 ist auf testbox nur Bericht (Manuel 2026-12-08): die DRAM-lose testbox-SSD bricht nach etwa 2 GB ein,
das Verhältnis schwankte zwischen 69 und 134 %.

## 10.4 Leistungsszenarien

| ID | Auslöser | Erwartete Reaktion | Messung |
|---|---|---|---|
| L1 | Nutzer öffnet ein 24-MP-RAW. | Eingebettete Vorschau, dann bearbeitbarer Proxy, dann volles Bild in drei Stufen (`StageEvent::Preview` → `Editable` → `Full`). | `preview_ms`, `editable_ms`, `full_ms` |
| L2 | Nutzer zieht einen Regler. | Jeder Frame unter 8 ms GPU-Zeit (Kernregler) bzw. 8,8 ms mit Linse und Masken. | `core_p95`, `edit_p95` |
| L3 | Nutzer zieht am Entrauschen-Regler. | Render auf dem Ziehbild (`Target::DenoiseDrag`) in unter 16 ms. | `denoise_drag_ms` |
| L4 | Nutzer scrollt durch 10 000 Bilder. | Raster bleibt flüssig; sichtbare Kacheln bekommen schnell ein Vorschaubild. | G2, G3, G3b |
| L5 | Import läuft im Hintergrund, Nutzer bearbeitet. | Editor-Frames bleiben unter den Vordergrund-Grenzen. | G9, G9e, G9b |
| L6 | Nutzer blättert in der Lupe. | Nachbarbild ist vorab entwickelt. | `prefetch_render_ms` |
| L7 | Nutzer zoomt in der Lupe auf 1:1. | Kachel in voller Auflösung ohne Leerfläche. | `zoom_tile_ms`, `ZOOM_PEAK_MB` |
| L8 | Nutzer exportiert einen Stapel und bearbeitet weiter. | Export läuft über den `GpuScheduler`, der Editor bleibt flüssig. | `export_bg_core_p95` |
| L9 | Nutzer wendet ein Preset auf 1 000 Bilder an. | Eine Katalog-Transaktion unter 1 500 ms (testbox). | `catalog-batch` |

## 10.5 Szenarien funktionale Treue

| ID | Szenario | Prüfung |
|---|---|---|
| T1 | Ein Bild sieht in der App aus wie im Web-Editor. | Goldens aus dem WebGL-Renderer, Toleranz max 2/255; Zeile `geprueft 76, ersetzt 2, Stufe fehlt 0, PNG fehlt 0` (`lumen-gpu/tests/goldens.rs`). |
| T2 | Editor- und Bibliothekslogik rechnet wie das TypeScript-Original. | Referenzvektoren aus `frontend/scripts/vectors/`, Drift-Prüfung `LUMEN_VECTORS_CHECK=1 pnpm vectors` (Toleranz 1e-14 relativ). |
| T3 | Regler auf 0 ändern das Bild nicht gegenüber N4. | `regler_null.rs`, Hashes nur für UHD 630 anv mit gleichem `driver_info`. |
| T4 | Der Export in Kacheln entspricht dem ganzen Bild. | `lumen-gpu/tests/export_tiles.rs`: Anteil Werte > 1/255 ≤ 0,01 %, je Kachelkante höchstens 2; auf Software-Adaptern 0,1 % (`ANTEIL_SW`). |
| T5 | Der Proxy entspricht dem vollen Decode. | `proxy_parity.rs`. |
| T6 | Entrauschen bleibt sichtbar stabil. | Desktop-Sicht-Goldens `tests-fixtures/goldens-desktop/Panasonic_DC-G9/`, Toleranz 2/255. |

## 10.6 Robustheitsszenarien

| ID | Auslöser | Erwartete Reaktion | Beleg |
|---|---|---|---|
| R1 | Begleitdatei `.lumen` stammt von einer neueren Version. | Datei bleibt unberührt, kein `.bak`. | CLAUDE.md „Begleitdatei“, Leseregel N4 |
| R2 | Begleitdatei ist defekt. | Vor dem Überschreiben entsteht eine `.bak`. | `lumen-sidecar` |
| R3 | Bildordner ist nicht beschreibbar. | Begleitdatei landet still im Ausweichordner `<data_dir>/sidecars/`. | `lumen-sidecar` |
| R4 | Speicherkarte steckt. | Auf der Karte wird nichts geschrieben, auch keine `.lumen`/`.xmp` (A47). Import kopiert mit Temp-Name, `fsync`, `rename`. | N6-Spec |
| R5 | SD-Karte wird während des Decodes gezogen. | Kein SIGBUS: Decode auf einer Kopie (`read_all()`), Wechseldatenträger nie per mmap. | N2 F7, N6 „Lesemodus“ |
| R6 | Zweite App-Instanz startet. | Exklusive Sperre `catalog.lock`, zweite Instanz zeigt eine Fehlerseite. | `lumen-catalog/src/db.rs` |
| R7 | Katalog muss migriert werden. | Nie ohne Sicherung, nie von älterer Version; Sicherung `backups/catalog-v{alt}-….sqlite`, die letzten 3. | N6-Spec |
| R8 | Grafikfehler/Geräteverlust. | Neustart mit Zähler `LUMEN_RESTARTS`; zweiter Neustart binnen 60 s → Fehlerseite. Caches leeren sich (`invalidate_caches()`). | CLAUDE.md App-Umgebungsvariablen |
| R9 | Export-Thread gerät in Panik. | Fehler `ERR_THREAD_PANIC`, App läuft weiter. | `app/lumen/src/export_worker.rs` |
| R10 | Exportziel existiert schon. | Nie überschreiben: Namenskollision `-2`, `-3`, atomares Schreiben (`RENAME_NOREPLACE`, Rückfall harter Link). | N8-Spec E20 |
| R11 | Fester Exportordner liegt auf einer erkannten Karte. | Export wird abgelehnt (E15). | N8-Spec |
| R12 | GPU-Speicher reicht für Vorab-Render der Lupe nicht. | Vorab-Laden für die offene Lupe wird abgeschaltet, das aktuelle Bild bleibt. | N7-Ledger Task 5 |
| R13 | Hintergrundauftrag ist zu teuer. | `GpuScheduler` lehnt mit `ERR_TOO_EXPENSIVE` ab. | CLAUDE.md N6 |
| R14 | App stürzt nach dem COMMIT einer Preset-Anwendung ab. | Begleitdateien sind beim nächsten Start da. | N7-Abnahme Punkt 7c |

## 10.7 Barrierefreiheit und Bedienung

| ID | Szenario | Umsetzung |
|---|---|---|
| A1 | Jede Aktion ist per Tastatur erreichbar. | Jede Aktion läuft als `builtin.*`-Befehl über den `CommandBus`; Tastentabelle `lumen_core::editor::keys::BINDINGS` ist die einzige Quelle, auch für den Hilfedialog. |
| A2 | Tastenkürzel greifen nur im richtigen Bereich. | Scopes `Global`, `Editor`, `Library`, `Loupe`, `Compare` (`keys.rs`); Einzeltasten gesperrt bei Eingabefeld oder offenem Popup (`shortcut_gate`). |
| A3 | Screenreader findet alle Bedienelemente. | AccessKit-`author_id` = exakte Web-`data-testid`-Namen (`ui/ids.rs`), Vollständigkeit prüft `tests/ui_ids.rs`. |
| A4 | Zustandsänderungen werden angesagt. | Unsichtbare Live-Regionen `editor-announce` und `library-announce`. |
| A5 | Tab-Reihenfolge ist vorhersehbar. | Viewport → Griffe → Seitenleiste (N4). |
| A6 | Texte sind deutsch und vollständig darstellbar. | Alle UI-Texte in `strings.rs` (Test `strings_only.rs`), Schriften eingebettet. |
| A7 | Bedienung mit Orca. | Teil der N7-Abnahme (Punkt 10), offen. |

## 10.8 Portabilität und Wartbarkeit

- Linux und Windows (MSVC) bauen und testen dieselben Testbinaries. Windows-VM auf DX12-WARP:
  N7 Task 17 mit 175 Testbinaries `GESAMT FAILED=0`.
- `make -C desktop ci`: `fmt --check`, `clippy -D warnings`, Tests, `cargo deny`.
- Shader-Konstanten kommen per Codegen aus `lumen-core` (`lumen_gpu::shader::develop_wgsl()`),
  Test `lumen-gpu/tests/wgsl_codegen.rs`.
- Fixture-Budget lumen-core 2 MiB als Test (`tests/fixture_budget.rs`).

Offene Punkte zu diesen Anforderungen stehen in
[Kapitel 11](11-risiken-technische-schulden.md).
