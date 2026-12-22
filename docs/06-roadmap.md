# 06 · Roadmap

Granularität: wochenweise. Jede Phase endet mit einem Demo-fähigen Stand. Annahme: ~10–15 Stunden Entwicklung pro Woche (Side-Projekt-Tempo).

**Stand 2026-12-22:** Desktop-App (Phase N) mit N0–N11 umgesetzt und gemergt, 0.1.0 noch nicht veröffentlicht. Der Server betreibt nur noch Marketplace und Download-Seite. Offenes steht im Abschnitt „Aktuell offen“ unten.

## Iteration-Übersicht

| It. | Thema | Status |
|---|---|---|
| 0 | Grundordnung (Git, arc42, Spec/Plan-Dirs) | ✓ abgeschlossen |
| 1 | Backend test-tauglich (testcontainers, Pytest) | ✓ abgeschlossen |
| 2 | Vite-Frontend-Skelett (5 Routes, Vitest) | ✓ abgeschlossen |
| 3 | Architektur-Update (Keycloak + Garage + Caddy in Doku) | ✓ abgeschlossen |
| 4 | Backend auf Keycloak (`/auth/*` raus, JWK-Verifikation rein, JIT-User-Provisioning) | ✓ abgeschlossen |
| 5 | Frontend Auth (OIDC via `react-oidc-context`, AuthGuard) | ✓ abgeschlossen |
| 6 | Image-Storage (Garage, Pre-Signed URLs, Library-UI) | ✓ abgeschlossen |
| 7 | Production-Deployment (`docker-compose.prod.yml`, Caddyfile, Realm-Hardening) | ✓ abgeschlossen |
| 8+ | Editor-Logik aus Prototyp extrahieren, Slider, Histogramm, Export | ✓ abgeschlossen |
| 17–19 | Multi-Mask-Architektur, lineare + radiale Verlaufsfilter, Preset-Persistenz | ✓ abgeschlossen |
| E1 | HSL-Farbmischer (8 × 3 = 24 Slider, Bell-Function-Weighting) | ✓ abgeschlossen |
| E2 | Tonkurve (Monotone-Hermite, 256-LUT-Texture) | ✓ abgeschlossen |
| E3 | Sharpening + Noise-Reduction (Unsharp + Bilateral) | ✓ abgeschlossen |
| E4 | Face-Detection (TF.js, opt-in Consent, Smart-Suggestion-Boost) | ✓ abgeschlossen |
| E5 | Auto-Straighten (Sobel + Hough-Voting) | ✓ abgeschlossen |
| F1 | Preset-Marketplace (publish/apply/fork/report, Auto-Hide, Profil) | ✓ abgeschlossen |
| D1/D2/D4/D6 | Editor-Refactor + Wireformat camelCase + Tests | ✓ abgeschlossen |
| P1 | Bearbeitungs-Profile: YAML-Export/Import, Schritt-Checkboxen, Batch-Anwendung | ✓ abgeschlossen |
| SEO1 | Bilingual DE+EN + GEO/SEO/AEO-Politur (2026-06-09) | ✓ abgeschlossen |
| H1 | Szenenbezogene Tonabbildung (Prozessversion 2, Schulter + Path-to-White) | ✓ abgeschlossen |
| H1b | 16-bit-RAW-Dekodierung in Half-Float-Textur (weniger Banding, kein Headroom) | ✓ abgeschlossen |
| H2 | Lighttable: Sterne, Farblabels, Aussortieren | ✓ abgeschlossen (H2a, H2b, H2c, H2d) |
| N | Desktop-App (Rust, egui + wgpu), löst den Web-Editor ab | N0–N5 umgesetzt (Abnahmen N2–N4 und Go/No-Go N0 bei Manuel, N5 abgenommen), N6 bis N8 umgesetzt und gemergt (Abnahmen bei Manuel), N9 umgesetzt, gemergt (#93) und deployt 2026-12-19, N10 umgesetzt und gemergt (#94, Publish von 0.1.0 offen), N11 umgesetzt und gemergt (#101, Abnahme offen) |

## Phase 1 · Bildverarbeitung im Browser ✓

**Demo-Stand:** Bild reinziehen, alle Slider bewegen (12 globale + 24 HSL + Tonkurve), Vorher/Nachher (Bypass-Hold + Compare-Split), exportieren als JPEG/PNG.

## Phase 2 · Auth & Presets ✓

**Demo-Stand:** Account in Keycloak anlegen, einloggen, Preset speichern, auf zweitem Gerät einloggen (SSO), dort Preset wiederfinden. JIT-User-Provisioning legt 10 Default-Presets an (4 Looks + 6 Genres).

## Phase 3 · RAW-Decoding ✓

**Demo-Stand:** Original-RAW (CR2/CR3/NEF/ARW/DNG/RAF/RW2/ORF) öffnet via libraw-wasm in einem Web-Worker; embedded-JPEG-Vorschau in unter 5 s, Voll-Decode danach.

## Phase 4 · Beschnitt, Drehung, Objektivkorrektur ✓

**Demo-Stand:** Bild schief? Begradigen oder Auto-Straighten (E5). Beschneiden mit pixelgenauem Output (Canvas resized auf cropSize × imageDims). Objektiv aus EXIF erkannt (18 Profile aus Lensfun) → Verzerrung + Vignette automatisch korrigiert.

## Phase 5 · Lokale Anpassungen ✓

**Architektur:** Single-Fragment-Shader mit Uniform-Arrays (`MAX_LINEAR_MASKS=4`, `MAX_RADIAL_MASKS=4`) und uniform-driven Loops — kein FBO-Pingpong. Mask-Overlays rechnen Output-UV ↔ Source-UV via `forwardUvTransform` / `invertUvTransform`, damit der User auf dem gecropten Output dragged und die Maske trotzdem im Source-System landet.

**Demo-Stand:** Himmel mit Verlaufsfilter abdunkeln, Gesicht mit Radial aufhellen, Preset speichern und auf zweitem Bild laden.

## Phase 6 · Polish & Deployment

| Iteration | Aufgabe | Status |
|---|---|---|
| 6 | Image-Storage (Garage, /images/*-Endpoints, Library-UI) | ✓ |
| 7 | Production-Deployment (compose.prod, Caddyfile mit CSP/HSTS, Realm-Hardening, Redis für Multi-Worker-Rate-Limit) | ✓ |
| 8 | UI-Polish, Tastatur-Shortcuts vollständig, Touch-Optimierung, Mobile-Hamburger im Header | ✓ (Tooltips, Sektions-Reihenfolge, Mobile-Burger, Pinch-Zoom + Touch-Pan im Editor-Viewport) |
| 9 | PWA-Manifest, Service Worker (offline-fähiger Editor) | ✓ (Stale-While-Revalidate-SW, manifest.webmanifest, theme-color, installierbar) |
| 10 | Beta-Test mit 5–10 echten Usern, Bug-Backlog, Release-Notes, Selfhosting-Anleitung | ⏳ offen (Selfhosting ist im README + Runbook drin, Beta-User + Release-Notes fehlen) |

## Phase E · Power-Tools ✓ (alle 5 Items)

E1 HSL · E2 Tonkurve · E3 Sharpen+Noise · E4 Face-Detection (opt-in DSGVO) · E5 Auto-Straighten — siehe entsprechende Specs in `docs/superpowers/specs/`.

## Phase F · Marketplace

| Item | Aufgabe | Status |
|---|---|---|
| F1 | Preset-Marketplace MVP (publish/apply/fork/report, Auto-Hide, Profil) | ✓ |
| F2 | Credits-System (Creator-Earnings, Stripe-Kauf) | ⏸ deferred (Rechtsform/AGB nötig) |

## Phase G · Pro-Korrekturen (RawTherapee-inspiriert)

Recherche-Output siehe `docs/superpowers/specs/2026-04-28-phase-g-pro-corrections.md`.

| Item | Aufgabe | Status |
|---|---|---|
| G1 | Highlight Recovery Blend-Modus (geclippte Channels auf unclipped-Mittel pullen) | ✓ |
| G2 | Local Contrast / Clarity (Unsharp-Mask im Y-Kanal, 5x5-Gauss) | ✓ |
| G3 | TCA-Korrektur (per-Channel-Distortion fuer R/B) | ✓ |
| G4 | Lensfun-DB-Migration mit Stuetzstellen-Interpolation | ⏸ Backlog |

## Phase H · Pipeline & Workflow (darktable-/REAPER-inspiriert, geplant)

Ergebnis der Recherche vom 2026-11-11. darktable steht unter GPL-3.0: Wir übernehmen nur Ideen und veröffentlichte Algorithmen, keinen Code.

| Item | Aufgabe | Aufwand | Status |
|---|---|---|---|
| H1 | Szenenbezogene Tonabbildung: Belichtung, Weißabgleich und Kontrast rechnen auf linearem Licht, erst am Ende bildet eine Sigmoid-/AgX-Kurve auf den Bildschirm ab. Ziel: Lightroom-artiges Verhalten, keine Farbverschiebung in hellen Lichtern. Bestehende Presets brauchen einen Kompatibilitätspfad (Pipeline-Version im Edit-State). Umgesetzt als `processVersion` 1/2 (fehlt = 1), Spec `docs/superpowers/specs/2026-11-11-h1-scene-referred-tonemapping-design.md`. Follow-up H1b siehe nächste Zeile. | M | ✓ abgeschlossen |
| H1b | 16-bit-RAW-Dekodierung (`outputBps: 16`) in eine `RGB16F`-Half-Float-Textur für Live-Vorschau, Vorschaubild und Full-Res-Export; JPEG/PNG bleiben 8 bit. Gewinn ist Präzision (weniger Banding in gepushten Tiefen), **kein** Headroom — libraw klemmt bei Weiß. Fallback auf 8 bit bei `deviceMemory` < 4 oder fehlgeschlagenem Upload. Spec `docs/superpowers/specs/2026-11-11-h1b-float-pipeline-design.md`. Nachtrag: die libraw-Optionen waren als snake_case wirkungslos (libraw-wasm liest camelCase); seit `fix/raw-camera-wb` dekodieren RAWs mit Kamera-WB („Wie Aufnahme"), sRGB und gedrosselter Auto-Helligkeit (`autoBrightThr` 0.005), ohne neue Prozessversion (Prod hatte 0 Bilder). | M | ✓ abgeschlossen |
| H2 | Lighttable in der Bibliothek: Sterne (0–5), Farblabels, Filter danach, Tastatur-Aussortieren (Vorschau groß, Taste vergeben, nächstes Bild), Vergleichsansicht. Braucht Migration für Bewertung/Label pro Bild und `GET /images`-Filter. Spec: `docs/superpowers/specs/2026-11-11-h2-lighttable-design.md`. **H2a ✓** Vorschaubilder pro Bild (Migration 013, `PUT /images/{id}/thumbnail`, Backfill, Listen-Vorschau). **H2b ✓** Raster/Sterne/Labels/Markierung/Filter (Migration 014, `PATCH /images[/{id}]`, Filter-/Sortier-Parameter an `GET /images`). **H2c ✓** Lupe (Vollbild, Blättern, Auto-Weiter), Vergleich zweier Bilder, Lightroom-Einzeltasten (abschaltbar), Cheatsheet-Abschnitt „Bibliothek". **H2d ✓** Nacharbeiten: Lupe mit Zoom 1:1 (Z/Klick, Original bei JPEG/PNG, Vorschau bei RAW), Einzeltasten in der Listenansicht, Filter „Ohne Label" (`colorLabel=none`), Filterzustand in der URL. | M | ✓ fertig |

Weitere Kandidaten aus derselben Recherche (Backlog):
- Zentrale Aktionsliste mit frei belegbaren Tasten, Befehlspalette und beschrifteter Undo-Historie (REAPER) (M)
- Virtuelle Kopien/Snapshots pro Bild + Export-Warteschlange mit Dateinamen-Vorlagen und ZIP (M)
- Tone Equalizer mit kantenerhaltender Maske, Masken-Verfeinerung an Motivkanten (M)
- Klein (S): „Inpaint opposed“ für die Lichter-Rekonstruktion, Vektorskop, Fokus-Peaking, Warnung für Überbelichtung/Farbraum, Shift-Feinjustierung und Mausrad an Reglern, neutralgraues Theme

## Phase N · Desktop-App (Rust, egui + wgpu)

Spec: `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md`. Der Web-Ansatz trägt nicht (jedes RAW muss erst hochgeladen werden). Lumen wird eine native Desktop-App für Linux und Windows, Workspace `desktop/`. Der Server schrumpft auf Marketplace, Admin, Feedback und App-Download. **Nach dem ersten nutzbaren Stand (N-MVP: N0–N2, reduzierte N6, N8, etwa 8 Wochen) wird der Web-Editor abgeschaltet**; der Server-Teil von N9 wird dafür vorgezogen und parallel zu N2–N6 gebaut.

| M | Inhalt | Schätzung | Status |
|---|---|---|---|
| N0 | Spike mit Go/No-Go, Golden-Generator, Workspace, `make ci` | 1 Wo | ✓ fertig, Entscheidung offen: S1 grün (Handtest offen), S2/S4/S5 grün, S3 gelb (voller Decode Z6III 1,76 s statt < 1,5 s; Vorschlag OpenMP). Ergebnis: `docs/superpowers/specs/2026-11-27-n0-spike-results.md` |
| N1 | `lumen-core`: reine Module portiert, Referenzvektoren grün | 1,5 Wo | ✓ fertig 2026-11-29: alle reinen Editor- und Bibliotheksmodule, Vektoren aus dem TS-Code (`pnpm vectors`, Check-Modus in `ci.sh`), WGSL-Konstanten-Sync, Fixture-Budget 2 MiB als Test. Voller `ci.sh`-Lauf auf testbox 2026-11-29 04:38 gruen (desktop inkl. `bans ok, licenses ok`, frontend inkl. `LUMEN_VECTORS_CHECK=1 pnpm vectors`, backend 530 Tests). Plan: `docs/superpowers/plans/2026-11-28-n1-lumen-core.md` |
| N2 | `lumen-raw` + `lumen-gpu`: Decode in drei Stufen, Proxy, PV1/PV2, 10 Grundregler, Histogramm, Goldens grün | 2 Wo | Umsetzung fertig 2026-11-29, **Abnahme offen: Benchmark-Gate rot (F8, F10)**, Entscheidung bei Manuel: `open_staged` (Vorschau → bearbeitbar → voll, Abbruch), `DecoderRegistry` (LibRaw + `image`), Magic Bytes, Nikon-HE-Meldung, OpenMP Standard; WGSL-Konstanten per Codegen, PV1-Snapshot, Dynamik/Sättigung/HSL-Mischer, Histogramm per Compute, `core_p95` per Zeitstempel. Goldens 54/54 grün auf anv, llvmpipe, radv und DX12-WARP (Windows-VM: 37 Testbinaries grün). Benchmark-Gate `lumen-bench --gate`: **rot** auf testbox (`core_p95` 9,2 ms > 8 ms, F10) und auf CachyTop (bearbeitbar 1,13–1,18 s > 1 s, F8), beides offen bei Manuel. Plan: `docs/superpowers/plans/2026-11-29-n2-raw-gpu.md`, Ledger `...-n2-ledger.md` |
| N3 | Editor-UI: Sidebar, HSL, Kurven-Editor, Undo/Redo, Bypass, Vergleichs-Split, Auto-Ton/WB, WB-Pipette | 2 Wo | Umsetzung fertig 2026-12-01, **Abnahme offen: Handabnahme und F9 (entsperrter Bildschirm) bei Manuel**. App-Crate `desktop/app/lumen` (eframe/egui 0.37): Öffnen per Dialog/Kommandozeile/Drag & Drop (X11, Windows; Wayland ohne, Entscheidung (a)), Ordner blättern mit ←/→, 10 Grundregler, HSL, Tonkurve (GPU-Stufe 7c), Bypass, Vergleichs-Split, Auto-Ton/WB, WB-Pipette, Zoom/Schwenk, Undo/Redo, Tastenkürzel samt Hilfe, Autosave in die Begleitdatei `<datei>.lumen` (Crate `lumen-sidecar`, Ausweichordner, Fingerabdruck, Konflikte), Befehlsbus und Seitenleiste aus `PanelDesc` (Plugin-Nahtstellen), Beenden mit Speichern, Neustart nach Grafikfehler, `LUMEN_DIAG`. Goldens 56/56 (anv, lavapipe, radv, WARP). Voller `ci.sh` grün 2026-12-01 (testbox-Gate `core_p95` 7,42 ms mit Kurve); Reference-Gate grün (bearbeitbar 1 177 ms ≤ 1 250 ms). Windows-VM: Selbsttest im echten egui-Fenster `ok`, 73 Testbinaries grün. Plan: `docs/superpowers/plans/2026-11-30-n3-editor-ui.md`, Ledger `...-n3-ledger.md` |
| N4 | Geometrie und Masken: Crop, Begradigen, Auto-Straighten, Linse/TCA/Vignette, 4+4 Masken mit Overlays | 2 Wo | Umsetzung fertig 2026-12-03, **Abnahme offen: Handabnahme bei Manuel**. Crop mit acht Griffen, Seitenverhältnissen und Tasten (Rahmen = Ergebnis auch gedreht), Begradigen + Auto-Begradigen per Readback, Objektivkorrektur (Verzeichnung, Vignette, TCA) mit Lensfun-Profil-Automatik beim Öffnen eines RAW (ohne Undo-Schritt, ohne Schreiben), 4 Verläufe + 4 Radialmasken mit Overlays, Maskenliste und Lokal-Panel; Naht für spätere Rastermasken (Bindung 7, Leseregel „unbekannter Tag = neuere Version“). GPU: Geo/Masken-Puffer, 8 Pipeline-Varianten, gecachte Masken-Wirkungs-Textur (Manuel E2 = A). Neue harte Gates: `edit_p95` < 8,8 ms, `heavy_p95` < 9,6 ms, `heavy_drag_p95` < 8 ms. Goldens 70/70 (anv, lavapipe, radv, DX12-WARP). Voller `ci.sh` 2026-12-03 grün (inkl. `audit` nach Anhebung `react-router-dom` 7.18.7 wegen zweier neuer Advisories); testbox `core_p95` 7,25, `edit_p95` 8,29, `heavy_p95` 8,66–8,81, `heavy_drag_p95` 4,05–4,13 ms; Reference-Gate grün (Radeon 680M: 1,17 / 1,43 / 1,60 / 0,52 ms, bearbeitbar 1 136 ms). Windows-VM: 84 Testbinaries grün, Selbsttest mit Geometrie `ok`. Plan: `docs/superpowers/plans/2026-12-01-n4-geometry-masks.md`, Ledger `...-n4-ledger.md` |
| N5 | Lichterrettung, lokaler Kontrast, Schärfen, Rauschminderung mit Pass-Cache | 1,5 Wo | Umsetzung fertig 2026-12-05, gemergt 2026-12-11 (#83), **abgenommen von Manuel 2026-12-06**. Lichterrettung, Schärfen und lokaler Kontrast 1:1 wie im Web-Shader (Goldens `highlight-recovery-max`, `sharpness-max`, `local-contrast-max` grün, Regler 0 bytegleich N4). Entrauschen neu (Manuel 1b, keine Prozessversion 3): Starlet-Wavelet (5 Stufen, Fragment-Vorpass) mit nicht-negativer Garrote, kantengeführter Farb-Schwelle und Rauschmodell aus schwach texturierten Blöcken (CPU, Proxy vor `Editable`, voller Decode nach `Full`); drei Regler Luminanz/Detail/Farbe (zwei neue optionale Felder in lumen-core, TS, Backend, Begleitdatei). Detail-Cache `Rgba32Float` um 2 Texel erweitert (Rand exakt), Hardware-Bilinear mit `FLOAT32_FILTERABLE`, 4 Loads als Rückfall; Entrauschen- und Detail-Cache als LRU, Entrauschen-Ziehbild 960. App: Panel „Detail“, „Lichter retten“ im Licht-Panel, Banner „ausstehende Stufen“ entfernt. Neue harte Gates `detail_p95` < 9,6 ms, `denoise_drag_ms` ≤ 16, `denoise_proxy_ms` ≤ 114. Goldens 76/76 (anv, lavapipe, radv, DX12-WARP), Desktop-Sicht-Goldens Entrauschen. Voller `ci.sh` 2026-12-05 grün; testbox schlechtester von 5 (BENCH5): `core_p95` 7,70, `edit_p95` 8,65, `heavy_p95` 9,12, `heavy_drag_p95` 4,80, `detail_p95` 9,15, `denoise_drag_ms` 11,88, `denoise_proxy_ms` 84,03 ms, bearbeitbar 1 670 ms; Reference-Gate grün (Radeon 680M: 1,28 / 1,41 / 1,60 / 0,54 / 1,87 / 3,32 / 25,81 ms, bearbeitbar 1 181 ms). Windows-VM: 91 Testbinaries grün, Selbsttest `ok`. Plan: `docs/superpowers/plans/2026-12-04-n5-detail.md`, Ledger `...-n5-ledger.md` |
| N6 | `lumen-catalog`: Import, Watcher, Thumbnail-Cache, Raster und Liste, Meta, Filter/Sortierung | 2 Wo | Umsetzung fertig 2026-12-11 (Plan Tasks 1–23), gemergt 2026-12-11, **offen: Abnahme (Task 24), Reference-Katalog-Gate bei freiem Speicher, echte XMP-Dateien**. Zentraler SQLite-Katalog (`catalog.sqlite`, Sperre, Sicherung vor Migration und täglich beim Beenden), Referenz-Import (Platzhalter sofort, eingebettete Vorschau, Hash im Hintergrund), Kamera-Import mit Datumsordnern, gestufter Duplikatprüfung und atomarer Kopie mit SHA-256 im selben Durchgang (nichts auf der Karte schreiben), Watcher und Abgleich mit Verschiebe-Erkennung, offline ≠ fehlt, `.lumen`-Übernahme, XMP `xmp:Rating`/`xmp:Label` lesen und nach `<base>.xmp` schreiben (Standard an), Vorschaubild-Cache `thumbs.sqlite` mit Hintergrund-Renderer hinter einem GPU-Scheduler, Bibliothek mit Raster/Liste, Sternen/Farblabel/Markierung, Filtern, Auswahl (Strg+A, Umschalt-/Strg-Klick) und Stapelleiste wie die Web-Lighttable H2. Gates (testbox, Serie 2026-12-11, ruhig): je Gate G1–G5, G7–G9b grün (G3 worst 369 ms, G3b 34 ms nach Manuels Entscheidungen 1A/2A/4C/5A und G3b = B/A/A3), G6 nur Bericht; das Skript wertet die Serie als ganze **rot** (Lauf-1-Wiederholung G4 2 753 ms, G8 731 ms; Je-Gate-Lesart offen bei Manuel); der Bench-Treiber löste bis `40fc661` in jedem Scroll-Frame den Sprung-Vorlauf aus, neue Serie ungültig (fremder Slot), 3 Einzelläufe auf `40fc661` bestanden (G2 6,26–6,29 ms, G3 335–354 ms, G3b 34–37 ms); voller `ci.sh` grün in 1 von 3 gültigen Läufen (2026-12-11, Warnung G1c `app_start_ms` 2 360 ms > 1 500); die Leistungs-Gates reißen im CI-Einzellauf bei fremder Last weiter (Katalog G3 726 / G3b 106 ms, GPU `detail_p95` 9,74/9,78 ms auch mit 4C-Wiederholung); Reference-GPU-Gate grün, Reference-Katalog-Gate offen (CachyTop-Swap voll); Windows-VM `GESAMT FAILED=0` (1 514 Tests). Plan: `docs/superpowers/plans/2026-12-05-n6-catalog.md`, Ledger `...-n6-ledger.md` |
| N7 | Lupe, Vergleich, 1:1-Zoom, Tasten, lokale Presets + 20 Defaults, YAML, Batch-Apply | 1,5 Wo | Umsetzung fertig 2026-12-16 (Plan Tasks 0–18), gemergt (#92), **offen: Abnahme bei Manuel (Task 19), Reference-Gate (CachyTop-Speicher), `sharpness_tile_ms` 53–66 ms gegen Spec 30 (Bericht), `prefetch_render_ms`-Marge ~5 ms, `edit_p95` ohne Marge**. Lupe mit Sofortbild, Live-Bild, Vorab-Laden/-Entwickeln der Nachbarn und Bewertungsleiste; Vergleich zweier Bilder; nativer 1:1-Zoom in der Lupe über die N8-Kachel-Naht; Schärfe-Overlay (Kanten/Heatmap, gemessen auf linearem Y des vollen Decodes, Taste S); Tastentabelle mit Scopes und Esc-Stapel; lokale Presets im Katalog (Migration 002) mit 20 versionierten Defaults, YAML-Import/-Export, Preset-Dialog, Smart-Suggestion; Batch-Apply in einer Transaktion mit Rückgängig (Toast + Menü), Edit-Revisionen. Speicher: feste glibc-mmap-Schwelle + `malloc_trim`, Editor gibt `Full` bei offener Lupe ab (`cpu_peak_mb` 738 < 850); Upload per F16C. Neue Gates `prefetch_render_ms`, `zoom_tile_ms`, `zoom_tile_denoise_ms`, `sharpness_ms`, `sharpness_overlay_ms`, `catalog-batch`. Voller `ci.sh` grün (2. Lauf; 1. Lauf `edit_p95` 8,83/8,85 ms rot), Windows-VM `GESAMT FAILED=0` (175 Testbinaries). Plan: `docs/superpowers/plans/2026-12-05-n7-loupe-presets.md`, Ledger `...-n7-ledger.md`, Spec `docs/superpowers/specs/2026-12-05-n7-loupe-presets-design.md` (Nachtrag N7-Plan) |
| nach N7 | Schärfewert je Bild (Sortieren, Filtern, schärfstes Bild einer Serie; Manuel 2026-12-14, Option C) | – | teilweise mit N11 (Urteil scharf/unscharf, Filter); offen: Sortieren und schärfstes Bild einer Serie |
| N8 | `lumen-export`: JPEG/PNG/TIFF16, ICC, Stapel | 1 Wo | Umsetzung fertig 2026-12-12, gemergt (#85), **offen: Abnahme bei Manuel (Plan Task 11 Schritt 4), Reference-`export_ms` (harte Grenze 3 000 ms, testbox 6 015–6 310 ms nur Bericht)**. Crate `lumen-export` (Optionen/Vorgaben, Namensregel ohne Überschreiben, Verkleinern, JPEG/PNG/TIFF16, EXIF + sRGB-ICC, atomares Schreiben); Render in Kacheln (`ExportRenderer`, Kachelrand 64 Texel, `RenderRef`, Rauschmodell einmal je Bild, jeder Pass über den `GpuScheduler`); App: Dialog (Strg+E, Bibliothek und Editor), Thread `lumen-export`, Stapel mit Abbruch/Fehlerliste, Jobleiste; Startstand wie der Editor beim Öffnen (defekte/neuere Begleitdatei = Hinweis). Entrauschen im Export = N5-Modell (Spike: Export = Vorschau ±5 %, Manuel 2026-12-12). `Export`-Unterordner kommen nie in den Katalog (E17). Neue Gates `export_ms`, `export_web_ms` (Bericht), `export_bg_core_p95` < 8 ms (hart, mit 4C-Wiederholung); Kachel-Parität 0,01 % (Software-Adapter 0,1 %). Voller `ci.sh` 2026-12-12: Desktop-, Frontend-, Audit-, Shellcheck-, nginx-, Ops-Gates grün (GPU `edit_p95` 8,83 ms im Erstversuch rot, Wiederholung grün; `export_bg_core_p95` 7,74 ms); Katalog-Gate grün; Backend-Gate: im ci-Lauf wegen kaputter testbox-venv (altes Rsync-Artefakt, kein N8-Befund) rot, einzeln nach neuer venv 685 bestanden, 1 uebersprungen. Windows-VM `GESAMT FAILED=0` (144 Testbinaries, SKIP 33/33, Golden-PNGs 78, Selbsttest `export` ok in 5 884 ms auf WARP). Zweitmeinung nicht möglich (Mammouth-Budget und agy-Kontingent leer). Plan: `docs/superpowers/plans/2026-12-12-n8-export.md`, Ledger `...-n8-ledger.md`, Spec `docs/superpowers/specs/2026-12-11-n8-export-design.md` |
| N9 | Marketplace in der App + Server-Umbau: `lumen-net` (PKCE-Login, Schlüsselbund), Server nur noch Marketplace und App-Download (Migration `017_desktop_split`, Vorschaubilder in Postgres, Download-Zähler ohne IP, `GET /meta`); Web-Editor, Bibliothek, Upload, Garage, Feedback entfernt; `schemas/` an der Repo-Wurzel, TS-Orakel eingefroren | 2 Wo, Backend parallel | umgesetzt 2026-12-19, gemergt (#93) und deployt 2026-12-19: Server, Web, Schemas/CI, App (Marketplace-Bereich, Login, Veröffentlichen, Katalog-Migration 003), Ende-zu-Ende-Gate `n9-e2e.sh` in `ci.sh`. Spec: `docs/superpowers/specs/2026-12-18-n9-marketplace-net-design.md`, Ledger `docs/superpowers/plans/2026-12-18-n9-ledger.md` |
| KI | KI-Masken (Motiv/Himmel/Person) als Rastermasken auf der N4-Naht (Bindung 7, `MaskShape::Raster`, `lumenSidecar` 2 nur mit Rastermaske) | offen | offen |
| N10 | Paketierung Linux/Windows, Download-Seite, Onboarding | 1,5 Wo | Umsetzung fertig, gemergt (#94), Publish offen (2026-12-20): AppImage, `.deb`, NSIS-Setup und `PKGBUILD` (`lumen-bin`) aus `desktop/scripts/release.sh build`, Ablage per `release.sh publish` nur mit Manuels Freigabe; Onboarding-Dialog, Update-Hinweis (Opt-in, `releases.json`), Fenster-Icon, Quellcode-Link im Über-Dialog, Download-Seite mit `.deb`. Installationstests `n10-install-test.sh` (testbox, CachyTop) und Windows-VM grün. Spec: `docs/superpowers/specs/2026-12-19-n10-packaging-design.md`, Ledger `docs/superpowers/plans/2026-12-20-n10-ledger.md` |
| N11 | Workflow: Installer-Wahl „Nur für mich“/„Für alle“, frei wählbarer Lumen-Ordner (zweite Platte, Verschieben), Lupe/Vergleich unter der Menüleiste, Schärfe prüfen mit Urteil, Filter und Rahmen | 1,5 Wo | Umsetzung fertig 2026-12-21 (Plan Tasks 1–14), gemergt (#101), **offen: Handabnahme Windows (UAC, „Lumen starten“, Lumen-Ordner auf `D:`), Kalibrierung mit Manuels markierten Bildern**. Lumen-Ordner `[storage] dir` mit einer Auflösung der Wurzeln, Start ohne Ordner legt nichts an (Seite „nicht erreichbar“), Onboarding-Seite „Lumen-Ordner“, Verschieben mit SHA-256 und Neustart; Lupe und Vergleich als Bereich, Menü darunter nach Positivliste; Schärfe-Urteil je Bild (`lumen-sharp-batch`, Katalog-Migration 004, Filter „Schärfe“, doppelter Rahmen + Haken/Kreuz), Bericht `sharp_batch` (Z6III, `ci.sh` Lauf 2: p50 1 476 ms, p95 1 507 ms, VmHWM 417 MB); NSIS-Setup mit eigener Seite Installationsart und Exit-Codes 0/2/3/4. Voller `ci.sh` grün, Windows-VM `GESAMT FAILED=0` (196 Testbinaries), Installer-VM `GESAMT FAILED=0`. Spec: `docs/superpowers/specs/2026-12-20-n11-workflow-design.md`, Ledger `docs/superpowers/plans/2026-12-20-n11-ledger.md` |

Summe etwa 18 Wochen bis Parität, eher 20–22.

## Phase P · Bearbeitungs-Profile ✓

YAML-Export/Import von Presets (Client-seitig, Format-Version 1 `lumenProfile: 1`), granulare Schritt-Checkboxen beim Anwenden (8 Gruppen, Single-Source-JSON `backend/schemas/edit-groups.json`), nicht-destruktive Batch-Anwendung via `POST /presets/{id}/apply` auf mehrere Bilder gleichzeitig. Migration 009 (`009_preset_geometry`) ergaenzt `presets.geometry` JSONB fuer Crop/Straighten/Lens-Daten. Bibliothek zeigt Mehrfachauswahl + Batch-Apply-Modal.

## Phase SEO1 · Bilingual DE+EN + GEO/SEO/AEO-Politur ✓ (2026-06-09)

Geteiltes i18n-Content-Modul (`content.ts`) als Single Source für DE+EN-Strings und JSON-LD-Generierung. `Landing` locale-aware mit `lang`-Prop; `/en`-Route + prerenderte Flat-File `en.html` mit `<html lang="en">` + `og:locale=en_US`. hreflang-Cluster (`de`/`en`/`x-default`). Header-Sprachumschalter (native `<a>`, echte Navigation für locale-korrekte HTML). JSON-LD (SoftwareApplication + FAQPage + HowTo) pro Locale aus CONTENT generiert — FAQ und Structured Data per Konstruktion deckungsgleich. Marketplace-Intro SSR-sicher prerendert. `public/llms.txt` für AI-Engine-Crawler. nginx: Junk-/Scan-Pfade → 404 statt Soft-404-SPA-200.

## Aktuell offen (Stand 2026-12-22)

**Vor Release 0.1.0:**
- Handabnahme N11 unter Windows (UAC, „Lumen starten“, Lumen-Ordner auf `D:`)
- Pakete neu bauen (`release.sh build`), danach `release.sh publish` nur mit Manuels Freigabe

**Abnahmen und Messungen bei Manuel:**
- Handabnahmen N2–N4 und N6–N9
- Schärfe-Check mit eigenen markierten Bildern kalibrieren (`SHARP_MIN_BLOCKS` 4 ist vorläufig)
- Reference-Gates für Katalog, Lupe und Export

**Danach (Reihenfolge vorgeschlagen, noch nicht entschieden):**
- Issue #95: Decode dominiert „bearbeitbar“ (1,0–1,2 s, Warnziel 0,5 s), Export-Ausreißer, Messwerkzeug im Release
- Schärfewert je Bild: Sortieren, schärfstes Bild einer Serie
- KI-Masken (Meilenstein KI, Spec fehlt)
- Plugin-System (Spec `docs/superpowers/specs/2026-11-28-plugin-system-design.md`; die Meilensteine heißen dort N11a–c, haben aber nichts mit dem umgesetzten N11 zu tun)

## Früherer Stand der Web-Version (2026-04-28)

Historisch: Web-Editor, Web-Bibliothek, Upload und Feedback sind seit N9 entfernt.

**Pre-Beta-Polish:**
- ~~PWA-Manifest + Service Worker~~ ✓ erledigt — installierbar, offline-fähig (Stale-While-Revalidate).
- ~~Touch-Optimierung im Editor-Viewport~~ ✓ erledigt — Pinch-Zoom mit Anker-Mitte, Two-Finger→One-Finger nahtlos zu Pan zurueck.
- ~~Release-Notes-Pflege + CHANGELOG~~ ✓ erledigt — `CHANGELOG.md` mit Unreleased-Pre-Beta-Block.
- ~~Beta-User-Onboarding-Doku~~ ✓ erledigt — `docs/beta-onboarding.md` (13 Kapitel von „Account anlegen" bis „PWA installieren").
- Real-Browser-Smoke-Tests fuer die Touch-Logik (jsdom kann keine echten Pointer-Events) — Playwright-E2E existiert jetzt als nightly CI-Workflow (`.github/workflows/e2e.yml`).
- ~~Voll-Auflösungs-Export~~ ✓ erledigt (C2) — Original wird offscreen in voller Auflösung durch die WebGL-Pipeline gerendert; „Original" = echte Originalauflösung statt 1600px-Vorschau.
- ~~Multi-Device-Weiterbearbeitung hochgeladener Bilder~~ ✓ erledigt (C1) — Bild aus Bibliothek wiederöffnen + Edit-State pro Bild persistiert (Migration 008, debounced Autosave). Erfüllt Erfolgskriterium #4 aus `01-konzept.md`.
- ~~Post-Review-Härtung~~ ✓ erledigt — Rate-Limiting (default + sub-Key), async-I/O off-loop, JIT-Race, Content-Type-Magic-Bytes, Coverage in CI; siehe CHANGELOG.

**Sicherheit/DSGVO (vor Multi-Tenant-Live):**
- ~~Pre-Signed-POST-Janitor-Cron~~ ✓ erledigt — `app/janitor.py` + `scripts/janitor.py` (CLI), 4 Tests. Cron-Eintrag empfohlen: alle 5 min `python -m scripts.janitor`.
- ~~DELETE /me Keycloak-Admin-API-Aufruf~~ ✓ erledigt — `app/keycloak_admin.py` mit Service-Account-Client (Client-Credentials-Grant). Konfiguriert via `KEYCLOAK_ADMIN_CLIENT_ID` + `KEYCLOAK_ADMIN_CLIENT_SECRET`. Best-effort: KC-Ausfall blockiert App-Cleanup nicht.
- ~~E2E-Test für Marketplace~~ ✓ erledigt — `frontend/e2e/marketplace.spec.ts` (empty-state, publish→browse→detail→apply, fork, report).

**Admin & Bot-Härtung (neu, MVP komplett):**
- Admin-Bereich `/admin` mit User-Tabelle (Disable-Toggle, Aggregate) und Feedback-Inbox (Status-Workflow new/triaged/closed, Admin-Notes). Frontend-Gating via `useIsAdmin`-Hook + `RequireAdmin`, Backend-Gating via `current_admin` (Realm-Role `admin`). Migration 007 (`users.is_disabled` + `feedbacks`).
- User-Feedback-Dialog im Header (kind: bug/idea/other, message 10-2000 Zeichen, Honeypot `website` + Rate-Limit 5/h).
- Realm-PROD-Härtung: failureFactor 5→3, lockout-Wait verdoppelt, passwordPolicy enforced (length 10, digits, history 3). Dev-Realm bekommt zusätzlich die `admin`-Realm-Role im Import.

**Stretch-Features (Backlog, nach Beta):**
- KI-Masken (Motiv-/Himmel-/Personen-Selektion via Segment-Anything-WebGPU oder MobileSAM) → Meilenstein KI nach N9
- Spot-Removal (Inpainting)
- Stapel-Verarbeitung (Preset auf 100 Bilder anwenden, Output als ZIP)
- Per-Channel-Tonkurven (RGB statt nur Luminanz)
- Auto-Vignette um detected Face (Stretch aus E4)
- Phase F2 Credits-System (deferred, braucht Rechtsform)
- Kollaborative Bearbeitung (CRDT auf Adjustment-State, sehr nice-to-have)
- HDR/EXR-Support
- Preset-Versionierung im Marketplace
- Rating/Sterne/Kommentare im Marketplace
- Federated Login (GitHub/Google OAuth via Keycloak Identity Brokering)

## Meilensteine

| Wann | Was zeigen | Status |
|---|---|---|
| Ende Woche 3 | Funktionaler JPEG-Editor im Browser (Single-User, lokal) | ✓ |
| Ende Woche 5 | Multi-Device-Sync von Presets | ✓ |
| Ende Woche 8 | RAW-Verarbeitung läuft | ✓ |
| Ende Woche 10 | Vollständiger Basis-Workflow eines Lightroom-Light-Tools | ✓ |
| Ende Woche 13 | Lokale Anpassungen → echtes Premium-Feature | ✓ |
| **Heute** | **Power-Tools (HSL/Tonkurve/Sharpen/Face/Straighten) + Marketplace MVP + Reviews-Hardening** | **✓** |
| Ende Woche 16 | Public Beta | ⏳ ausstehend (PWA + Onboarding-Doku + Beta-User) |

## Pufferplanung

Realistische Annahme: Phase 3 (RAW) UND Phase 5 (lokale Anpassungen) waren die Risikopfade. Beide sind durch, ohne dass MVP-Termine gerissen wurden. Phase E + F1 + Reviews-Hardening laufen jetzt im „Bonus"-Bereich.

Was nicht passieren darf: scope creep. Wenn Idee X auftaucht („hey, eine Zoom-Funktion wäre cool") → ab in den Backlog, nicht ins MVP einbauen.
