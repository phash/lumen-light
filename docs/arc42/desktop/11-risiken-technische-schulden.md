# 11. Risiken und technische Schulden

Stand: Branch `feat/desktop-n7`, Abnahme N7 (Task 19, 2026-12-16). Quellen: CLAUDE.md „Aktueller Stand“,
N7-Ledger Abschnitt „Abnahme N7“
([../../superpowers/plans/2026-12-05-n7-ledger.md](../../superpowers/plans/2026-12-05-n7-ledger.md)),
N0-Spike-Ergebnis
([../../superpowers/specs/2026-11-27-n0-spike-results.md](../../superpowers/specs/2026-11-27-n0-spike-results.md)).

Bewertung: Eintritt und Auswirkung jeweils **hoch**, **mittel** oder **niedrig**. Grenzwerte siehe
[Kapitel 10](10-qualitaetsanforderungen.md).

## 11.1 Risiken

### Leistung

| # | Risiko | Eintritt | Auswirkung | Maßnahme |
|---|---|---|---|---|
| R1 | **`edit_p95` ohne Marge.** Gemessen 8,72–8,85 ms gegen 8,8 ms auf testbox. Schon die N4/Task-1-Baseline lag bei 8,80. `ci.sh` N7 Lauf 1 war rot (8,83 / 8,85 ms), Lauf 2 grün (8,72). Auch N8 war im Erstversuch rot (8,83). | hoch | mittel: CI rot ohne Codefehler, Frame-Gate verdeckt echte Regressionen | Grenze nicht lockern. Frage an Manuel: optimieren oder Grenze neu bewerten. Abschluss-Review prüft, ob N7 den Develop-Pfad verteuert hat (Linsenfunktion in `shared.wgsl`, Overlay). Wiederholregel 4C fängt Ausreißer. |
| R2 | **`prefetch_render_ms` Marge nur ~5 ms.** Grenze 40, schlechtester von 5 = 34,71 ms. Ursache: intel_pstate/HWP senkt den Kerntakt nach dem GPU-Warten auf ~2 GHz (Umrechnung 21–23 statt 7,5 ms). | mittel | mittel | F16C-Umrechnung unorm16 → Half (bitgleich zur LUT) hat den Wert von 46,96 auf 34,71 ms gesenkt. Werkzeug `lumen-bench upload-trace`. Keine EPP-Änderung am System. |
| R3 | **`detail_p95` knapp.** Marge ~0,45 ms zur Grenze 9,6 ms (N5). Im N6-CI-Einzellauf `ci1211d` 9,74 / 9,78 ms auch mit Wiederholung. | mittel | mittel | Nur auf ruhiger testbox messen (`ruhige-testbox.sh`). Faktoren LG 3 / CG 3 / DG 0,8 nicht ohne neue Messung ändern. |
| R4 | **Leistungsgates reißen unter Fremdlast.** testbox teilt sich die tb-run-Slots mit anderen Projekten. N6: `ci1211` Katalog G3 726 / G3b 106 ms. `bearbeitbar` bis ~2 050 ms bei paralleler Last (Grenze 2 000). | hoch | mittel: falsch-rote CI-Läufe | Erst `tb-status` prüfen, dann einmal wiederholen. Serien nur auf ruhiger testbox. |
| R5 | **`sharpness_tile_ms` über Spec.** 53–66 ms gegen Spec-Ziel < 30 ms. Zählt in `zoom_tile_ms`. | sicher | niedrig: kein Gate (Manuel 3b) | Nur Bericht. Kachelmaske kann das Zoom-Gate allein knapp machen. Spec-Werte 30/15 ms passen nicht zur Messung. |
| R6 | **`bearbeitbar` auf reference über dem ursprünglichen 1-s-Ziel (F8).** N2 maß 1 132–1 175 ms gegen 1 000 ms. Der volle Decode ist dagegen gelöst: N2 reference voll 1 118–1 159 ms < 1 500 ms (N0-Spike S3 hatte noch 1 757 ms). | sicher | niedrig | F8 von Manuel angenommen: Reference-Grenze `bearbeitbar` 1 250 ms, Warnziel 500 ms. Reference-Gate grün (bearbeitbar 1 177 ms). |
| R7 | **`sharpness_ms` testbox knapp.** Nur 4,4 ms Marge zu 150 ms. | mittel | niedrig | Beobachten. |

### Offene Messungen und Entscheidungen

| # | Risiko | Eintritt | Auswirkung | Maßnahme |
|---|---|---|---|---|
| R8 | **Reference-Gates offen.** N7-Gates (prefetch 40, zoom_tile 150, zoom_tile_denoise 350, sharpness 95, overlay 0,8) und `catalog-batch --gate reference` (< 600 ms) ungemessen. Reference-Katalog-Gate (G3/G3b/G6) aus N6 offen. N8 Reference-`export_ms` (hart < 3 000 ms) ungemessen. Ursache: CachyTop hatte nur 3–4 GB frei (Regel: unter 6 GB nicht starten). | sicher | hoch: Zielrechner-Leistung unbelegt | Abnahme Punkt 0: Release auf testbox bauen, auf CachyTop bei `free -g` ≥ 6 GB messen. Befehle im N7-Ledger. |
| R9 | **Abnahmen N3–N8 offen.** Handabnahmen N3 (Task 23 Schritt 3, F9 im entsperrten eframe-Fenster), N4 (Task 20 Schritt 3), N5 (Task 13), N6 (Task 24 inkl. gültige Katalog-Serie), N7 (Task 19, Checkliste 0–10), N8 (Task 11 Schritt 4). N0 Go/No-Go liegt bei Manuel. | sicher | hoch: Funktion nur durch Tests belegt, nicht durch Nutzung | Checklisten in den Ledgern; Abarbeitung durch Manuel. |
| R10 | **Katalog-Serienregel ungeklärt.** testbox-Katalogserie `5a03f94` je Gate grün, vom Skript als ganze rot gewertet. Je-Gate-Lesart ist Builder-Ruling 14. | sicher | niedrig | Frage an Manuel. |
| R11 | **Ungeprüfte Pfade N7.** Import einer echten Web-YAML-Datei, Überschreib-Rückfrage im Portal-Dialog (Linux) und unter Windows beim YAML-Export, echte XMP-Dateien (N6). | mittel | mittel | Abnahme Punkt 6 mit echter Datei aus dem Web. |
| R12 | **Schärfe-Overlay.** Heat-Skala 3,1–5,0 ist eng (viele Korpusbilder unter `HEAT_LO`); Kanten-Overlay zeigt bei glatten JPEG-Quellen Blockkanten. | mittel | niedrig | Alternative Blockperzentile liegt bei Manuel. |
| R13 | **Windows-Toleranzen und Annahmen N8.** 0,1 %-Toleranz für Kachel-Export auf WARP (`ANTEIL_SW`), Kartenwurzeln nur aus dem Katalog, Nutzerordner „Export“ ausgeschlossen (E17). | mittel | niedrig: Ursache ist Sampler-Rundung, Identitätsgeometrie bitgleich | Bestätigung durch Manuel. |

### Format und Plattform

| # | Risiko | Eintritt | Auswirkung | Maßnahme |
|---|---|---|---|---|
| R14 | **Nikon HE/HE★ nicht unterstützt.** LibRaw kann es nicht. | mittel (je Kamera-Einstellung) | mittel: Bilder nicht öffenbar | `UnsupportedCompression` mit festem deutschem Text; HE ist kein v1-Ziel. Z6III lossless ist unterstützt. |
| R15 | **Software-Adapter.** In der Windows-VM nur DX12-WARP. Leistung dort nicht messbar, GPU-Gates SKIP; Paritätstoleranz 0,1 % statt 0,01 %. | sicher | niedrig | Leistung nur auf testbox/reference; Windows-VM prüft Funktion. |
| R16 | **Treiberabhängige Hashes.** `regler_null`-Hashes gelten nur für UHD 630 anv mit gleichem `driver_info`. Mesa-Update auf testbox bricht sie. | mittel | niedrig: gezählter SKIP | Hashes mit dem N4-Stand neu schreiben, nicht mit dem aktuellen Code. |
| R17 | **Mesa anv-Absturz bei mehreren Geräten.** Mehrere `Gpu::headless()` parallel stürzten sporadisch mit SIGSEGV ab. | niedrig | mittel | Gemeinsames Gerät `gpu_fuer_test()` (OnceLock); nur `errors.rs` baut eigene Geräte. |
| R18 | **TLS ohne Post-Quanten-Schlüsseltausch (N9).** `lumen-net` nutzt rustls mit Provider ring; rustls markiert ring dafür als veraltet. aws-lc-rs bräuchte cmake/NASM im Windows-Build. | sicher | niedrig heute | Bei Manuel offen; Wechsel auf aws-lc-rs, wenn der Windows-Build es trägt. |
| R19 | **Schlüsselbund unter Linux braucht D-Bus (N9).** Ohne `libdbus-1.so.3` startet die App nicht (dynamisch gelinkt), ohne Secret-Service-Dienst bleibt die Anmeldung nur im Speicher. | mittel | mittel | Paket-Abhängigkeit in N10; Hinweis „Anmeldung wird nicht gespeichert.“ in der App. |
| R20 | **`minClientVersion` nicht clientseitig erzwungen (N9, Ruling R17).** Die App prüft sie beim Lesen des Marketplace, nicht beim Veröffentlichen; der Server lehnt nur zu neue Schema-Versionen ab. | niedrig | niedrig | Bei Bedarf Server-Prüfung der Client-Version. |

## 11.2 Technische Schulden

| # | Schuld | Auswirkung | Maßnahme / Plan |
|---|---|---|---|
| S1 | **Flaky Tests.** N6: Import-Tests (offen in PR #84 / N6-Ledger). N7: `ui_keys::pfeil_bei_knopf_fokus_blaettert_ohne_fokuswandern` (1x rot, danach 5/5 grün). N7 Task 17: Test-Wettlauf in `editor_loupe_1to1` auf WARP, im Test behoben. | CI-Läufe rot ohne Ursache im Produkt | In den Ledgern als flaky geführt; im N7-CI-Lauf alle grün. Ursachen klären. |
| S2 | **Plattenplatz testbox.** N3-`target/` wuchs auf 60 GB (debug + xwin). `make ci` mit Debuginfo braucht ~31 GB (N4). Lupen-Korpus `~/work/lumen-bench-data/loupe` (496 MB) bleibt bis zur Abnahme. | Builds brechen beim Linken ab, andere Projekte betroffen | `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`; nach Läufen `target/debug` und `target/x86_64-pc-windows-msvc` löschen, `df -h ~` prüfen. |
| S3 | **Korpus auf USB-Platte.** `/srv/tbdata` ist `nofail`; `mm-zweit` und rsync ohne Exclude ersetzen den Korpus-Symlink. | Fixture-Tests SKIPpen oder scheitern | Jeder rsync mit `--exclude tests-fixtures/raw-samples`; Symlink nach `mm-zweit` neu setzen. |
| S4 | **Datenquellen am Web-Ort.** Erledigt in N9: `edit-groups.json`, `adjustments.schema.json`, `default-presets.json` und `lensfun-profiles.json` liegen jetzt in `schemas/` an der Repo-Wurzel. | – | – |
| S5 | **Fixture-Budget fast voll.** lumen-core-Vektoren 2 MiB. | Neue Vektoren brauchen erst Platz | Andere Fixtures verkleinern. |
| S6 | **Raster-Naht ohne Funktion.** Bindung 7 (`texture_2d_array`, 1x1-Platzhalter) ist für KI-Masken reserviert. | Toter Code im Shader | KI-Masken als eigener Meilenstein nach N9. |
| S7 | **Kleine offene UI-Punkte N7.** Menütitel „Bearbeiten → Preset-Anwendung rückgängig“ nur als Tooltip; Toast nach Batch nur in der Bibliothek. Weitere zurückgestellte Minor-Punkte gehen in das Abschluss-Review. | Gering | Abschluss-Review (zwei Runden, Fix bis LOW). |
| S8 | **Zweitmeinung fehlt.** Mammouth- und agy-Kontingente waren leer (N6, N8); für N7 entfällt sie (Manuel 2026-12-16). | Weniger unabhängige Prüfung | Ersetzt durch das Mehragenten-Abschluss-Review. |
| S9 | **Dependabot-PRs offen.** #44, #42, #39. | Veraltete Abhängigkeiten | Gesondert prüfen. |

## 11.3 Risikoübersicht

```mermaid
quadrantChart
  title Risiken nach Eintritt und Auswirkung
  x-axis Niedriger Eintritt --> Hoher Eintritt
  y-axis Niedrige Auswirkung --> Hohe Auswirkung
  quadrant-1 Sofort angehen
  quadrant-2 Beobachten
  quadrant-3 Akzeptieren
  quadrant-4 Prozess absichern
  R8 Reference-Gates: [0.9, 0.85]
  R9 Abnahmen: [0.9, 0.8]
  R1 edit-p95: [0.8, 0.55]
  R4 Fremdlast: [0.8, 0.5]
  R2 prefetch: [0.5, 0.5]
  R3 detail-p95: [0.5, 0.5]
  R14 Nikon HE: [0.45, 0.5]
  R5 sharpness-tile: [0.95, 0.2]
  R15 WARP: [0.9, 0.15]
  R17 anv: [0.15, 0.5]
```
