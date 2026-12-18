# Lumen Desktop · N7 Lupe, Vergleich, 1:1-Zoom, Tasten, lokale Presets, YAML, Batch-Apply

Stand: 2026-12-05, Nachtrag Schärfe-Overlay 2026-12-14, Nachtrag N7-Plan 2026-12-16 (Umsetzung) · umgesetzt (Nachtrag Umsetzung 2026-12-16) · Branch `feat/desktop-n7` (ab `main`;
N5, N6 und N8 sind gemergt) · Meilenstein N7 aus `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md`
(„Desktop-Spec“, Meilenstein-Tabelle: „Lupe, Vergleich, 1:1-Zoom, Tasten, lokale Presets + 20 Defaults,
YAML, Batch-Apply“). Grundlagen: N3-Spec `2026-11-30-n3-editor-ui-design.md`, N4-Spec
`2026-12-01-n4-geometry-masks-design.md`, N5-Spec `2026-12-04-n5-detail-design.md`, N6-Spec
`2026-12-05-n6-catalog-design.md` („N6-Spec“: `lumen-catalog`, Raster/Liste, Meta, Filter; Verweise
wie „N6 A21“ meinen deren Spec-Autor-Entscheidungen), Plugin-Spec
`2026-11-28-plugin-system-design.md`, Web-Lighttable-Spec `2026-11-11-h2-lighttable-design.md`
(H2c L204–249, H2d L251–293).

Diese Spec soll reichen, um N7 ohne Rückfrage bei Manuel zu planen und zu bauen. Wo die Web-App das
Verhalten festlegt, ist sie das Orakel (Pfade ohne Präfix unter `frontend/src/`, Zeilen Stand `main`
nach dem N4-Merge `e2a56d1`; Backend unter `backend/app/`). Wo diese Spec bewusst vom Web abweicht,
steht es dort und unter „Entscheidungen des Spec-Autors“. Die vier Fragen, deren Antwort ändert, was
gebaut wird (O1…O4), hat Manuel am 2026-12-05 entschieden; Antworten und Folgen stehen unter
„Entscheidungen Manuel“ (Punkte 6–9) und sind in die Abschnitte eingearbeitet. Ebenso die
N6-Antworten, auf die N7 aufbaut (N6 O1 = b XMP-Schreiben Standard an, O3 = b erweiterte Auswahl,
O5 = a Kamera-Vorschau, O6 = a N6 als ein Block).

## Intent und Warum

Nach N6 kann man in Lumen Desktop Fotos importieren, im Raster oder in der Liste sehen, bewerten und
filtern. Das Sichten selbst fehlt noch: Ein Amateur kommt mit 300 Bildern von der Karte und will sie
groß ansehen, schnell durchblättern, mit einer Taste bewerten, zwei ähnliche nebeneinander vergleichen
und bei 100 % prüfen, ob die Schärfe sitzt. Danach will er einem Stapel denselben Look geben. Genau das
ist Lightrooms Arbeitsweise, und das Web hat sie mit H2c/H2d (Lupe, Vergleich, Einzeltasten, Zoom) und
den Presets samt Batch-Apply schon nachgebaut. Ohne N7 bleibt Lumen Desktop ein Editor mit Dateiliste.

N7 bringt **Gleichstand mit dem Web** bei Lupe, Vergleich, 1:1-Zoom, Lightroom-Einzeltasten, Presets
(eigene + 20 Defaults), YAML-Profilen und Batch-Apply. Zwei Dinge macht die Desktop-App bewusst besser
als das Web, weil sie es kann und weil das Produktversprechen „schneller als Lightroom“ daran hängt:

1. **Die Lupe zeigt das entwickelte Bild, nicht nur eine Vorschau.** Im Web war die Lupe ein
   1600-px-JPEG; RAWs konnten nicht 1:1 angesehen werden („RAW-Original nur im Editor“). Desktop
   entwickelt das Bild mit derselben GPU-Pipeline wie der Editor, und der 1:1-Zoom rendert den
   sichtbaren Ausschnitt **nativ aus dem vollen Decode** (N5-Spec Punkt 6 verspricht genau das für die
   100-%-Beurteilung von Schärfe und Rauschen).
2. **Blättern ohne Wartezeit** (Desktop-Spec, Leistungsziele): Nachbarbilder werden vorab dekodiert
   und vorab entwickelt; bis dahin steht sofort das Vorschaubild aus dem N6-Cache.

Die Batch- und Preset-Logik lag bisher auf dem Server (`POST /presets/{id}/apply`, JIT-Default-Presets
in `auth.py`). Beides fällt mit N9 weg (Desktop-Spec „Server-Umbau“). N7 bildet sie lokal ab, mit
exakt derselben Semantik der Prozessversion und der Schritt-Gruppen, damit ein Preset im Web und in der
App denselben **Edit-State** ergibt. (Dasselbe Bild nur, solange das Preset kein Entrauschen nutzt: N5
hat die Bedeutung von `noiseReduction` bewusst geändert, Starlet-Luma statt Web-Bilateralfilter,
N5-Spec Hinweis zu `noiseReduction`.)

## Ziele

1. **Lupe** (Vollbild-Dialog in der Bibliothek) wie `library/Loupe.tsx`: Öffnen per Enter, Knopf
   „Lupe“ an Kachel/Zeile oder Doppelklick (N7 belegt Enter und Doppelklick um, die in N6 den Editor
   öffnen, N6 A21; siehe Entscheidungen des Spec-Autors 5); blättert in
   genau der angezeigten, gefilterten und sortierten Liste ohne Umlauf; Sterne/Label/Markierung per
   Taste und Leiste; Auto-Weiter; „Bild nicht mehr in der Liste“-Regel; Fokus-Rückgabe auf das zuletzt
   gezeigte Bild.
2. **Entwickeltes Bild in der Lupe**: sofort das beste vorhandene Sofortbild (N6-Cache 400/1600 px,
   sonst eingebettete Kamera-Vorschau aus `open_staged`), dann das live entwickelte Bild (Edit-State
   aus dem Katalog, sonst Standard-Stand wie beim Öffnen im Editor).
3. **Vorab laden**: das nächste und das vorige Bild in Blätterrichtung werden dekodiert und
   **vorab entwickelt**; Blättern zu einem vorbereiteten Bild zeigt das entwickelte Bild im nächsten
   Frame.
4. **1:1-Zoom** wie `library/LoupeZoom.tsx` (Taste `Z`, Knopf, Klick auf Klickpunkt, Ziehen
   verschiebt, Klick ohne Ziehen/`Z`/Esc zurück), aber **nativ**: ein Bildpixel (nach Zuschnitt und
   Drehung) = ein physisches Bildschirmpixel (Manuel O2 = a), gerendert aus dem vollen
   Decode über einen **Quellausschnitt** (neue GPU-Naht, die N8 für den Kachel-Export wiederverwendet).
5. **Vergleich** zweier ausgewählter Bilder wie `library/CompareView.tsx`: Anzeige-Reihenfolge, je
   Bild eigene Sterne/Markierung/Label/„Bearbeiten“, keine Einzeltasten, Esc schließt.
6. **Tasten**: alle Lightroom-Einzeltasten aus `library/libraryKeys.ts` auf allen Flächen (Raster,
   Liste, Lupe), mit Sperrlogik (N6 `lumen_core::library::shortcut_gate`, Port von
   `isShortcutBlocked`), Einstellung „Einzeltasten“ (N3, Schlüssel `single_key_shortcuts` in
   `settings.toml`, Feld `single_keys_enabled` im `KeyContext`) und Esc-Reihenfolge (Popup → Zoom →
   Dialog). Eine Tastentabelle als einzige Quelle, auch für den Hilfe-Dialog: die N6-Tabelle
   `editor::keys::BINDINGS` mit `scope` (N6 A39), die N7 erweitert.
7. **Ansagen** über genau eine `library-announce`-Region mit den Web-Texten (`library/meta.ts`,
   `Loupe.tsx`).
8. **Lokale Presets** im Katalog: Liste, Anwenden mit Schritt-Checkboxen, Speichern, Überschreiben,
   Löschen, YAML-Export und -Import, wie `editor/PresetDialog.tsx` (ohne Marketplace-Felder, die
   kommen mit N9).
9. **20 Default-Presets** mitgeliefert, Werte exakt wie `_DEFAULT_PRESETS` in `auth.py:39-245`,
   mit stabilem `builtin_key` im Katalog angelegt; spätere Versionen tragen nur neue Defaults nach,
   gelöschte bleiben gelöscht (Tombstone), geänderte werden nie überschrieben (Manuel O1 = c).
10. **Batch-Apply** eines Presets auf die Auswahl mit Schritt-Checkboxen (8 Gruppen aus
    `backend/schemas/edit-groups.json`), Semantik exakt wie `presets.py:366-486` +
    `profile_groups.py` (alles oder nichts, PV-Regeln), schreibt Katalog-Edits und `.lumen`-Dateien.
    Die **letzte** Preset-Anwendung lässt sich rückgängig machen: Toast „Rückgängig“ (8 s) und
    Menüeintrag ohne Zeitgrenze (Manuel O3 = b).
11. **Smart-Suggestion-Banner** im Editor (N3 hatte es auf N7 verschoben): „Sieht aus wie Portrait —
    Preset anwenden?“ mit den Genre-Presets.
12. **Leistung**: alle bestehenden Gates bleiben hart; neue Grenzen für Vorab-Entwickeln, Zoom-Kachel,
    Schärfe-Messung und Batch-Apply (Abschnitt „Leistung“).
13. **Schärfe-Overlay** in Lupe und Vergleich (Nachtrag 2026-12-14): Kanten (Peaking) oder Heatmap,
    Taste `S` schaltet reihum, gemessen auf dem unbearbeiteten Original, Schwelle automatisch aus dem
    Rauschmodell (Abschnitt „Schärfe-Overlay“).

## Nicht-Ziele (N7)

- **Marketplace** (Durchsuchen, Herunterladen, Veröffentlichen, Fork): N9. Die Preset-Tabelle hat die
  Spalten für Herkunft und Remote-ID schon, N7 schreibt sie nicht.
- **Preset umbenennen, Ordner/Gruppen für Presets, Vorschau beim Überfahren** (Lightroom-Hover): das
  Web hat sie nicht. Umbenennen geht über YAML-Export, Name in der Datei ändern, Import.
- **Einstellungen synchronisieren** (Lightroom „Sync“ vom aktiven Bild auf die Auswahl, ohne Preset):
  nicht im Web; später.
- **Zoom im Vergleich, verknüpfter Zoom, Zoomstufen außer „Einpassen“ und „1:1“** in der Lupe: Web hat
  nur diese beiden.
- **Nativer 1:1-Zoom im Editor** (Manuel O4 = a): Der Editor behält seinen stufenlosen Zoom aus N3,
  ab 100 % weiter mit vergrößerten Proxy-Pixeln, kennzeichnet das aber ehrlich mit „Vorschau“ und
  bietet „In der Lupe 1:1 prüfen“ (Abschnitt „Editor: Zoom ab 100 %“). Die N3-Spec (L343-345) hatte
  „1:1-Zoom kommt mit N7“ geschrieben; die Lupe erfüllt das für die Beurteilung, der Editor-Kachelpfad
  (Overlays, Reglerzug, Drag-Proxy auf Kacheln) wäre ein eigener großer Block (frühestens N8).
- **`apply_masks`** (Port `store.ts:491`): im Web nur für das ausstehende Marketplace-Preset
  (`Editor.tsx:722`) benutzt, kommt deshalb mit N9.
- **Vorschaubilder aus der Lupe zurückschreiben für unbearbeitete RAWs**: Das Raster zeigt bei
  unbearbeiteten RAWs weiter die eingebettete Kamera-Vorschau (N6 O5 = a, Manuel). N7 ändert das
  nicht.
- **Presets in der Lupe anwenden**: nicht im Web; Batch-Apply mit einem Bild reicht.
- **Kontingent für Presets** (Web 500, Server-Schutz): lokal ohne Grenze.
- **Gesichtserkennung für die Smart-Suggestion**: Desktop-Spec Entscheidung 5, `faceCount` = 0.
- **PTP/MTP, XMP für Edits, Export**: N6-später, nie, N8.
- **Animationen** (Blätter-Übergänge, Zoom-Fahrt): Web hat keine (H2d), Desktop auch nicht.

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es läuft)

- Ein Preset ergibt in der App einen anderen Edit-State als im Web (PV-Regel, fehlende Felder,
  Gruppen-Merge, Masken-Liste ersetzt statt gemischt). Gleiches Bild wird nur ohne Entrauschen
  verlangt (N5 hat `noiseReduction` neu definiert).
- Blättern in der Lupe hängt sichtbar oder zeigt ein leeres Feld, obwohl ein Vorschaubild im Cache
  liegt.
- „1:1“ zeigt hochskalierte Proxy-Pixel und behauptet, es sei 100 %.
- Eine Einzeltaste löst aus, während ein Textfeld (Preset-Name) fokussiert oder ein Menü offen ist.
- Batch-Apply schreibt einen Teil der Bilder und meldet trotzdem Erfolg, oder ein halber Katalogstand
  bleibt nach einem Fehler stehen.
- Ein Default-Preset taucht nach dem Löschen bei einem App-Update wieder auf (Wiederbelebung gegen den
  Willen des Nutzers).
- Ein Gate wird gelockert, weil die Lupe Grafikspeicher oder Rechenzeit braucht.
- Arbeit in `ui()`: Dekodieren, Kachel schneiden, Katalog-Schreiben oder YAML-Lesen im Zeichenpfad.

## Rahmenbedingungen

- **Erbe N3–N5**: eframe/egui 0.37, wgpu 30, genau ein `Developer` auf dem UI-Thread, Arbeit nur in
  `logic()` (`tick_logic`) und Threads, `ui()` zeichnet nur; jede Aktion ist ein `builtin.*`-Befehl
  über den `CommandBus`; UI-Texte in `strings.rs` (Test `strings_only.rs`); Test-IDs = Web-`data-testid`
  als AccessKit `author_id` (`ui/ids.rs`, `tests/ui_ids.rs`); Seitenleisten als `PanelDesc`;
  Schriften eingebettet; Autosave-Regeln der Begleitdatei (N3).
- **N5 ist gemergt** bevor N7 Code schreibt: `edit-groups.json` enthält in `detail` auch
  `noiseReductionColor` und `noiseReductionDetail`; `Adjustments` hat `noiseReductionDetail` mit
  Default **0,5** (nicht 0). Das betrifft das Normalisieren der Default-Presets (siehe Datenmodell).
  Heute (2026-12-05) ist N5 in diesem Branch noch nicht umgesetzt. **Plan-Task 0 prüft das**
  (Felder in `edit-groups.json` und `Adjustments` vorhanden, N5-Gates im Ledger grün) und bricht
  sonst ab.
- **Entrauschen in voller Auflösung ist in N5 offen** (N5-Spec „Offene Punkte für N8“: korreliertes
  Rauschen in voller Auflösung). Die 1:1-Ansicht der Lupe ist die erste Stelle, die das N5-Modell in
  voller Auflösung zeigt. Sie erbt diese Grenze; ändert N8 das Modell, ändert sich die 1:1-Ansicht mit
  (gleiche Rechnung wie der Export). Kein N7-Ziel, nur bekannt.
- **Schärfen und lokaler Kontrast rechnen in Quelltexeln** (Desktop-Spec Ruling 7). Die 1:1-Kachel
  sieht deshalb anders aus als die eingepasste Ansicht und als der Editor bei 100 % (vergrößerter
  Proxy). Maßstab für „richtig“ ist ein Vollauflösungs-Render (`view_window_parity`), nicht der Editor.
- **N6 liefert** Katalog, Raster/Liste, Meta-Pfad (inkl. XMP für Bewertungen/Labels, N6 O1 = b:
  Schreiben in `<base>.xmp` Standard an),
  Filter, Auswahl, Vorschaubild-Cache, GPU-Scheduler und den Wechsel Bibliothek ↔ Editor. N7 baut
  darauf auf. Die N6-Spec liegt vor; die Tabelle unten nennt die N6-Namen. Weicht N6 beim Bauen im
  Namen ab, übernimmt der Builder die N6-Namen, das Verhalten dieser Spec bleibt.
- **Perf-Gates nie lockern**: `core_p95` < 8, `edit_p95` < 8,8, `heavy_p95` < 9,6, `heavy_drag_p95`
  < 8, `detail_p95` < 9,6 ms (testbox UHD 630), Decode-Gates, Reference-Gates. N7 darf den
  Editor-Frame nicht verteuern (Quellausschnitt in Identität = bitgleich, Test).
- **Builds und Tests auf testbox** über `tb-run` (rsync mit den Excludes aus CLAUDE.md, Lauf in
  `~/work/lumen-n7` mit Korpus-Symlink), Windows-Check per `build-windows.sh` + `tb-win`.
- **Keine Cloud**: N7 macht keine Netzverbindung.
- **Builder-Ruling 1** (N1): Datendateien bleiben bis N9 unter `backend/schemas/`; neue gemeinsame
  Daten (Default-Presets) kommen ebenfalls dorthin und werden per `include_str!` eingebettet.

### Schnittstellen aus N6, die N7 nutzt (Stand N6-Spec 2026-12-05)

| Bedarf | N6-Name (N6-Spec) | N7 ergänzt |
|---|---|---|
| Bild-ID | `ImageId` aus `images.id` | – |
| Angezeigte Liste | Ergebnis von `Catalog::query(LibraryQuery { source, filter, sticky }, gen)` = ID-Liste + Gesamtzahl mit Generation, Sticky-Menge (N6 A34): Bewerten lässt Bilder nicht aus der Liste springen | Lupe liest dieselbe ID-Liste („`display_ids`“) bei jeder neuen Generation |
| Zeile | Zeilen-Cache (LRU 2 000) aus `fetch_rows`; Spalten wie `images`: `file_name`, `size`, `format` (`'raw:nef'` … \| `'jpeg'` \| `'png'` \| `'tiff'` \| `'unknown'`), `make`, `model`, `lens`, `focal_len`, `missing`, `rating`, `color_label`, `flag`, `sidecar_state`, Volume offline. **Fehlende und offline Bilder bleiben in jeder Quelle sichtbar** (N6 A71, mit Abzeichen; Filter wirken auf sie wie auf alle Bilder); N6 blendet sie nicht aus | **keine Spalte `kind`**: N7 leitet die Art aus `format` ab (`raw:*` → RAW) |
| Meta schreiben | `Catalog::set_meta(ids, patch, req)`; N6 macht optimistische Anzeige, Ansage und Rollback; XMP nach N6 O1 = b (`import.xmp_write`, Standard an) | Ziel-ID in der Lupe = aktuelles Bild |
| Edit lesen | Katalog-Tabelle `edits` (`state_json`, `edit_hash`, `revision` ohne Default, erste Zeile 1, „0“ = keine Zeile (N6 A71), `updated_at`, `provisional`) | `Catalog::load_edit(id, req)` auf `lumen-catalog-read` → `Option<EditRow { state, revision, edit_hash, provisional }>` |
| Edit schreiben | `Catalog::upsert_edit(id, state, at, req)`: Writer, `revision + 1`, danach `.lumen` über `lumen-io`, Fehler → `pending_writes('sidecar')` | Parameter `expected_revision: Option<i64>` (`None` = Zeile darf noch nicht existieren); Antwort `EditConflict { current_revision }`. Neu `Catalog::apply_batch(…)` (unten) |
| Vorschaubilder | `thumbs.sqlite`: 400er als BLOB, 1600er als Datei `thumbs/ab/cd/<id>-<sig>-1600.jpg` (nur als Nebenprodukt entwickelter Renders); Textur-LRU (300) in **Kachelgröße**; `lumen-thumb-io` dekodiert; `kind` `embedded`/`developed`/`decoded`; veraltet = `edit_hash` passt nicht, Abzeichen `image-stale-{id}` | Lupe fordert die 1600er-Datei bzw. die 400er über `lumen-thumb-io` in **Lupengröße** an (eigener kleiner Textur-Platz, nicht die Kachel-LRU) |
| Entwickelte Vorschau | Editor-Rendern `Target::Thumb` (Readback in `logic()`, JPEG auf `lumen-io`); `ThumbRenderer` auf `lumen-thumb-gpu` über `GpuScheduler` für Bilder ohne Editor-Sitzung | Lupe nutzt das Editor-Rendern für ihr live entwickeltes Bild (Lupe, „Vorschaubild auffrischen“) |
| GPU | `GpuScheduler` = Tor nur für Hintergrund-Submits (N6 A18), interaktiver Pfad bleibt auf dem UI-Thread; `AppEvent::Interaction` pausiert Hintergrund 250 ms; `ThumbRenderer` pausiert bei Vordergrund-Decode | Lupe ist interaktiv (s. „GPU und Hintergrundarbeit“) |
| Auswahl | `lumen_core::library::selection` (Menge von `ImageId`, nach jeder Abfrage beschnitten), aktive Kachel (Roving-Fokus) | `compare_pair` liest sie |
| Tasten | `BINDINGS` mit `scope: Scope { Global, Editor, Library }`, `key_action(e, ctx)` mit `KeyContext.view`, Sperre `lumen_core::library::shortcut_gate` | Lupe/Vergleich (Abschnitt Tasten) |
| Befehle | `CommandContext::Library`, `CommandEnv.library`, Menü „Bibliothek“ | `CommandEnv.surface`, `pair` |
| Flächen | Raster `image-grid`/`image-tile-{id}`, Liste `image-list`/`image-row-{id}`, `image-select-{id}`, Stapelleiste `batch-meta`/`batch-star-N`/…, `library-announce`, `library-heading` | `image-loupe-{id}`, `compare-open`, `batch-apply-open` (N6: „kommen mit N7“) |
| Ansicht | `View::Library \| View::Editor` (`view.rs`), `builtin.library.open_editor`, `builtin.view.library` (`G`); Editor-Sitzung bleibt beim Wechsel in die Bibliothek geladen, Autosave flusht | Lupe gibt GPU-Mittel der ruhenden Editor-Sitzung frei (Speicher) |
| Katalog-Metadaten | Tabelle `catalog_meta (key, value)` (N6 A71) | Schlüssel `presets.defaults_version` |
| Sortierung | keine SQL-Kollation: N6 sortiert Dateinamen über den vorberechneten Schlüssel `name_key = natural_key(file_name)` (N6 A49), Ordnung = `lumen_core::util::natural::natural_cmp` (N6 A9) | Preset-Liste sortiert in Rust mit `natural_cmp` (wenige hundert Zeilen) |
| Migration | `001_init.sql`; N6: „`presets` kommt mit N7 als Migration 002“ | `002_presets.sql` |
| Selbsttest | `lumen --selftest-catalog` (headless, eigener Katalog) | Lupen-Schritt kommt dorthin |

N6 schreibt keine Preset-Zeilen und legt die Tabelle `presets` nicht an.

## Ansätze

### A. Bildquelle der Lupe

| Option | Beschreibung | Für | Gegen |
|---|---|---|---|
| A1 | Nur Cache-Vorschau (1600 px) wie im Web | einfach, kein GPU-Aufwand | unbearbeitete RAWs zeigen den **Kamera-Look** des eingebetteten JPEGs, nicht den Lumen-Look; auf 4K-Schirmen weich; 1:1 bliebe Vorschau-Pixel |
| A2 | Immer live entwickeln, ohne Cache | ein Look überall | jedes Blättern wartet auf den Decode (testbox ~1,65 s „bearbeitbar“) — verfehlt „ohne Wartezeit“ |
| **A3** | **Cache sofort, dann live entwickelt; Nachbarn vorab dekodiert und vorab entwickelt** | sofort etwas sehen, danach exakt der Editor-Look; Blättern zu vorbereiteten Bildern ohne Frame Verzug | Speicher (Budget unten), Wechsel Cache → live kann bei unbearbeiteten RAWs sichtbar umspringen |

**Gewählt A3.** Bei unbearbeiteten RAWs springt das Bild beim ersten Ansehen vom Kamera-Look der
eingebetteten Vorschau zum Lumen-Look. Das ist die Folge von N6 O5 = a (Manuel: Raster zeigt die
Kamera-Vorschau) und bleibt bei jedem erneuten Ansehen gleich, weil N7 für unbearbeitete Bilder kein
entwickeltes Vorschaubild schreibt. Das Abzeichen „Vorschau veraltet“ gilt nur für Vorschaubilder
eines **älteren Edit-Stands** (N6-Bedeutung von `image-stale-{id}`), nie für die Kamera-Vorschau
eines unbearbeiteten Bildes (Entscheidung des Spec-Autors, siehe Lupe). Kommt später N6-Option c
(Menü „Vorschaubilder entwickeln“), entfällt das Umspringen für die so entwickelten Bilder von selbst. Vorab-**Entwickeln** statt nur Vorab-Dekodieren, weil
dann beim Blättern nur eine fertige Textur getauscht wird (0 ms GPU), statt Quelle hochladen +
Develop (≈ 10–20 ms auf testbox).

### B. Nativer 1:1-Zoom

| Option | Beschreibung | Für | Gegen |
|---|---|---|---|
| B1 | Proxy hochskalieren (Editor heute, N3-Spec :345) | nichts zu bauen | kein 100 % (Anti-Ziel) |
| B2 | Voller Decode als Quelltextur (24 MP `Rgba16Float` ≈ 195 MB) und Develop in voller Größe | einfach | Entrauschen in voller Größe: Ping-Pong + Akku + Detail-Cache ≈ 1,2 GB VRAM auf der UHD 630 (geteilter Speicher), ≥ 0,6 s je Regler-Stand; 45-MP-Dateien noch schlimmer |
| **B3** | **Quellausschnitt**: nur den Teil des vollen Decodes hochladen, den der sichtbare Bereich (plus Rand) braucht, und genau diesen Bereich in Ausgabegröße entwickeln | Kosten in der Größenordnung des Proxys (ohne Entrauschen ≈ Proxy, mit Entrauschen bis ≈ 2× Proxy, Budget unten); dieselbe Naht braucht N8 für den Kachel-Export (N5-Spec: Kachelrand ≥ 62 Texel) | neue GPU-Uniform-Felder, Begrenzungsrechnung für Rotation/Verzeichnung/TCA, Paritätstest Kachel = Ausschnitt aus Vollbild |

**Gewählt B3.** Verschieben innerhalb des gerenderten Bereichs kostet keinen Develop-Pass (nur ein
anderer UV-Ausschnitt beim Zeichnen); erst beim Verlassen wird eine neue Kachel gerechnet. Mit
Entrauschen braucht eine Kachel den N5-Puffersatz (Quelle, entrauscht, Ping-Pong ×2, Akku,
`detail_cache` Rgba32Float, Masken-Wirkung) in Kachelgröße: N5 maß ≈ 253 MB zusätzlich bei 4,37 MP,
also ≈ 58 MB/MP. Deshalb gelten eigene Deckel und Freigaben (1:1-Zoom, „Grafikspeicher“).

### C. Default-Presets

| Option | Beschreibung |
|---|---|
| C1 | Einmal beim ersten Katalogstart anlegen, danach normale Presets (Web-Verhalten) |
| C2 | Schreibgeschützte, eingebaute Presets (nicht in der Tabelle), „Duplizieren“ zum Ändern |
| **C3** | **wie C1, plus stabiler `builtin_key`; spätere App-Versionen tragen nur neue, nie angelegte Defaults nach; gelöschte bleiben gelöscht, geänderte werden nie überschrieben** |

**Gewählt C3** (Manuel O1 = c). Die Smart-Suggestion findet ihr Preset über `builtin_key` und erst
danach über den Namen, damit Umbenennen sie nicht bricht.

### D. Tasten

| Option | Beschreibung | Für | Gegen |
|---|---|---|---|
| D1 | `library_key_action` (N1, DOM-Namen) direkt in der App aufrufen | schon portiert | liefert Aktionen statt Befehls-IDs; Plugin-Spec verlangt Befehls-IDs (`library_keys` „liefert Befehls-IDs statt direkt Aktionen“); Hilfe-Dialog bräuchte zweite Quelle |
| D2 | eigene Tabelle `LIBRARY_BINDINGS` mit Fläche je Zeile (frühere Fassung dieser Spec) | – | zweite Quelle neben der N6-Tabelle; N6 A39 hat sich für **eine** Tabelle mit Scopes entschieden |
| **D3** | **N6-Tabelle `editor::keys::BINDINGS` (mit `scope`) erweitern: Scope `Loupe` dazu, Lupen-/Vergleichszustand im `KeyContext`, Sperren in `shortcut_gate`; `library_key_action` bleibt Orakel im Test** | eine Quelle für Dispatch, Keymap, Hilfe, Plugin-Konflikte, gleich N6 | `EdKey` und `Scope` wachsen |

**Gewählt D3** (Entscheidung des Spec-Autors, folgt N6 A39).

### E. Batch-Apply: Atomarität

| Option | Beschreibung |
|---|---|
| E1 | Bild für Bild schreiben, Teilerfolg melden (Web-Client in 200er-Teilen) |
| **E2** | **Alle neuen Stände vorab rechnen und prüfen, dann eine Katalog-Transaktion, die auch je Bild eine Zeile `pending_writes('sidecar')` anlegt; die `.lumen`-Dateien schreibt danach der N6-Abarbeiter** |

**Gewählt E2**, wie der Server (`applied == total`, alles oder nichts). Lokal gibt es kein 200er-Limit
und keine Rate-Grenze; Teilerfolge entfallen damit. Die Begleitdateien sind Kopien des Katalogs
(N6-Regel). Weil die `pending_writes`-Zeilen **in derselben Transaktion** entstehen, geht nach einem
Absturz zwischen COMMIT und Dateischreiben keine Begleitdatei verloren (N6 arbeitet `pending_writes`
beim Start ab). Ein Schreibfehler an der Datei macht die Transaktion nicht rückgängig; die Zeile bleibt
mit ihren Wiederholungsregeln stehen.

## Architektur

### Übersicht

```
lumen-core (rein, testbar)
  editor::keys        (N6: BINDINGS mit scope) + Scope::Loupe, KeyContext.overlay, EdKey wächst,
                      library_help_rows(); escape_step/EscStep um Lupe/Vergleich/Dialoge erweitert
  library::shortcut_gate (N6) + Regeln für Lupe/Vergleich
  library::loupe      LoupeState (Index, Rand, verlorenes Bild, Auto-Weiter, Zoom-Anker, Ansagen)
  library::compare    compare_pair(display_ids, selected)
  library::zoom       (N1) Anker <-> Verschiebung, unverändert genutzt
  library::meta       (N1) announce_patch, image_aria_label, next_grid_index
  presets             PresetBody, default_presets(), profile_state(), validate_preset_name(),
                      export_file_name()
  batch               batch_states(bases, profile, groups) -> Result<Vec<ImageEditState>, BatchError>
  editor::actions     + apply_profile_groups()  (Port store.ts:550)
  editor::defaults    default_edit_state(format, make, model, focal) (aus app.rs verschoben),
                      batch_base_without_edit(…)
  editor::view_window zoom_tile_plan()  (Kachel- und Quellrechteck, rein)

lumen-gpu
  params::ViewWindow  Ausgabefenster + Quellkachel; Geo wächst 80 -> 112 B
  pipeline            Developer::render() unverändert, Fenster kommt über DevelopParams

lumen-catalog (N6-Crate, N7 ergänzt)
  migrations/002_presets.sql  Tabelle presets, preset_builtin_tombstones, meta-Schlüssel
  presets.rs          list/create/replace_body/delete/seed_defaults
  batch.rs            apply_batch(…) in einer Transaktion (inkl. pending_writes)
  edits               load_edit, upsert_edit mit expected_revision

app/lumen
  loupe/              mod.rs (Zustand + logic), prefetch.rs (Dekodier-Warteschlange, Vorab-Entwickeln),
                      zoom.rs (Kachel-Aufträge, Verschieben, TileCache), ui.rs (Zeichnen)
  ui/library_compare.rs (neben dem vorhandenen ui/compare.rs = Editor-Vergleichsbalken),
  ui/preset_dialog.rs, ui/step_checkboxes.rs, ui/batch_apply.rs, ui/suggestion.rs (Banner),
  file_dialog.rs (FileDialogPort erweitert)
```

### Threads und Datenfluss

```
UI-Thread (eframe)
  ui():    zeichnet Lupe/Vergleich/Dialoge aus dem Zustand, meldet Klicks/Tasten als Befehle
  logic(): CommandBus-Dispatch, LoupeState-Übergänge, Develop-Aufträge (ein Developer),
           Zoom-Kachel hochladen + rendern, Vorab-Entwickeln (Regeln unter „GPU und
           Hintergrundarbeit“), Readbacks (Vorschaubild auffrischen, Suggestion-Statistik)

lumen-loupe-open (neu, 1 Thread)   open_staged() für Lupe/Vergleich, eine Datei zugleich,
                                   Priorität: aktuelles Bild > Nachbar in Blätterrichtung > anderer
                                   Nachbar; Abbruch per cancel(), sobald ein Bild das Fenster verlässt
lumen-prepare (N3)                 Kachel aus dem vollen Decode schneiden (RGB16 -> Upload-Puffer),
                                   Entrauschen-sigma auf Full (N5), Smart-Suggestion-Statistik aus
                                   dem Readback
lumen-thumb-io (N6)                1600er-Datei bzw. 400er-BLOB für die Lupe dekodieren
lumen-catalog-w / -read (N6)       Meta, Edits, Presets, Batch-Transaktion / load_edit, Listen
lumen-io (N3)                      YAML lesen/schreiben (atomar), .lumen über pending_writes
```

Datenfluss Lupe: `display_ids` + Start-ID → `LoupeState` → für aktuelles Bild und Nachbarn
`load_edit` (Katalog) + Sofortbild (`lumen-thumb-io`, sonst `StageEvent::Preview`) + `open_staged`
(Datei) → `Editable`-Proxy (CPU) → Upload + Develop in die Lupen-Ausgabetextur (Proxy-Ausgabegröße
wie Editor `Target::Full`, egui skaliert beim Zeichnen) → Zeichnen. `Full` bleibt als
`Arc<Rgb16Image>` für den Zoom (Budget unten).

Datenfluss Batch: Auswahl + Preset + Gruppen → `Catalog::apply_batch` auf `lumen-catalog-w` lädt
Basis-Stände → `lumen_core::batch::batch_states` → Prüfen → Transaktion (Edits + `pending_writes`) →
Antwort an UI → Toast, `EditChanged` je Bild (N6 markiert Vorschaubilder veraltet und plant
`ThumbRenderer`-Aufträge), N6-Abarbeiter schreibt die Begleitdateien.

### lumen-core im Detail

**`editor::keys` + `library::shortcut_gate`** (N6-Bausteine, N7 erweitert; ersetzt die frühere
eigene Tabelle `LIBRARY_BINDINGS`, Entscheidung des Spec-Autors nach N6 A39)

```rust
// N6: pub enum Scope { Global, Editor, Library }   N7: + Loupe
// Builder darf `scope` zu einer Menge (Bitmaske) machen, damit 0–9/P/X/U/E nicht je Scope doppelt
// stehen; Verhalten gleich.
pub enum Overlay { None, Loupe { zoomed: bool }, Compare, Dialog }   // neu in KeyContext
pub struct KeyContext { /* N6: view, single_keys_enabled, typing, popup_open, … */ pub overlay: Overlay }
pub fn key_action(e: &KeyInput, cx: &KeyContext) -> Option<&'static str>;     // N6, N7 erweitert
pub fn library_help_rows() -> Vec<ShortcutRow>;  // vorhandener Typ ShortcutRow (keys.rs:596)
```

Sperrregeln in dieser Reihenfolge (Port `isShortcutBlocked` + `onImageKey` + `Loupe.onKeyDown`, in
`shortcut_gate` bzw. `key_action`):
1. Alt, Strg oder Meta gedrückt → keine Bibliotheks-Einzeltaste. AltGr unter Windows = Strg+Alt →
   gesperrt.
2. **Umschalt**: Web wertet `e.key` aus und schreibt Buchstaben klein (`libraryKeys.ts:46`), deshalb
   lösen `Shift+P`, `Shift+X` und `P` mit Feststelltaste genauso aus wie `p`. Regel: **Buchstaben
   ignorieren Umschalt** (und die Feststelltaste); **Ziffern nur ohne Umschalt** (`Shift+1` = „!“ trifft
   im Web nichts). `Chord::matches` vergleicht Modifikatoren heute exakt (`keys.rs:217-229`); N7 gibt
   Bibliotheks-Buchstaben-Bindungen ein Kennzeichen `shift_any` (Entscheidung des Spec-Autors).
3. `typing` oder `popup_open` → nichts (Esc behandelt der Esc-Stapel, nicht diese Funktion).
4. `Overlay::Compare` und `Overlay::Dialog` → nichts (Vergleich ohne Einzeltasten, `CompareView`).
5. `Overlay::Loupe` (Scope `Loupe`): Pfeil links/rechts **immer** (auch bei ausgeschalteten
   Einzeltasten, WCAG 2.1.4); danach nur mit `single_keys_enabled`: `0–9`, `P`, `X`, `U`, `E`, `Z`.
   Enter, `C`, `?` tun in der Lupe nichts (`Loupe.tsx:156-177`). Bibliotheks- und Global-Bindungen
   außer diesen ruhen, solange die Lupe offen ist.
6. `Overlay::None` in der Bibliothek (Scope `Library`): Pfeile/Pos1/Ende/Leertaste sind Fokus- und
   Auswahltasten der N6-Fläche (nicht gesperrt durch die Einstellung, wie Web `LibraryGrid.tsx:82-99`);
   **Enter immer** (N6-Regel bleibt, Enter ist kein Zeichen-Kürzel im Sinn von WCAG 2.1.4; im Web hing
   Enter an der Einstellung, Abweichung markiert); nur mit `single_keys_enabled`: `0–9`, `P`, `X`, `U`,
   `E`, `C`, `?`. `Z` tut nichts.

`library_key_action` (N1) bleibt unverändert und ist im Test das Orakel: für jede Taste der Web-Menge
im Scope `Library` muss `key_action` den Befehl liefern, der der Aktion entspricht. Weil `KeyInput` kein
Umschalt-Feld im DOM-Sinn hat, baut der Test die DOM-Taste aus (`EdKey`, Umschalt) über eine feste
Tabelle für das deutsche Layout (`Shift+1` → „!“, `Shift+p` → „P“, `Shift+ß` → „?“ …) und vergleicht
dann.

**`EdKey`** wächst um `Num1`…`Num9`, `U`, `X`, `C`, `Enter`, `Home`, `End`, `Space`, soweit N6 sie
nicht schon ergänzt (Name bleibt aus Kompatibilität `EdKey`). Ziffern der Hauptreihe und des
Ziffernblocks gelten gleich (Web `e.key`). `?` kommt wie in N3 über das Text-Ereignis (deutsches
Layout: Shift+ß).

**`library::loupe`** (neu, rein; Port der Zustandslogik aus `Loupe.tsx`)

```rust
pub struct LoupeState {
    pub current: ImageId, pub index: usize, last_index: usize,
    pub zoom: Option<ZoomAnchor>, pub opened_from_key: bool, pub direction: NavDir,
}
impl LoupeState {
    pub fn open(ids: &[ImageId], start: ImageId, from_key: bool) -> Option<LoupeState>;
    pub fn go_to(&mut self, ids: &[ImageId], to: usize, prefix: Option<&str>, names: &dyn Fn(ImageId)->String)
        -> Option<String>;                      // Ansage oder None (Rand/gleicher Index)
    pub fn on_list_changed(&mut self, ids: &[ImageId], names: …) -> ListChange; // Kept | Moved{announce} | Empty
    pub fn after_meta(&mut self, ids: &[ImageId], patch: &ImageMetaPatch, auto_advance: bool, names: …)
        -> Option<String>;
    pub fn set_zoom(&mut self, z: Option<ZoomAnchor>) -> Option<&'static str>; // „Zoom 1:1“/„Eingepasst“
    pub fn position_text(&self, n: usize) -> String; // „i / n“
}
```

**`library::compare`**: `compare_pair(display_ids, selected) -> Option<(ImageId, ImageId)>` = die
ausgewählten Bilder in Anzeige-Reihenfolge, nur bei genau zwei (`Library.tsx:327-331`).

**`presets`** (neu)

```rust
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetBody { pub adjustments: Adjustments, #[serde(default)] pub masks: Vec<PresetMask>,
                        #[serde(default)] pub geometry: Option<PresetGeometry> }
pub struct DefaultPreset { pub key: &'static str, pub name: &'static str, pub body: PresetBody }
pub fn default_presets() -> &'static [DefaultPreset];   // aus include_str!("…/default-presets.json")
pub fn profile_state(b: &PresetBody) -> ImageEditState;  // Geometrie-Defaults wie _DEFAULT_GEOMETRY
pub fn validate_preset_name(name: &str) -> Result<String, PresetError>; // getrimmt zurück
pub fn validate_body(b: &PresetBody) -> Result<(), PresetError>;       // für Katalog-Zeilen/Defaults
pub fn export_file_name(name: &str) -> String;           // [^\w.-]+ -> "_", + ".yaml"
```

Kein eigener Sortierschlüssel: die Preset-Liste sortiert mit `natural_cmp` in Rust (N6 A9/A49, keine SQL-Kollation), siehe
Datenmodell.

`profile_state` = `PresetDialog.tsx:260`: `crop = geometry?.crop ?? None`, `straightenAngle ?? 0`,
`lensCorrection ?? None`, `lensProfileId ?? None`, `manualLensOverride ?? false`; Masken übernommen;
Adjustments unverändert (PV bleibt `None`, wenn das Preset keine hat).

`validate_preset_name` = Namensteil von `PresetIn`: nach Trim 1..80 **Zeichen** (Codepunkte wie
Pydantic). Die Werteprüfung (Adjustments-Bereiche, höchstens 4 + 4 Masken, Geometrie mit
`MAX_PRESET_STRAIGHTEN` 0,18) macht beim YAML-Import schon `parse_profile_yaml`
(`profile_yaml.rs:344-401`, mit den N1-Texten „Profil-Datei hat ungültige Anpassungen: …“ usw.); N7
erfindet dafür keine eigenen Texte. `validate_body` prüft dasselbe für Katalog-Zeilen und die
Default-JSON (gleiche lumen-core-`Validate`-Funktionen wie der Parser).

**`batch`** (neu, rein): `batch_states(bases: &[ImageEditState], profile: &ImageEditState, groups:
&GroupSet) -> Result<Vec<ImageEditState>, BatchError>` = für jede Basis `merge_groups(base, profile,
groups)` (N1, `profile_groups.rs:196`), danach `ImageEditState`-Prüfung (Winkel ±3,15, Crop-Bereich,
Masken-Grenzen, wie `presets.py:426-440`); **kein** Klemmen (Server-Parität; der Editor klemmt beim
Laden per `apply_edit_state`). Fehler nennt den Index → App setzt den Dateinamen ein. Leere `groups` →
`BatchError::NoGroups` (Server 422).

**`editor::actions`** ergänzt (Port `store.ts`):
- `apply_profile_groups(profile: &ImageEditState, groups: &GroupSet, now)` (`store.ts:550-580`):
  ein Undo-Schritt; Basis = aktueller Stand; `merge_groups`; danach PV per
  `normalize_process_version` (alles außer 2 → 1); Maskenauswahl aufheben; Crop klemmen (`None` →
  Default-Crop), Winkel auf ±`MAX_STRAIGHTEN_RADIANS` klemmen, Linse klemmen (`None` → Default).
- (`apply_masks`, `store.ts:491`, kommt mit N9, siehe Nicht-Ziele.)
- Vorhandenes `apply_adjustments` (`actions.rs:155`) für die Smart-Suggestion: Start von
  `default_adjustments()`, PV = explizite PV des Presets sonst aktuelle; `hsl`/`toneCurve` kommen
  normalisiert als `None` an und setzen zurück (`store.ts:210-235`).

**`editor::defaults`**:
- `default_edit_state(format, make, model, focal) -> ImageEditState` = heutige
  `app.rs::default_state_for_open_image` (`app.rs:2397`) als reine Funktion (`EditorState::new()` =
  PV2, bei RAW mit Profiltreffer `auto_lens`). `format` ist die N6-Spalte (`raw:*` = RAW). Die App ruft
  sie an den drei N4-Stellen und in Lupe/Vergleich.
- `batch_base_without_edit(format, make, model, focal) -> ImageEditState` = Basis für Bilder ohne
  Edit im Batch. `EditorState::new().to_edit_state()` liefert `crop: Some(voll)` und `lensCorrection:
  Some(default)` (`state.rs:106-118`), der Server-`default_state` dagegen `crop: null`,
  `lensCorrection: null`. Die Batch-Basis nimmt deshalb die Server-Form (PV2, `crop: None`,
  `lensCorrection: None`, `lensProfileId: None`) und setzt **nur** bei RAW mit Profiltreffer die
  Objektivprofil-Automatik (`lensCorrection` + `lensProfileId`, Entscheidung des Spec-Autors 8). Der
  Editor lädt `None` als Default-Crop bzw. ohne Linse, das Bild ist dasselbe.

**`editor::view_window`** (neu, rein): Kachelplan für den Zoom (Abschnitt 1:1-Zoom).

### lumen-gpu im Detail: Quellausschnitt (`ViewWindow`)

```rust
pub struct ViewWindow {
    /// Ausgaberechteck in Pixeln des vollen, entwickelten Ausgabebildes (nach Crop/Drehung, 1:1),
    /// das in das Ziel gerendert wird. Zielgröße = out_rect.size.
    pub out_rect: PxRect,
    /// Volle Ausgabegröße (crop_output_size der vollen Quelle).
    pub out_full: [u32; 2],
    /// Rechteck der vollen Quelle, das als Quelltextur hochgeladen ist (Quellpixel).
    pub src_tile: PxRect,
    /// Volle Quellgröße (für Masken- und Linsen-UV).
    pub src_full: [u32; 2],
}
pub struct DevelopParams { …, pub view: Option<ViewWindow> } // None = heutiges Verhalten
```

`Geo` (Bindung 5) wächst von 80 auf **112 B** um zwei `vec4<f32>`:
- `win = (out_rect.x / out_full.w, out_rect.y / out_full.h, out_rect.w / out_full.w, out_rect.h / out_full.h)`;
  der Vertex-Shader rechnet `v_uv_full = win.xy + v_uv * win.zw` vor der bestehenden UV-Matrix.
- `tile = (src_tile.x / src_full.w, src_tile.y / src_full.h, src_full.w / src_tile.w, src_full.h / src_tile.h)`;
  **jede** Abfrage der Quelltextur (Zentrum, TCA-R/B, Detail-Cache-Randband, Entrauschen) rechnet
  zuletzt `uv_tile = (uv_src - tile.xy) * tile.zw`. Masken, Vignette und Verzeichnung rechnen weiter
  in `uv_src` der **vollen** Quelle (Masken-UV liegt im Quellsystem, N4).
- `None` → `win = (0,0,1,1)`, `tile = (0,0,1,1)`: Develop ist bitgleich zu N5 (Test über alle Goldens,
  `geo_layout_wie_wgsl` angepasst, PV1-insta-Snapshot unverändert, weil der PV1-Block nicht berührt
  wird).
- Detail-Cache und Entrauschen arbeiten auf der Kachel in Quellpixel-Abstand (gleiche Texelweite wie
  die volle Quelle) → identisch zur vollen Rechnung, solange der Kachelrand reicht. **Rand 64
  Quelltexel** (Entrauschen 62 + Detail 2, N5-Spec „Export“) auf allen Seiten, an Bildrändern auf das
  Bild geklemmt (dort klemmt auch die volle Rechnung).
- **Entrauschen-sigma** kommt immer aus der Schätzung auf dem vollen Decode (N5 Punkt 6, „sigma
  global, nie pro Kachel“); `DevelopParams` reicht es durch, die Kachel schätzt nie selbst.
- Masken-Wirkungs-Cache (N4): Schlüssel enthält das Fenster; zwei LRU-Einträge reichen weiter
  (Lupen-Kachel ersetzt nichts im Editor, weil Editor und Lupe nie gleichzeitig rendern).

N8 benutzt `ViewWindow` für den Kachel-Export (gleiche Randregel). Das ist der Grund, die Naht in
`lumen-gpu` statt in der App zu bauen. Die Plugin-Spec verlangt für N7 außerdem eine
„Kachel-Schnittstelle, in die N11a die Plugin-Kachel-LRU einhängt“: das ist `ViewWindow` (Fenster +
Quellkachel) zusammen mit dem `TileCache` der Lupe (`loupe/zoom.rs`, ein Eintrag, Schlüssel = Bild +
`edit_hash` + `ViewWindow`). N7 hält den Schlüssel als eigenen Typ `TileKey`, damit N11a eine LRU mit
mehr Einträgen und Plugin-Kacheln dahinter hängen kann; N7 baut keine Plugin-Teile.

### lumen-catalog im Detail (N7-Teil)

- Migration `002_presets.sql` (N6: „`presets` kommt mit N7 als Migration 002“), Schema unten; Ablauf
  nach N6 (Sicherung per `VACUUM INTO`, eigene Transaktion, `user_version = 2`).
- `presets.rs`: `list() -> Vec<PresetRow>` (sortiert), `create(name, body, origin) -> Result<PresetId,
  PresetDbError>`, `replace_body(id, body)`, `delete(id)`, `seed_defaults(defaults, version)`
  (idempotent, eine Transaktion). Alles über den N6-Writer `lumen-catalog-w`, `list` über
  `lumen-catalog-read`.
- **Edits**: `load_edit(id, req)` (Lese-Verbindung) und `upsert_edit(id, state, at, expected_revision,
  req)`: Bedingung `revision = expected` bzw. Zeile fehlt; sonst `EditConflict { current_revision }`,
  nichts geschrieben. Der Editor-Autosave schickt die Revision mit, die er beim Öffnen bzw. letzten
  Speichern bekam (sonst überschriebe er ein Batch-Ergebnis). Konfliktverhalten im Editor unter
  Batch-Apply.
- `batch.rs`: `apply_batch(ids, profile, groups, base_for: impl Fn(&ImageRowLite)->ImageEditState)
  -> Result<BatchOutcome, BatchDbError>`: `BEGIN IMMEDIATE`; Basis-Stände laden (vorhandener Edit,
  auch `provisional = 1`, sonst `base_for` = `batch_base_without_edit`); `lumen_core::batch::
  batch_states`; je Bild:
  - `state_json` = kanonisches JSON des neuen Stands, `edit_hash` = SHA-256 nach N6 A13
    (`serde_json::to_vec(&state.normalized())`), `updated_at` = jetzt, `provisional = 0` (der Nutzer
    hat diesen Stand für genau dieses Katalog-Bild erzeugt; Entscheidung des Spec-Autors), Felder
    `sidecar_*` bleiben bis zum Dateischreiben;
  - `UPDATE edits … WHERE image_id = ? AND revision = ?` (Revision + 1) bzw. `INSERT` mit
    `revision = 1`; trifft ein `UPDATE` 0 Zeilen oder kollidiert ein `INSERT` → Rollback, `Conflict`;
  - `INSERT OR IGNORE INTO pending_writes (image_id, 'sidecar', now, 0)`;
  - Statements in Gruppen zu ≤ 500 Parametern (N6-Muster).
  `COMMIT`; danach `EditChanged` je Bild und Weckruf an den `pending_writes`-Abarbeiter.

### App im Detail

- **`CommandContext::Library`** und `CommandEnv.library` kommen mit N6. N7 ergänzt `CommandEnv` um
  `surface: Overlay` (gleicher Typ wie im `KeyContext`), `pair: bool` (genau zwei ausgewählt),
  `loupe_can_zoom: bool`, `has_presets: bool`; `selection` (vorhanden, `u32`) bleibt.
- **Esc-Stapel**: N7 erweitert die vorhandene reine Funktion `lumen_core::editor::keys::escape_step`
  / `EscStep` (N3/N4: Popup, Modal, Picker, Crop) statt eine zweite zu bauen. Reihenfolge:
  1. offenes Popup (Label-Palette, ComboBox, Kontextmenü) schließt sich selbst;
  2. Anwenden-Panel im Preset-Dialog bzw. Lösch-Bestätigung schließt nur sich;
  3. Lupe gezoomt → nur Zoom verlassen (`Modal.onEscape` = true);
  4. oberster Dialog (Lupe, Vergleich, Preset-Dialog, Batch-Dialog, Hilfe) schließt;
  5. sonst wie bisher: im Editor N3/N4 (Picker, Crop, `builtin.escape`), in der Bibliothek N6
     (Auswahl aufheben nach N6 O3 = b).
  Esc wird verbraucht, sobald eine Stufe greift (Web: `stopPropagation`, `Modal.tsx:84-96`). Neue
  `EscStep`-Varianten: `ClosePanel`, `LeaveZoom`, `CloseOverlay`.
- **Dialoge** nach dem Muster von `ui/help.rs` (egui `Modal`): Hintergrund nimmt keine Eingaben, Tab
  bleibt im Dialog (Fokusfalle wie `Modal.tsx:97-113`), beim Öffnen Fokus auf das erste fokussierbare
  Element bzw. den Dialog (`Modal.tsx:81-82`), beim Schließen zurück auf das auslösende Element
  (`Modal.tsx:~120`) — außer bei der Lupe (eigene Regel).
- **FileDialogPort** (`app.rs:134`) bekommt `pick_profile(start) -> Result<Option<PathBuf>,
  DialogMissing>` (Filter „YAML-Profil“ `*.yaml`, `*.yml`) und `save_profile(start, default_name) ->
  Result<Option<PathBuf>, DialogMissing>`; `RfdDialog` implementiert beides auf demselben Thread-Weg
  wie N3 `pick`; die kittest-Fake gibt feste Pfade zurück.
- **Einstellungen** (`settings.toml`): im N6-Abschnitt `[library]` neu `auto_advance = false` (Web
  `lumen.library.autoAdvance`, Default aus), neu `[presets] last_dir` (letzter YAML-Ordner). Die
  Einzeltasten-Einstellung heißt seit N3 `single_key_shortcuts` (`settings.rs:36`).

## Datenmodell

### Tabelle `presets`

```sql
CREATE TABLE presets (
  id           INTEGER PRIMARY KEY AUTOINCREMENT, -- nie wiederverwendet (N6 A66; Task 10 Fix-Runde)
  name         TEXT    NOT NULL UNIQUE,          -- getrimmt, 1..80 Zeichen, exakter Vergleich (BINARY)
  body         TEXT    NOT NULL,                 -- JSON {adjustments, masks, geometry}, camelCase
  body_version INTEGER NOT NULL DEFAULT 1,       -- Format des body; 1 = lumenProfile 1 ohne name
  origin       TEXT    NOT NULL CHECK (origin IN ('own','default','yaml','marketplace')),
  builtin_key  TEXT    UNIQUE,                   -- nur origin='default', z. B. 'portrait'
  remote_id    TEXT,                             -- N9 (Marketplace), N7 schreibt NULL
  genre        TEXT,                             -- N9, NULL
  description  TEXT,                             -- N9, NULL
  created_at   INTEGER NOT NULL,                 -- ms seit Epoche, UTC
  updated_at   INTEGER NOT NULL
);
CREATE TABLE preset_builtin_tombstones (builtin_key TEXT PRIMARY KEY, deleted_at INTEGER NOT NULL);
-- catalog_meta (N6-Tabelle key/value): 'presets.defaults_version' = höchste angelegte Default-Version
CREATE TABLE batch_undo (                      -- höchstens eine Zeile: letzte Preset-Anwendung (O3 = b)
  id           INTEGER PRIMARY KEY CHECK (id = 1),
  preset_name  TEXT    NOT NULL,
  image_count  INTEGER NOT NULL,
  created_at   INTEGER NOT NULL
);
CREATE TABLE batch_undo_items (
  image_id      INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  prev_state    TEXT,                          -- state_json vor dem Batch, NULL = kein Edit
  prev_hash     TEXT,                          -- edit_hash vor dem Batch
  prev_prov     INTEGER,                       -- provisional vor dem Batch
  new_revision  INTEGER NOT NULL,              -- Revision nach dem Batch (Gültigkeitsprüfung)
  new_sidecar_sha256 TEXT                      -- vom Batch geschriebene .lumen (nach dem Schreiben)
);
```

Kein Sortier-Index und keine Kollation (N6 hat keine, A49): `list()` liest die wenigen hundert Zeilen
und sortiert in Rust mit `natural_cmp`, Gleichstand nach `id`.

- **Ein JSON-Feld `body`** statt Spalten je Teil: es ist dasselbe Format wie YAML und Wire, Lesen und
  Schreiben laufen über serde (`PresetBody`, `deny_unknown_fields`), und künftige Teile
  (`plugins:` aus der Plugin-Spec, `body_version` 2) kommen ohne Spalten-Migration dazu.
- **Lesen normalisiert** wie Pydantic `Adjustments`: fehlende Zahlen → Default (0, außer
  `noiseReductionDetail` 0,5), `hsl`/`toneCurve`/`processVersion` → `None`. Eine Zeile, die nicht
  parst oder `validate_body` nicht besteht, wird in der Liste mit „Preset beschädigt“ gezeigt (nur
  Löschen und YAML-Export der Rohdaten sind möglich), nie still verworfen. `body_version` größer als
  bekannt → „Preset stammt aus einer neueren Lumen-Version“ (gleiche Einschränkung).
- **Sortierung** wie `GET /presets?sort=name` (Standard): `natural_cmp` (N6 A9/A49,
  Groß/Klein gefaltet, Zahlen natürlich, in Rust), Gleichstand nach `id`. Damit gilt in der App **eine**
  Sortierregel für Dateinamen und Presets. Entscheidung des Spec-Autors (Postgres-Kollation des Webs
  ist nicht festgelegt; frühere Fassung hatte eine eigene DIN-5007-Regel).
- **Name eindeutig**, exakter Vergleich nach Trim (Postgres `uq_presets_user_name`, `models.py:70`).

### Default-Presets: Datenquelle

Neue Datei `backend/schemas/default-presets.json` (Builder-Ruling 1, wandert mit N9 nach `schemas/`):

```json
{ "version": 1,
  "presets": [
    { "key": "neutral", "name": "Neutral",
      "adjustments": { "exposure": 0, "contrast": 0, "highlights": 0, "shadows": 0, "whites": 0,
                       "blacks": 0, "temperature": 0, "tint": 0, "vibrance": 0, "saturation": 0 } },
    { "key": "punchy", "name": "Punchy", "adjustments": { … } }
  ] }
```

- Optionales Feld `versionAdded` je Eintrag (fehlt = 1): die Default-Version, mit der das Preset dazukam
  (Nachtragen nach C3, Manuel O1 = c). Die Datei-`version` ist das Maximum aller `versionAdded`.
- 20 Einträge in der Reihenfolge von `auth.py:39-245`, Werte **genau** wie dort (Tabelle in Anhang A,
  gegen `auth.py` nachgeprüft am 2026-12-05).
  Felder, die `auth.py` nicht setzt, fehlen auch in der JSON (Normalisieren beim Lesen). Kein Preset
  hat `masks`, `geometry`, `processVersion`, `hsl`, `toneCurve`.
- Schlüssel (stabil, nie ändern): `neutral`, `punchy`, `soft-mood`, `bw-prep`, `portrait`,
  `landscape`, `city`, `nature`, `animals`, `sport`, `macro`, `astro`, `food`, `wedding`, `indoor`,
  `concert`, `beach`, `snow`, `autumn`, `architecture-detail`.
- **Sync-Test im Backend** (`backend/tests/test_default_presets_sync.py`, läuft in `ci.sh`): vergleicht
  `_DEFAULT_PRESETS` (Name, Reihenfolge, Werte) mit der JSON. `auth.py` bleibt unverändert (fällt mit N9
  weg). Rust-Test `lumen-core/tests/default_presets.rs`: 20 Stück, Namen eindeutig, jedes Preset
  besteht `validate_preset_name` und `validate_body`, die sechs `Genre`-Namen aus `suggest_preset.rs:23` sind dabei.
- Achtung: Das Preset heißt `Architektur-Detail` (CLAUDE.md nennt es verkürzt „Architektur“).

### Katalog-Edits

Unverändertes N6-Format der Tabelle `edits` (`state_json` als `ImageEditState`-JSON, `edit_hash`,
`revision` ab 1, `updated_at`, `provisional`, `sidecar_*`). N7 ändert kein Schema an `edits`, ergänzt
nur `expected_revision` an `upsert_edit` und `apply_batch` (beide pflegen `state_json`, `edit_hash`,
`revision`, `updated_at` wie N6). Batch-Apply schreibt **kein** `loaded_preset`-Feld (das Web merkt
sich das geladene Preset nur in der Editor-Sitzung).

## Funktionen im Detail

### Bibliothek: Tasten auf Kachel und Zeile

Port `pages/Library.tsx:335-363 onImageKey`, ausgelöst nur, wenn die Kachel bzw. Zeile selbst den
Fokus hat (Web `target === currentTarget`):

| Befehl | Taste | Wirkung |
|---|---|---|
| `builtin.library.rate_0`…`rate_5` (N6) | `0`–`5` | Sterne des fokussierten Bildes (nicht der Auswahl, Web `changeMeta([id])`) |
| `builtin.library.label_red/_yellow/_green/_blue` (N6) | `6`/`7`/`8`/`9` | Label setzen; gleiches Label erneut = bleibt (Web setzt, toggelt nicht); Lila hat keine Taste |
| `builtin.library.flag_pick/_reject/_none` (N6) | `P`/`X`/`U` | Markierung |
| `builtin.library.loupe_open` (neu) | Enter | Lupe ab diesem Bild, `opened_from_key = true`; **ersetzt** die N6-Belegung Enter → `open_editor` (N6 A21 sieht das vor); Enter bleibt wie in N6 auch bei ausgeschalteten Einzeltasten aktiv |
| `builtin.library.open_editor` (N6) | `E` | Editor mit diesem Bild |
| `builtin.library.compare_open` | `C` | bei `pair` Vergleich, sonst Ansage „Zum Vergleichen genau zwei Bilder auswählen“ |
| `builtin.help.shortcuts` | `?` | Hilfe-Dialog, Bibliotheks-Abschnitt zuerst |

Meta-Änderungen laufen über den N6-Pfad (optimistisch, Ansage vor dem Speichern, Rollback mit
„Änderung nicht gespeichert“). In der Lupe benutzen die Tasten und die Leiste dieselben Befehle; das
Ziel ist dann das aktuelle Lupenbild (`CommandEnv.surface = Loupe`). Die Pfeil-/Pos1-/Ende-/Leertasten-
Logik (`next_grid_index`, Spalten messen, Roving-Tabindex) ist N6; N7 ändert sie nicht. In der Liste
gibt es nur hoch/runter.

**Doppelklick** auf die Bildfläche von Kachel/Zeile öffnet ab N7 die **Lupe** (Lightroom-Gewohnheit;
N6 A21 öffnete den Editor). Der Editor bleibt über `E`, `image-edit-{id}` und `loupe-edit` erreichbar.
Entscheidung des Spec-Autors 5.

### Lupe

**Öffnen**: Enter auf Kachel/Zeile, Knopf `image-loupe-<id>` („Lupe“), Doppelklick auf Kachel/Zeile
(Desktop-Zusatz), Menü „Ansicht → Lupe“ (aktives Bild). Mit leerer Liste nicht möglich (Knopf aus).

**Liste**: die `display_ids` der Bibliothek beim Öffnen und bei jedem späteren Neuladen (N6). Kein
eigener Schnappschuss.

**Blättern** (`goTo`, `Loupe.tsx:141-148`): kein Umlauf; Ziel = aktueller Index → nichts; sonst Zoom
zurücksetzen, `direction` merken, Ansage „<Dateiname>, Bild i von n“ bzw. mit Präfix
„<Änderungstext> – weiter: <Dateiname>, Bild i von n“. Wege: Pfeil links/rechts (immer), Knöpfe
`loupe-prev`/`loupe-next` (am Rand `aria-disabled`-Gegenstück: AccessKit `disabled`-Zustand **ohne**
den Fokus zu verlieren — der Knopf bleibt fokussierbar und tut nichts), Wischen auf dem Touchpad bzw.
Touchscreen (≥ 50 px horizontal, |dx| ≥ |dy|, links = weiter, im Zoom aus; Mausrad blättert **nicht**,
Spec-Autor: Rad ist auf Laptops zu empfindlich).

**Fehlende und offline Bilder** bleiben in der Liste (N6 A71: N6 blendet „fehlt“ nicht aus; Filter
wirken auf sie wie auf alle Bilder). Die Lupe überspringt sie beim Blättern **nicht** (sonst stimmte „Bild i von n“ nicht
mehr mit dem Raster überein, und Bewerten aus dem Cache-Bild ist gewollt, Meta lebt im Katalog): sie
zeigt das Cache-Bild bzw. den Platzhalter mit Hinweis „Datei fehlt“ bzw. „Laufwerk nicht verbunden“,
kein Decode, kein Zoom, `loupe-edit` aus. Nur der Editor überspringt sie beim Blättern (N6 A65).
Entscheidung des Spec-Autors.

**Verlorenes Bild** (`Loupe.tsx:92-119`): verschwindet das aktuelle Bild nach einem Neuladen aus der
Liste (Filter nach eigener Meta-Änderung außerhalb der Sticky-Menge, Entfernen aus dem Katalog), bleibt die Lupe am
selben Index, auf die Listenlänge geklemmt, nimmt diesen Nachbarn, setzt den Zoom zurück und sagt
„Bild nicht mehr in der Liste – jetzt: <Dateiname>, Bild i von n“. Leere Liste → Lupe schließt, Fokus
auf `library-heading` (Desktop-Verbesserung: im Web rendert `Loupe.tsx:121` dann nur nichts und der
Dialog bleibt leer offen).

**Meta in der Lupe**: Tasten (mit Einzeltasten) und die Leiste. Danach Auto-Weiter
(`Loupe.tsx:150-154`): ist `auto_advance` an und gibt es ein nächstes Bild → `go_to(index+1,
announce_patch(patch, 1))`; am letzten Bild nicht. Sonst Ansage `announce_patch` (N6-Pfad).

**Editor**: `E` bzw. `loupe-edit` „Im Editor öffnen“ schließt die Lupe und öffnet den Editor mit dem
aktuellen Bild. Bei `missing` aus, Titel „Datei fehlt – Ordner wieder verbinden“; bei offline
Volume aus, Titel „Laufwerk nicht verbunden“ (Desktop-Zusatz).

**Bildfläche und Quellen** (A3):
1. **Sofortbild**, in dieser Reihenfolge, das erste vorhandene:
   a. 400er-Kachel-Textur aus der N6-Textur-LRU (im nächsten Frame, unscharf vergrößert);
   b. 1600er-Datei bzw. 400er-BLOB aus `thumbs.sqlite`, über `lumen-thumb-io` in Lupengröße
      dekodiert (Ziel ≤ 50 ms auf testbox, wie N6 G3b) — ersetzt a;
   c. ohne Cache-Eintrag: `StageEvent::Preview` von `open_staged` (eingebettete JPEG-Vorschau,
      < 150 ms nach Decode-Start, N2).
   Fehlt alles und läuft noch kein Decode: Platzhalter `loupe-placeholder` „Noch keine Vorschau – wird
   erzeugt …“ (Desktop-Text, das Web verwies auf den Editor). Datei fehlt und kein Cache: „Datei fehlt –
   keine Vorschau vorhanden.“ Die Lupe hält dafür einen eigenen kleinen Textur-Platz (aktuell + zwei
   Nachbarn), nicht die Kachel-LRU (die hält nur Kachelgröße, N6 A31).
2. **`loupe-stale`** „Vorschau veraltet“ (Web-Text, `staleThumbs.tsx`; Titel „Vorschau wird gerade
   erneuert“, Desktop-Text) steht nur, wenn das Sofortbild ein entwickeltes Vorschaubild eines
   **anderen `edit_hash`** ist (gleiche Bedeutung wie N6 `image-stale-{id}`). Eingebettete
   Kamera-Vorschauen unbearbeiteter Bilder sind nicht „veraltet“ und bekommen kein Abzeichen
   (Entscheidung des Spec-Autors; sonst trüge beim Sichten frischer Karten-Bilder jedes Bild das
   Abzeichen).
3. Sobald das live entwickelte Bild fertig ist, ersetzt es das Sofortbild an derselben Stelle (gleiche
   Einpassung, kein Sprung) und `loupe-stale` verschwindet.
4. **Vorschaubild auffrischen** (Entscheidung des Spec-Autors): Ist das Bild bearbeitet und passt der
   Cache-Eintrag nicht zum aktuellen `edit_hash`, gibt die Lupe nach ≥ 2 s auf demselben Bild einen
   Auftrag an den N6-Weg „Editor-Rendern“ (`Target::Thumb` aus dem schon geladenen Proxy, Readback in
   `logic()`, JPEG auf `lumen-io`, Cache-Eintrag `developed`). Kein Decode, ein Render; nie während
   Blättern im Schnelltakt oder im Zoom. Das beschleunigt auch das Erneuern nach Batch-Apply für die
   Bilder, die man sich ansieht. Für **unbearbeitete** Bilder schreibt die Lupe nichts in den Cache
   (N6 O5 = a: Raster zeigt die Kamera-Vorschau).
5. Edit-State: `load_edit(id)`; ohne Edit `default_edit_state(format, make, model, focal)`. Der Stand
   geht wie beim Laden im Editor durch `apply_edit_state` / `ImageEditState::normalized()` (Klemmen),
   damit Lupe und Editor dasselbe zeigen, auch für ungeklemmte Batch-Ergebnisse (Entscheidung des
   Spec-Autors 9). Bilder mit `sidecar_state` `newer`, `unreadable`, `corrupt` oder `mismatch` haben
   keinen Katalog-Edit (N6 übernimmt die Datei dann nicht): die Lupe zeigt den Standard-Stand und in der
   Kopfzeile den N6-Abzeichentext („Bearbeitung aus neuerer Version“, „Bearbeitung nicht lesbar“ …) als
   `loupe-sidecar` (Desktop-ID).
6. **Zielgröße**: wie der Editor (`Target::Full` rendert in **Proxy-Ausgabegröße**, `render.rs:44`, egui
   skaliert beim Zeichnen). Ein Rendern direkt auf die eingepasste Größe würde den 2560er-Proxy ohne
   Mipmaps mehr als 2:1 verkleinern und anders aussehen als der Editor (Aliasing). Auf 4K-Schirmen wird
   das Live-Bild deshalb wie im Editor leicht vergrößert (Proxy-Deckel 2560); 1:1 zeigt die volle
   Auflösung.
7. Abgelehnte Bilder werden in der Lupe nicht abgedunkelt (H2c).

**Vorab laden und vorab entwickeln** (Prefetch):
- Fenster = {aktuell, nächster, voriger}. Reihenfolge der Decodes: aktuell, dann der Nachbar in
  `direction` (Start: weiter), dann der andere. Ein Decode zugleich auf `lumen-loupe-open`
  (`TaskCx::max_threads` = alle Kerne, wie der Editor); ein Bild, das das Fenster verlässt, wird
  abgebrochen (`cancel()`).
- Nach `Editable` eines Nachbarn: Quelle hochladen, in eine eigene Ausgabetextur entwickeln (Regeln
  unter „GPU und Hintergrundarbeit“), **danach die GPU-Quelle des Nachbarn freigeben**; behalten werden
  Ausgabetextur (RGBA8, Proxy-Ausgabegröße, Z6III ≈ 17,5 MB) und der CPU-Proxy. Beim Blättern wird die
  Ausgabetextur getauscht; die GPU-Quelle des neuen aktuellen Bildes wird erst hochgeladen, wenn sie
  gebraucht wird (neuer Edit-Stand, Zoom nutzt ohnehin den vollen Decode).
- **Rauschmodell** (N5 Plan-Ruling 3: das Proxy-Modell liegt auf texturreichen Bildern etwa doppelt so
  hoch wie das aus dem vollen Decode und wird von diesem ersetzt). Entscheidung des Spec-Autors:
  - Nachbarn werden zuerst nach `Editable` mit dem Proxy-Modell entwickelt (schnell sichtbar).
  - Nach `Full` schätzt `lumen-prepare` sigma auf dem vollen Decode (~100 ms CPU, N5) für **jedes**
    der drei Bilder, auch für den Nachbarn gegen die Blätterrichtung, **bevor** dieser `Full`
    verwirft (gemerkt wird nur der Skalar). `Full` liegt dafür kurz zusätzlich im Speicher (Budget).
  - Nur wenn der Edit-State Entrauschen nutzt (`noiseReduction > 0` oder `noiseReductionColor > 0`),
    wird das Bild danach mit dem vollen Modell **neu entwickelt**; ohne Entrauschen bleibt es beim
    ersten Render.
  - Blättert man auf ein Bild, dessen Endrender noch fehlt, erscheint der Proxy-Modell-Render und wird
    ersetzt, sobald der Endrender fertig ist (wie im Editor nach N5). Der Test „Blätter-Frame ohne
    Develop-Aufruf“ gilt für Bilder, deren Endrender fertig ist; beim 2-s-Takt ist das der Normalfall.
- `Full` (voller Decode, ~146 MB bei 24 MP RGB16) bleibt für das aktuelle Bild und den Nachbarn in
  `direction`; der andere Nachbar verwirft `Full` nach der sigma-Schätzung. Edit-Stand eines vorab
  entwickelten Bildes ändert sich (Batch, Meta ändert nichts am Bild) → Ausgabetextur verwerfen, neu
  entwickeln.
- Grafikfehler `OutOfMemory` → Vorab-Entwickeln aus (nur noch aktuelles Bild), Banner nicht nötig,
  Diagnosezähler.
- Lupe schließen: alle Decodes abbrechen, alle Lupen-Texturen und `Full`-Puffer freigeben.

**Speicherbudget** (Z6III, 24 MP; Entscheidung des Spec-Autors, Messung in `LUMEN_DIAG=loupe`):

| Posten | Größe |
|---|---|
| `Full` aktuell + Nachbar in Richtung | 2 × 146 MB |
| `Full` des dritten Bildes, nur während seiner sigma-Schätzung | + 146 MB kurzzeitig |
| CPU-Proxy × 3 (2560 × 1707 × RGB16) | 3 × ≈ 26 MB |
| laufender Decode: LibRaw-Arbeitsspeicher + `read_all`-Dateikopie | ≈ 250 MB + Dateigröße (25–60 MB), ein Decode zugleich |
| ruhende Editor-Sitzung (N6: bleibt in der Bibliothek geladen) | CPU-Proxy + ggf. `Full` der Sitzung; ihre **GPU-Mittel** (Quelle, N5-Caches, Masken-Wirkung) gibt N7 beim Öffnen der Lupe frei und baut sie beim Zurückwechseln aus dem CPU-Proxy neu auf (ein Develop) |
| GPU: eine Lupen-Quelle + N5-Proxy-Caches + 3 Ausgabetexturen | wie N5-Proxy-Spitze + 3 × ≈ 17,5 MB |
| GPU im Zoom | siehe 1:1-Zoom (Proxy-Caches der Lupe werden dort freigegeben) |

CPU-Spitze damit ≈ 850 MB inkl. Editor-Sitzung. `ThumbRenderer` und Hash-Job pausieren, solange die
Lupe dekodiert (N6-Regel „Vordergrund-Decode hat Vorrang“ gilt auch für Lupen-Decodes), deshalb
kommen ihre Decodes nicht dazu.

**GPU und Hintergrundarbeit** (Entscheidung des Spec-Autors, passend zu N6 A18):
- Die Lupe ist **interaktiv**: sie rendert mit dem einen `Developer` auf dem UI-Thread, nicht über den
  `GpuScheduler`. Jedes Blättern, Zoomen, Verschieben und jede Meta-Taste sendet
  `AppEvent::Interaction`; damit pausieren `ThumbRenderer` und andere Hintergrund-Submits 250 ms
  (N6-Regel).
- **Vorab-Entwickeln** ist Arbeit auf Vorrat und darf das Blättern nicht stören: höchstens ein
  Nachbar-Render in Arbeit, nur in Frames ohne eigenen Render. Renders mit vorhergesagter GPU-Zeit
  > 8 ms (praktisch: mit Entrauschen, N5 `denoise_proxy_ms` ≈ 114 ms, oder mit Masken-Wirkungs-Pass
  bei Cache-Fehlschlag) starten erst nach **250 ms ohne Eingabe** (gleiche Ruhe-Regel wie der
  Scheduler). Blättert man, während ein solcher Render läuft, wartet der Blätter-Frame höchstens auf
  dessen Ende (einmalig bis ≈ 120 ms auf testbox); gemessen als `prefetch_render_denoise_ms`
  (Bericht).

**Fokus beim Schließen** (`Library.tsx:312-324`): auf das **zuletzt gezeigte** Bild, nicht das
Startbild. Raster: `image-tile-<id>` (wird auch Roving-aktiv); Liste: `image-row-<id>`, wenn per Enter
geöffnet, sonst `image-loupe-<id>`. Liegt das Bild außerhalb des sichtbaren Raster-Bereichs, scrollt
N6 es in den Blick.

**Layout** (Vollbild über der Bibliothek, kein Hintergrundklick schließt):

```
┌───────────────────────────────────────────────────────────────────────────┐
│ DSC_0042.NEF  [Vorschau veraltet]              12 / 87   [1:1]  [✕]      │  Kopfzeile
├───────────────────────────────────────────────────────────────────────────┤
│                                                                           │
│  [‹]                     entwickeltes Bild, eingepasst                [›] │
│                                                                           │
│        Hinweis im Zoom: „1:1 – mit Bearbeitung“ / „Original wird …“       │
├───────────────────────────────────────────────────────────────────────────┤
│ ☆☆☆☆☆ [⌫]   [Ausgewählt] [Abgelehnt] [Keine]   [Label ▾]   [Im Editor öffnen] │
│ [x] Nach Bewertung automatisch weiter                                      │  Leiste „Bild bewerten“
└───────────────────────────────────────────────────────────────────────────┘
```

Titel: unsichtbar „Lupe: “ + Dateiname (AccessKit-Name des Dialogs, `loupe-title`). Hintergrund dunkel
neutral (Theme), keine Kachelränder.

### 1:1-Zoom

**Ein/aus**: `Z` (Einzeltaste, nur in der Lupe), Knopf `loupe-zoom-toggle` („1:1“, `aria-pressed` →
AccessKit `Toggled`, Titel „Zoom 1:1 (Z)“, ohne irgendein Bild aus mit „Keine Vorschau zum Zoomen“),
Klick (ohne Ziehen) auf das eingepasste Bild → Anker am Klickpunkt (`anchor_from_point`), Taste und
Knopf → `CENTER_ANCHOR`. Zurück: Klick ohne Ziehen (< 4 px, |dx|+|dy|), `Z`, Knopf, Esc (nur Zoom),
Blättern (setzt zurück). Ansage „Zoom 1:1“ / „Eingepasst“ nur bei echtem Wechsel.

**Maßstab**: ein Pixel des entwickelten Ausgabebildes (nach Crop und Drehung, `crop_output_size` der
**vollen** Quelle) = ein **physisches** Bildschirmpixel (Manuel O2 = a). Bei Skalierung 150 % ist das
Bild also kleiner als „1:1 in Punkten“ (wie Lightroom); auf 200-%-Schirmen wirkt es klein, dafür ist
kein Pixel interpoliert. Folgen: Fläche, Anker (`scroll_for_anchor`/`anchor_for_scroll`) und
Kachelplan rechnen in physischen Pixeln (`pixels_per_point`), Tests laufen bei `pixels_per_point`
1,0/1,25/1,5/2,0. Das Web (CSS-Pixel) weicht hier bewusst ab.

**Echtes 1:1 beim Zeichnen** (Entscheidung des Spec-Autors): Die Kachel-Textur wird mit
`TextureOptions::NEAREST` gezeichnet, ihre Größe in Punkten = Pixel / `pixels_per_point`, und die
linke obere Ecke wird auf das physische Pixelraster gerundet (`round(x · ppp) / ppp`, ebenso die
Verschiebung beim Ziehen). Sonst würde egui bei gebrochenen Skalierungen (125 %, 150 %) linear
interpolieren und das Bild wäre nicht wirklich 1:1. kittest prüft Größe und Ausrichtung des
Zeichenrechtecks.

**Verschieben**: Ziehen mit der linken Taste (Zeiger fangen, ab 4 px gilt es als Ziehen), keine
Scrollbalken; Tastatur: Pfeile blättern auch im Zoom (Web), deshalb verschiebt die Tastatur nicht
(Web hat keine Verschiebe-Tasten). Die Verschiebung ist die Web-Scrollposition: `scroll_for_anchor`
bzw. `anchor_for_scroll` aus `lumen_core::library::zoom` mit `total` = volle Ausgabegröße in
physischen Pixeln und `view` = Bildfläche; nach dem Ziehen wird der Anker neu berechnet, bei
Größenänderung der Fläche bleibt der Anker.

**Ablauf beim Einschalten**:
1. Ist `Full` des Bildes da (und bei Entrauschen die sigma-Schätzung auf `Full` fertig) →
   Kachelauftrag (unten). Fehlt nur sigma, wartet der Auftrag darauf (~100 ms); das zählt zur
   Messgröße `zoom_first_ms`, nicht zu `zoom_tile_*`.
2. Sonst: sofort das live entwickelte Proxy-Bild bzw. Cache-Bild **auf 1:1 hochskaliert** (unscharf)
   mit `loupe-zoom-loading` (Status-Region) „Original wird dekodiert …“; der Decode läuft mit höchster
   Priorität; danach Kachelauftrag. Decode schlägt fehl → bleibt hochskaliert, Hinweis
   `loupe-zoom-hint` „Original nicht verfügbar – 1:1 der Vorschau“. Datei fehlt → „Datei fehlt – 1:1
   der Vorschau“.
3. Kachel steht → Hinweis `loupe-zoom-hint` „1:1 – mit Bearbeitung“ (Desktop-Text; im Web zeigte der
   Zoom das unbearbeitete Original, Desktop zeigt die Entwicklung samt Zuschnitt).

**Kachelplan** (`editor::view_window::zoom_tile_plan`, rein):
- Sichtbarer Bereich V (Ausgabepixel) aus Verschiebung + Fläche.
- Render-Bereich R = V um 25 % der Flächenbreite/-höhe je Seite erweitert, auf das Ausgabebild
  geklemmt. **Deckel** für die Fläche von R: **12 MP ohne Entrauschen, 6 MP mit Entrauschen**
  (Entscheidung des Spec-Autors; bei ≈ 58 MB/MP N5-Puffersatz ≈ 350 MB zusätzlich statt ≈ 700 MB);
  reicht der Deckel nicht, wird die Erweiterung kleiner, nie V. Ziel-Textur = Größe von R.
- Quellkachel: die vier Kanten von R in je 32 Punkten über die inverse Geometrie (UV-Matrix, Linse
  **und TCA**: die R- und B-Abfragen sind um den TCA-Faktor skaliert, beide Kanäle werden mit
  abgebildet; aus `lumen_core::transform`/`lens`, dieselben Funktionen wie die CPU-Referenz der Shader)
  in Quellpixel abbilden, Begrenzungsrechteck + 64 Texel Rand + 1 Texel bilinearer Fußabdruck + 1
  Texel Sicherheit, auf die Quelle geklemmt.
- **Grafikspeicher im Zoom**: Beim Einschalten gibt die Lupe ihre Proxy-GPU-Quelle und die
  N5-Proxy-Caches des aktuellen Bildes frei (die Ausgabetexturen der drei Bilder bleiben). Beim
  Verlassen des Zooms werden sie aus dem CPU-Proxy neu aufgebaut (ein Develop, gleiche Kosten wie
  `prefetch_render_ms`); bis dahin steht die vorhandene Ausgabetextur. GPU-Spitze im Zoom = eine
  Kachel samt Vorpass-Puffern + Masken-Wirkung der Kachel + 3 Ausgabetexturen. Der OOM-Rückfall
  („Kachel halb so groß“) darf auf testbox **nicht** der Normalfall sein: Plan-Task 1 misst die
  Spitze; greift der Rückfall dort beim Gate-Set, kommt Manuel dran.
- `lumen-prepare` schneidet die Kachel aus `Full` (RGB16 → Upload-Format wie N2
  `uploadRgb16Texture`), UI-Thread lädt hoch und rendert mit `ViewWindow`.
- Verschieben innerhalb R: nur der UV-Ausschnitt beim Zeichnen ändert sich, kein Develop. Verlässt V
  den Bereich R (auch teilweise), wird ein neuer Plan um V gerechnet; bis er fertig ist, liegt unter
  der alten Kachel das hochskalierte Proxy-Bild, damit nie Leerfläche erscheint. Neuere Aufträge
  ersetzen wartende (nur der neueste zählt).
- Mehrere Zielgrößenwechsel (Fenster ziehen) → Kachel neu, Anker bleibt.

**Zoom und Vorab-Laden**: im Zoom werden die Nachbarn weiter vorbereitet (nur Proxy-Ebene).

### Editor: Zoom ab 100 % (Manuel O4 = a)

Der native 1:1-Zoom gibt es nur in der Lupe. Der Editor behält Zoom/Schwenk aus N3 (vergrößerte
Proxy-Pixel, reine Anzeige, kein Render), kennzeichnet es aber:
- **Maß** `full_scale` = physische Bildschirmpixel je Pixel der **vollen** Ausgabe (nach Crop/Drehung,
  gleiche Größe wie der Lupen-Maßstab, O2 = a), aus Zoom, eingepasster Größe und `pixels_per_point`
  (reine Funktion `editor::view::full_scale`, getestet).
- **„Vorschau“**: Ist `full_scale ≥ 1,0` und die Proxy-Quelle kleiner als die volle Quelle, zeigt die
  Zoom-Anzeige der Werkzeugleiste neben der Prozentzahl (N3-Bedeutung unverändert) das Abzeichen
  `editor-zoom-preview` „Vorschau“ (Titel „Ab 100 % zeigt der Editor eine vergrößerte Vorschau. Echte
  1:1-Ansicht: In der Lupe 1:1 prüfen.“). Ist die Quelle nicht größer als der Proxy (kleines JPEG),
  sind die Pixel echt, kein Abzeichen. Der AccessKit-Name der Zoom-Anzeige bekommt „, Vorschau“.
- **„In der Lupe 1:1 prüfen“**: Befehl `builtin.view.loupe_1to1`, Knopf `editor-loupe-1to1` neben dem
  Abzeichen (sichtbar ab `full_scale ≥ 1,0`), Menü „Ansicht → In der Lupe 1:1 prüfen“ (immer, mit Bild
  im Katalog). Ablauf: Autosave flushen, Lupe am selben Bild öffnen (Liste = `display_ids` der
  Bibliothek, wenn das Bild darin ist, sonst nur dieses Bild), sofort 1:1 mit dem Anker = Mitte des im
  Editor sichtbaren Ausschnitts (in Ausgabe-UV umgerechnet). Schließen der Lupe (Esc, `loupe-close`)
  kehrt in den Editor zurück, wenn sie von dort geöffnet wurde (Entscheidung des Spec-Autors).
  Lose Dateien ohne Katalog-Eintrag: Befehl aus, Titel „Nur für Bilder im Katalog“; Bild fehlt/offline:
  aus wie `loupe-edit`.
- Kein Editor-Frame wird teurer (nur Anzeige + eine Zahl); die Editor-Gates bleiben unberührt.

### Vergleich

Port `library/CompareView.tsx`:
- Öffnen: `C` (Raster/Liste, siehe Tasten) oder Knopf `compare-open` in der Auswahlleiste („Vergleichen“,
  Titel „Die zwei ausgewählten Bilder vergleichen (C)“ bzw. „Genau zwei Bilder auswählen“, aus ohne
  `pair`). Reihenfolge = Anzeige-Reihenfolge.
- Dialog `compare` (Karte `compare-dialog`, Titel `compare-title` „Vergleich“), kein Schließen per
  Hintergrund, `compare-close` (Name „Vergleich schließen“), Esc schließt, Fokus zurück auf den Auslöser.
- Zwei Spalten nebeneinander; ist die Fläche schmaler als 640 logische Punkte, zwei Zeilen (genau der
  Web-`sm`-Umbruch nach Breite, nicht nach Seitenverhältnis).
- Je Bild `compare-<id>` (Gruppe, Name = Dateiname) mit Bild `compare-<id>-image` bzw.
  `compare-<id>-placeholder`, `compare-<id>-stale`, Sterne `compare-<id>-star-1..5` (ohne
  Löschen-Knopf), Markierung `compare-<id>-pick`/`-reject` (ohne „Keine“), Label `compare-<id>-label`
  (+ `-label-menu`, `-label-<farbe>`, `-label-none`), `compare-<id>-edit` „Bearbeiten“ (öffnet Editor,
  schließt den Vergleich).
- Bildquelle wie die Lupe (A3, Sofortbild, dann live entwickelt in Proxy-Ausgabegröße, egui skaliert
  in die Spalte; gleiches Klemmen und Speicherbudget, nur zwei Bilder ohne Nachbarn);
  kein Zoom, keine Einzeltasten; die Ansage-Region liegt im Dialog.

### Schärfe-Overlay (Nachtrag 2026-12-14, Manuel)

**Warum**: Die Lupe dient vor allem zum Aussortieren nach Schärfe (Manuel 2026-12-12). Ob ein Bild
wirklich scharf ist, sieht man in der eingepassten Ansicht kaum, und 1:1 an jeder Stelle zu prüfen
ist langsam. Das Overlay zeigt auf einen Blick, **wo** das Bild scharf ist. Manuel hat am 2026-12-14
entschieden (Option C): Overlay in N7; ein Schärfewert je Bild (Sortieren, Filtern, schärfstes Bild
einer Serie) folgt als eigener Schritt nach N7. Beide Darstellungen, umschaltbar (Manuel 2026-12-14).

**Zwei Darstellungen aus einer Messung**:
- **Kanten** (Peaking): scharfe Kanten leuchten grün, alles andere bleibt unverändert. Zum Prüfen,
  ob genau das Auge, die Schrift, das Blatt scharf ist.
- **Heatmap**: halbtransparente Farbfläche in Blöcken, Farbskala von „unscharf“ bis „scharf“. Zum
  schnellen Erkennen der Schärfeebene und von Verwacklung (alles gleich schwach).
- Beide stammen aus **einer** Kantenmessung je Bild; die zweite Darstellung kostet fast nichts extra.

**Bedienung**:
- Taste `S` (Einzeltaste, Scope `Loupe` und neuer Scope `Compare`) schaltet reihum: Aus → Kanten → Heatmap → Aus.
  Knopf `loupe-sharpness` in der Kopfzeile der Lupe bzw. `compare-sharpness` im Vergleich, gleiche
  Wirkung; Name „Schärfe: Aus|Kanten|Heatmap“, Titel „Schärfe-Anzeige umschalten (S)“. Menü „Ansicht →
  Schärfe-Anzeige“ mit drei Radio-Einträgen (Befehl `builtin.loupe.sharpness_cycle` bzw.
  `builtin.loupe.sharpness_set_{off|edges|heatmap}`).
- `S` im Vergleich ist eine Desktop-Ausnahme von „Vergleich ohne Einzeltasten“ (Entscheidung des
  Spec-Autors: Schärfe vergleichen ist der Hauptzweck des Vergleichs). Umsetzung: `BINDINGS` bekommt
  den Scope `Compare` mit genau dieser einen Zeile; Tastenregel 4 wird „`Overlay::Compare` → nur
  Bindungen mit Scope `Compare`“, der Test „Vergleich nichts“ wird „Vergleich nur `S`“; Hilfe-Dialog
  zeigt sie unter „Vergleich“. `EdKey` bekommt `S`. Es gelten dieselben Sperrregeln
  wie für alle Einzeltasten (`shortcut_gate`, Einstellung „Einzeltasten“).
- Ansage über `library-announce`: „Schärfe: Kanten“ / „Schärfe: Heatmap“ / „Schärfe aus“.
- **Ein** Zustand für Lupe und Vergleich. Er bleibt beim Blättern, beim Zoomen und beim Wechsel
  Lupe ↔ Vergleich an (Manuel 2026-12-14: beim Aussortieren einer Serie braucht man ihn auf jedem
  Bild). Nach Neustart der App ist er aus; er wird nicht in `settings.toml` gespeichert.
- Im Vergleich gilt das Overlay für beide Bilder, mit derselben Farbskala, damit man nebeneinander
  sieht, welches schärfer ist.
- Heatmap an → kleine Legende `loupe-sharpness-legend` (bzw. `compare-sharpness-legend`) unten rechts
  in der Bildfläche: Farbverlauf mit „unscharf“ … „scharf“, plus graues Feld „keine Struktur“.

```
┌───────────────────────────────────────────────────────────────────────────┐
│ DSC_0042.NEF                    12 / 87   [S Schärfe: Kanten] [1:1] [✕]  │
├───────────────────────────────────────────────────────────────────────────┤
│                                                                           │
│  [‹]        Bild, scharfe Kanten leuchten grün                       [›] │
│                                                   ┌──────────────────┐   │
│                                                   │unscharf ▒▒▓▓██ scharf│ (nur Heatmap)
│                                                   └──────────────────┘   │
├───────────────────────────────────────────────────────────────────────────┤
│ ☆☆☆☆☆ …                                                                    │
└───────────────────────────────────────────────────────────────────────────┘
```

**Was gemessen wird** (Manuel 2026-12-14):
- Das **unbearbeitete** Bild aus dem vollen Decode (`Full`), nicht das entwickelte. Sonst würde ein
  Schärfen- oder Klarheits-Regler Unschärfe verdecken bzw. Rauschen als Kanten zeigen. Gemessen wird
  **lineares** Y (BT.709 auf linearem RGB), dieselbe Größe, für die `NoiseModel.sigma` gilt; die
  Helligkeitsklasse kommt wie in `estimate_noise` über `class_of(y_lin)`.
- Nie aus eingebetteten Vorschauen, dem Cache-Bild oder dem Proxy: deren Kanten sagen über die
  Schärfe des Originals nichts Verlässliches. Solange `Full` fehlt, zeigt die Lupe **kein** Overlay,
  sondern den Hinweis `loupe-sharpness-status` „Schärfe wird gemessen …“ (Status-Region). Kein
  falsches Overlay, auch nicht kurz.
- Kann das Original nicht dekodiert werden oder fehlt die Datei: Hinweis „Schärfe nicht messbar –
  Original nicht verfügbar“; Knopf bleibt bedienbar (Zustand gilt für die nächsten Bilder).

**Messverfahren** (Entscheidung des Spec-Autors; Kalibrierwerte legt Plan-Task 1 fest):
- **Ort**: CPU auf eigenem Thread `lumen-loupe-sharp` (Nachtrag N7-Plan; ursprünglich „in `lumen-prepare`“), direkt nach der sigma-Schätzung auf `Full` (gleicher Zeitpunkt,
  gleicher Speicher; der dritte Nachbar misst, **bevor** er `Full` verwirft, wie bei sigma). Neue reine
  Funktion `lumen_gpu::sharpness::measure(img: &Rgb16Image, noise: &NoiseModel) -> SharpnessMap`
  (neben `denoise::estimate_noise`, ohne GPU), parallel über Bildstreifen.
- **Kantenstärke** je Pixel: Sobel-Gradientenbetrag auf linearem Y in voller Auflösung (gleiche
  Einheit wie sigma, sonst läge die Schwelle je nach Helligkeit um bis zu Faktor ~25 daneben).
- **Schwelle** aus dem vollen Rauschmodell des Bildes (N5), je Helligkeitsklasse:
  `T(Y) = K_EDGE · sigma_Y(Klasse(Y)) · SOBEL_NOISE_GAIN`. `SOBEL_NOISE_GAIN` = Verstärkung von
  weißem Rauschen durch den Sobel-Operator (analytisch, im Test geprüft); `K_EDGE` legt Task 1 am
  Korpus fest (Startwert 4). Kein Regler (Manuel: automatisch). Damit leuchtet bei ISO 12 800 nicht
  das Rauschen.
- **Untergrenze**: `estimate_noise` liefert sigma = 0 für Klassen ohne genug Proben. Deshalb gilt
  `sigma_eff = max(sigma_Y(Klasse), SIGMA_FLOOR)`, `SIGMA_FLOOR` aus Task 1 (Startwert = 1 Stufe
  8-bit-Quantisierung, linearisiert an der Klassenmitte). Sonst wäre T = 0 und das ganze Bild grün.
- **Alle Formate**: Das Overlay gilt auch für JPEG/PNG/TIFF in der Lupe. Das Rauschmodell wird dort
  genauso auf dem vollen Decode geschätzt (es erfasst Kompressionsrauschen); die Untergrenze schützt
  saubere Bilder. Korpus-Test je Format (Entscheidung des Spec-Autors).
- **Kanten-Maske** (Peaking): Pixel mit Gradient > T. Gespeichert verkleinert auf die
  **Proxy-Quellgröße** (lange Kante wie der Proxy, ≤ 2560) per **Max-Pooling**, damit keine feine
  Kante beim Verkleinern verschwindet: `R8Unorm`, Wert = `min(1, max(Gradient/T) − 1)` im Block
  (0 = keine Kante), Z6III ≈ 4,4 MB.
- **Heatmap**: Blöcke von 64 × 64 Quellpixeln. Je Block Wert = 90. Perzentil des Gradienten der
  Pixel über T, geteilt durch T (Kantenschärfe relativ zum Rauschen). Blöcke mit weniger als
  `MIN_EDGE_FRACTION` (Task 1, Start 2 %) Pixeln über T = **„keine Struktur“** (grau, nicht „unscharf“:
  Himmel und glatte Wände sind nicht unscharf, sie haben nur nichts zu messen). Z6III 95 × 63 Blöcke,
  `R16Float`. Die Farbskala ist **absolut** (feste Abbildung, logarithmisch, Grenzen aus Task 1), nicht
  je Bild normiert, damit zwei Bilder im Vergleich und beim Blättern vergleichbar sind.
- Ergebnis `SharpnessMap { edges: R8-Puffer, edges_size, heat: Vec<f16>, heat_grid, block_px }`
  in Quellkoordinaten (vor Crop/Drehung/Linse), gehalten wie der CPU-Proxy je Bild im Lupen-Fenster
  (aktuell + zwei Nachbarn) und im Vergleich (zwei Bilder).

**Zeichnen** (Entscheidung des Spec-Autors):
- Eigener kleiner GPU-Pass `sharpness-overlay` (`shaders/sharpness_overlay.wgsl`) **nach** dem
  Develop, in eine eigene RGBA8-Textur in Ausgabegröße, die egui über dem Bild zeichnet. `develop.wgsl`
  bleibt unverändert; die Editor-Gates sind nicht berührt.
- Der Pass rechnet Ausgabepixel → Quell-UV mit derselben Geometrie wie Develop (Bindung 5 `Geo`:
  UV-Matrix, Linse; TCA nicht, gemessen wird Y). Dafür wandert die Linsen-Abbildung aus
  `develop.wgsl` (ab „`let dc = v_uv - 0.5`“) als Funktion nach `shared.wgsl`; Develop ruft sie auf.
  Bedingung: Goldens bytegleich, `shader-stats.sh` je Variante ≤ Stand `main` (nach N8) + 0 Befehle
  (reine Verschiebung).
- **Hinweis Kachelpfad**: N8 hat die Quellausschnitt-Naht schon gebaut (`RenderRef { src_size, window,
  out_size, out_tile }`, `Geo::for_ref`, `Geo` 96 B). Wo diese Spec `ViewWindow` oder `Geo` 112 B
  nennt, gilt für N7 die N8-Naht; der 1:1-Zoom und das Overlay nutzen sie.
- Kanten: Grün `#33FF66`, Deckkraft = Maskenwert, mit 1 px dunklem Saum (für helle Flächen).
  Heatmap: Farbskala „cividis“ (farbfehlsichtig lesbar), 45 % Deckkraft, bilinear zwischen
  Blockmitten; „keine Struktur“ = neutrales Grau 25 %.
- Das Overlay entsteht nur bei Bedarf: Umschalten, Bildwechsel, Größenänderung der Ausgabe,
  Geometrie-Änderung (Batch). Blättern zu einem vorbereiteten Bild mit eingeschaltetem Overlay =
  Texturtausch + **höchstens** ein Overlay-Pass (keiner, wenn das Overlay schon beim Vorab-Entwickeln
  entstand; Nachtrag Task 7c), **kein** Develop. Nachbarn bekommen ihr Overlay beim
  Vorab-Entwickeln mit, sobald ihre Messung fertig ist (nur bei eingeschaltetem Overlay).
- **1:1-Zoom**: Kanten in voller Auflösung, nicht aus der verkleinerten Maske. `lumen-prepare` misst
  beim Kachelschnitt den Kachel-Quellausschnitt (+ 1 Pixel Rand für Sobel) mit derselben Schwelle
  T aus der Bild-Messung und liefert eine R8-Maske in Kachel-Quellgröße mit; der Overlay-Pass nutzt
  sie mit dem N8-Fenster (`RenderRef`, `Geo` 96 B mit `src_win`, WGSL `win_uv()`; N7 baut kein
  eigenes `ViewWindow`, siehe Hinweis unten). Heatmap im Zoom: dieselben Blöcke, nur größer gezeichnet. Bis die
  Kachel-Maske da ist, gilt die verkleinerte Maske (hochskaliert), nie keine.

**Leistung** (Vorschläge, Task 1 legt fest; Regeln wie übrige N7-Messpunkte):
- `sharpness_ms` und `sharpness_overlay_ms` sind **harte** Gates in `lumen-bench --gate` (gleiche
  Regeln wie die übrigen N7-Gates, Teil von `ci.sh` und `bench5.sh`); `sharpness_tile_ms` steckt in
  `zoom_tile_ms` und wird zusätzlich berichtet.
- `sharpness_ms`: `measure` auf Z6III `Full` (24 MP), CPU, testbox < 150 ms, Reference < 80 ms.
  Läuft im Hintergrund nach sigma und verzögert weder Sofortbild noch Live-Bild.
- `sharpness_tile_ms`: Kachel-Maske (R ≈ 3840 × 2160 Quelle) < 30 ms testbox; zählt zu `zoom_tile_ms`.
- `sharpness_overlay_ms`: Overlay-Pass in Ausgabegröße, GPU < 1,5 ms testbox (Bericht in
  `LUMEN_DIAG=loupe`, Gate in `lumen-bench --gate`).
- Speicher: + ≈ 4,5 MB je Bild im Fenster (CPU), + eine RGBA8-Overlay-Textur in Ausgabegröße
  (≈ 17,5 MB) nur bei eingeschaltetem Overlay.

**Tests** (zusätzlich zur Teststrategie):
- `sharpness::measure` mit synthetischen Bildern: harte Stufenkante → Maske an der Kante, dieselbe
  Kante gaußgefiltert (sigma 3 px) → keine Maske, Heatmap-Wert deutlich kleiner; reines Rauschen mit
  bekanntem sigma (ISO-12 800-Niveau aus dem Korpus-Modell) → Anteil Maskenpixel < 0,1 %; Fläche
  ohne Struktur → Block „keine Struktur“; Max-Pooling verliert keine 1-px-Kante.
- Rauschmodell mit sigma = 0 in allen Klassen (sauberes synthetisches Bild mit leichtem Verlauf) →
  Untergrenze greift, kein Vollflächen-Grün; JPEG aus dem Korpus → Maske nur an Kanten.
- `SOBEL_NOISE_GAIN` gegen gemessenes Rauschen eines synthetischen Rauschbildes (± 2 %).
- Korpus (`LUMEN_REQUIRE_FIXTURES`): je Datei läuft `measure`, Anzahl geprüfter Dateien exakt; ein
  bekannt unscharfes und ein scharfes Korpusbild (Task 1 wählt sie aus) ergeben eine Heatmap-Mitte in
  der erwarteten Reihenfolge.
- GPU: Overlay-Pass gegen eine CPU-Referenz der Abbildung (Crop, Winkel, Linse D7100-Profil):
  Maskenkanten liegen höchstens 1 Ausgabepixel neben der Referenz. `develop`-Goldens bytegleich nach
  dem Verschieben der Linsenfunktion.
- kittest: `S` schaltet Aus → Kanten → Heatmap → Aus, Knopfname und Ansage stimmen; Zustand bleibt
  beim Blättern und Lupe ↔ Vergleich; nach neuem `LumenApp` aus; vor `Full` kein Overlay, Hinweis
  sichtbar; Datei fehlt → Hinweis „nicht messbar“; Blätter-Frame zu vorbereitetem Bild mit Overlay an:
  kein Develop-Aufruf; Legende nur bei Heatmap; `S` im Preset-Namensfeld löst nichts aus.

**Nicht-Ziele des Overlays**: Schärfewert je Bild, Sortieren/Filtern nach Schärfe, schärfstes Bild
einer Serie (eigener Schritt nach N7, braucht Katalog-Migration); Overlay im Editor; einstellbare
Schwelle oder Farbe; Fokuspunkt aus den Kamera-Metadaten; KI-Unschärfeerkennung (Bewegungsunschärfe
vs. Fokus wird nicht unterschieden).

### Ansage-Region `library-announce`

- Genau eine Region (`role=status`, Live `Polite`, unsichtbar 1 × 1 px), Muster `ui/announce.rs` (N3).
  Liegt auf der Bibliotheksfläche, solange kein Dialog offen ist; während Lupe oder Vergleich offen
  sind, wird sie **im Dialog** gezeichnet (Web `Loupe.tsx:329`, `CompareView.tsx:104`), damit
  Screenreader sie im Modal-Kontext lesen. Test: zu jedem Zeitpunkt genau ein Knoten mit dieser ID.
- Gleicher Text zweimal hintereinander muss erneut angesagt werden (Web: `<span key={n}>`). Umsetzung:
  bei gleichem Text abwechselnd ein angehängtes geschütztes Leerzeichen (U+00A0), das Screenreader nicht
  vorlesen (Spec-Autor).
- Texte (alle in `strings.rs`, `announce_patch`/`rating_text` aus `lumen_core::library::meta`):
  „Keine Sterne“/„1 Stern“/„n Sterne“, „Label Rot|Gelb|Grün|Blau|Lila“/„Label entfernt“, „Als
  ausgewählt markiert“/„Als abgelehnt markiert“/„Markierung entfernt“, Präfix „N Bilder: “ bei N > 1;
  „Änderung nicht gespeichert“; „<Datei>, Bild i von n“; „<Änderung> – weiter: <Datei>, Bild i von n“;
  „Bild nicht mehr in der Liste – jetzt: <Datei>, Bild i von n“; „Zoom 1:1“/„Eingepasst“; „Zum
  Vergleichen genau zwei Bilder auswählen“; Batch: „N von N angewendet“; Desktop-Zusätze (ohne
  Web-Vorbild): „Preset „X“ angewendet“ (Editor-Region `editor-announce`), „Preset „X“ importiert“.

### Hilfe-Dialog

`ui/help.rs` zeigt Abschnitte aus `library_help_rows()` und `shortcut_table()` (beide aus der einen
Tabelle `BINDINGS`, je Scope). In der Bibliothek steht „Bibliothek“ zuerst, im Editor zuletzt (Web
`ShortcutCheatsheet context="library"`). Die ersten 13 Zeilen exakt wie `LIBRARY_SHORTCUTS`
(`editor/ShortcutCheatsheet.tsx:24-40`):

| Tasten | Beschreibung |
|---|---|
| ← → ↑ ↓ | Im Raster bewegen (Liste: ↑ ↓) |
| Leertaste | Bild auswählen (Raster/Liste) |
| Enter | Lupe öffnen |
| ← / → | In der Lupe blättern |
| Z | Lupe: Zoom 1:1 ein/aus |
| 0 – 5 | Sterne setzen (0 = keine) |
| 6 / 7 / 8 / 9 | Label Rot / Gelb / Grün / Blau |
| P | Als ausgewählt markieren |
| X | Als abgelehnt markieren |
| U | Markierung entfernen |
| E | Im Editor öffnen |
| C | Zwei ausgewählte Bilder vergleichen |
| Esc | Zoom verlassen, sonst Lupe / Vergleich schließen |

Danach folgen die Desktop-Zeilen ohne Web-Vorbild (Entscheidung des Spec-Autors): „? oder F1 —
Tastenhilfe“ (das Web listet `?` nicht), die N6-Zeilen (`Strg+Umschalt+I`, `Strg+Umschalt+K`, `F5`,
`Strg+A` nach N6 O3 = b) und „Doppelklick — Lupe öffnen“.

Test: die 13 Web-Zeilen stehen wortgleich und in Web-Reihenfolge am Anfang des Abschnitts; jede
Bindung der Scopes `Library` und `Loupe` ist genau einer Hilfezeile zugeordnet (Web-Zeile oder
Desktop-Zeile aus einer festen, eingecheckten Ausnahmeliste). Im Editor kommt die Zeile `P` mit dem
Web-Text „Preset-Dialog ein/aus“ in die Editor-Tabelle (aus `BINDINGS`).

### Presets im Editor (Dialog)

Öffnen: Taste `P` im Editor (`RESERVED` → `BINDINGS`, Einzeltaste, braucht Bild, `Need::HasImage`),
Toolbar-Knopf `editor-presets` (Titel „Presets verwalten (P)“, N3 hatte ihn versteckt), Menü „Presets →
Presets verwalten …“. Erneutes `P` schließt (Web `togglePresetDialog`).

Dialog `preset-dialog`, Titel `preset-dialog-title` „Presets“, `preset-close` (Name „Schließen“):
- Laden aus dem Katalog-Thread; bis zur Antwort `preset-loading` „Lädt …“; Fehler → `preset-error`.
- Liste `preset-list`, Zeile `preset-item-<id>` mit Name, darunter „1 Maske“/„N Masken“, wenn Masken
  vorhanden; `data-loaded` = AccessKit-Zustand `selected` für das geladene Preset (`loaded_preset_id`
  der Editor-Sitzung, Reset bei Bildwechsel, Web `Editor.tsx:746`); leer: „Keine Presets gespeichert.“
- Je Zeile: `preset-apply-<id>` „Anwenden“, `preset-export-<id>` „YAML“, `preset-delete-<id>`
  „Löschen“ → Bestätigung „Endgültig löschen?“ mit `preset-delete-confirm-<id>` (Name „„X“ endgültig
  löschen“, bekommt den Fokus) und `preset-delete-cancel-<id>`. Nach dem Löschen geht der Fokus auf
  `preset-dialog-title` (wie Web). (`preset-delete-public-warning-*` erst N9.)
- **Anwenden-Panel** `apply-step-panel`: Titel „„X“ anwenden“, `step-checkboxes` mit `step-<key>` je
  Gruppe (Labels aus `edit-groups.json`, bei `crop` und `lens` Zusatz „(bildspezifisch)“), bei jedem
  Öffnen auf `default_enabled_groups()` zurückgesetzt; `apply-cancel` „Abbrechen“, `apply-confirm`
  „Anwenden“ (aus, wenn keine Gruppe angehakt). Esc schließt nur das Panel. Bestätigen →
  `apply_profile_groups(profile_state(body), groups)` (ein Undo-Schritt), `loaded_preset_id` setzen,
  Dialog schließen, Autosave wie jede Änderung.
- **Speichern**: `preset-save-name` (max. 80 Zeichen, Enter speichert; Fokus hier = `typing`, alle
  Einzeltasten gesperrt), `preset-save-confirm` „Speichern“. Body = aktueller Stand
  (`to_edit_state()`): Adjustments **mit expliziter PV**, Masken, Geometrie `{crop, straightenAngle,
  lensCorrection, lensProfileId, manualLensOverride}`. Leerer Name → „Name darf nicht leer sein.“;
  Name vergeben → „Ein Preset mit diesem Namen existiert bereits.“ Erfolg: Liste neu, Feld leeren, das
  neue Preset wird `loaded`.
- **Überschreiben**: `preset-update` „„X“ überschreiben“, nur sichtbar mit `loaded_preset_id`; ersetzt
  den Body durch den aktuellen Stand (Name bleibt). (`preset-update-private` erst N9.)
- **YAML-Import**: Knopf `preset-import-input` „YAML importieren …“ → `pick_profile`; Ablauf unter YAML.
  Im Editor-Dialog wird das importierte Preset danach `loaded` (Web `onLoadedPresetIdChange(created.id)`);
  beim Import aus der Bibliothek gibt es keine Editor-Sitzung, dort nur Ansage.
- Kein Bild offen → Dialog nicht erreichbar (Knopf versteckt, Befehl aus).

### Default-Presets anlegen (C3)

- Beim Öffnen des Katalogs (Katalog-Thread, vor der ersten Preset-Abfrage): ist
  `presets.defaults_version` kleiner als `default_presets().version`, in **einer** Transaktion jedes
  Default mit `version_added > defaults_version` anlegen, dessen `builtin_key` weder in `presets` noch
  in `preset_builtin_tombstones` steht. Namenskonflikt mit einem eigenen Preset → das Default bekommt
  den Namen „<Name> (Lumen)“; ist auch der vergeben, „<Name> (Lumen 2)“, „(Lumen 3)“ … der erste freie
  (Spec-Autor). Danach `defaults_version` setzen. Zeitpunkt: N6-Startablauf Schritt 7, nach der
  Migration, vor der ersten Preset-Abfrage.
- N7 liefert alle 20 mit `version_added = 1`; neuer Katalog → alle 20.
- Löschen eines Default-Presets schreibt einen Tombstone; Ändern (Überschreiben) behält `builtin_key`.
- Leistung: ≤ 50 ms (20 Inserts, eine Transaktion).

### Smart-Suggestion im Editor

Port `Editor.tsx:595-617, 930-948` und `EditorBanners.tsx:51-75`:
- Nach dem ersten fertigen Render eines geöffneten Bildes (jedes Öffnen, wie Web) liest `logic()` die
  **entwickelte** Ausgabe verkleinert zurück (vorhandener Readback-Weg wie Auto-Begradigen), und
  der Kurzläufer `lumen-suggest` (Nachtrag N7-Plan; ursprünglich `lumen-prepare`) rechnet daraus die Statistik (`SuggestionInput::from_stats`, Brennweite aus der
  Katalog-Spalte `focal_len` bzw. EXIF, `faceCount = 0`); `suggest_genre` → Genre oder nichts.
  Ergebnis nur, wenn die Generation noch gilt. Grund: das Web rechnet auf dem gerenderten Canvas
  (`Editor.tsx:595-599`, `analyze(c)` → `readDownscaled(canvas)`), also mit Tonwert und Edit; aus dem
  rohen Proxy verschöben sich `p500` und die Kanalmittel und damit die Vorschläge.
- Banner `preset-suggestion` „Sieht aus wie <Genre-Label> — Preset anwenden?“ mit
  `preset-suggestion-apply` „Anwenden“ und `preset-suggestion-dismiss` (Name „Vorschlag ausblenden“).
  Ausblenden gilt bis zum nächsten Bild.
- Anwenden: Preset per `builtin_key` des Genres (Portrait→`portrait`, Landschaft→`landscape`,
  Stadt→`city`, Natur→`nature`, Tiere→`animals`, Sport→`sport`), sonst per Name = Genre; nicht gefunden
  → Fehlerbanner „Vorgeschlagenes Preset „<Genre>" nicht gefunden — vermutlich umbenannt oder
  gelöscht.“ Sonst `apply_adjustments(preset.adjustments)` (**ohne** Gruppen und ohne Masken/Geometrie,
  wie Web), `loaded_preset_id` setzen.

### YAML

- **Export** (`preset-export-<id>`, Menü „Presets → Als YAML exportieren …“ für das geladene Preset):
  `serialize_profile_yaml(ProfileFile { name, adjustments, masks, geometry })` (N1, byte-gleich zu TS);
  Vorschlag Dateiname `export_file_name(name)` = `[^A-Za-z0-9_.-]+` → `_` (JS-`\w` ist ASCII), + `.yaml`;
  ist der Stamm ein Windows-Gerätename (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, ohne
  Groß/Klein), wird `_` vorangestellt. `save_profile` → `lumen-io` schreibt atomar (Temp-Datei im
  Zielordner, `fsync`, Umbenennen). Überschreiben bestätigt der System-Dialog.
- **Import** (`preset-import-input`, Menü „Presets → Profil importieren …“, auch in der Bibliothek
  aktiv): `pick_profile` → `lumen-io`: Größe > 262 144 Bytes → „Datei zu groß (max. 256 KB für ein
  Profil).“ (vor dem Lesen, per Metadaten); nicht UTF-8 → „Ungültige YAML-Datei.“; dann
  `parse_profile_yaml` (prüft auch Adjustments, Masken und Geometrie; Fehlertexte in der
  Web-Reihenfolge, N1 byte-gleich, z. B. „Profil-Datei hat ungültige Anpassungen: …“); dann
  `validate_preset_name` (Trim, 1..80); dann `create(origin='yaml')`. Name vergeben → „Ein Preset mit
  diesem Namen existiert bereits.“ Erfolg: Liste neu, Ansage „Preset „X“ importiert“.
- **Unbekannte Blöcke** auf oberster Ebene ignoriert der Parser (Plugin-Spec: „toleriert unbekannte
  Blöcke“); sie gehen beim Import in N7 verloren, weil der Katalog-Body sie noch nicht speichert
  (kommt mit `plugins:` und `body_version` 2). Kein Fehlertext dafür.
- Rundreise: Export → Import eines Defaults ergibt denselben Body (Test).

### Batch-Apply

Port `pages/BatchApplyModal.tsx` + `presets.py:366-486`:
- Knopf `batch-apply-open` „Preset anwenden (n)“ in der Auswahlleiste (aus ohne Auswahl), Menü
  „Bibliothek → Preset auf Auswahl anwenden …“, Befehl `builtin.presets.batch_apply`.
- Dialog `batch-apply-modal`, Titel „Preset auf 1 Bild anwenden“/„Preset auf N Bilder anwenden“.
  `batch-preset-select` (ComboBox, erster Eintrag „Preset wählen …“, Liste sortiert wie im
  Preset-Dialog); nach der Wahl `step-checkboxes` mit Defaults; `batch-apply-confirm` „Anwenden“ (aus
  bei laufendem Auftrag, ohne Preset, ohne Gruppe, ohne Bilder); Abbrechen per Esc/`batch-cancel`
  „Abbrechen“ (Desktop-ID); Fehler in `batch-error`.
- Ablauf: `Catalog::apply_batch` (E2). **Basis je Bild**: vorhandener Edit, auch `provisional = 1`
  (ohne PV → PV1, wie `ImageEditState._fill_process_version`), sonst `batch_base_without_edit(format,
  make, model, focal)` = PV2, `crop`/`lensCorrection` `None` wie Server (`presets.py:408-411`) **plus**
  Objektivprofil-Automatik bei RAW mit Profiltreffer (Abweichung vom Server, Entscheidung des
  Spec-Autors 8). Profil = `profile_state(body)` mit normalisierten Adjustments. Merge, Prüfen,
  Schreiben (inkl. `edit_hash`, `pending_writes`, siehe lumen-catalog).
- Erfolg: Dialog zu, `batch-toast` „N von N angewendet“, Ansage gleich; die **Auswahl wird geleert**
  (Web `setSelected(remaining)` = leer). N6 markiert die Vorschaubilder veraltet (`image-stale-{id}`)
  und erneuert sie über `ThumbRenderer`, sichtbare zuerst. Das dauert je Bild Sekunden (voller Decode
  mit einem OpenMP-Thread); 200 Bilder brauchen auf testbox mehrere Minuten, 1000 Bilder eine halbe
  Stunde und mehr. Das ist kein Gate; die Abnahme berichtet die Zeit. Offene Lupe/Vergleich gibt es
  während des Dialogs nicht.
- Fehler: nichts geschrieben, Dialog bleibt offen, `batch-error` mit Text (Fehlerbehandlung).
- Bilder mit `missing`: Edit wird trotzdem geschrieben (Katalog ist die Wahrheit); die Begleitdatei
  folgt der N6-Regel für fehlende Dateien (`pending_writes` bleibt bis Volume online).
- Bilder mit `sidecar_state` `newer`/`unreadable`: Edit kommt in den Katalog, die Begleitdatei wird
  nach N3/N6 nie überschrieben; `corrupt`: N3-Regel (`.bak`, dann neu). Batch fügt keine eigene Regel
  hinzu.
- **Editor-Sitzung und Revision** (Entscheidung des Spec-Autors): Die ruhende Editor-Sitzung merkt sich
  die Revision ihres Bildes. Beim Zurückwechseln in den Editor lädt sie den Katalogstand neu, wenn die
  Revision höher ist (Autosave wurde beim Wechsel in die Bibliothek schon geflusht; die Undo-Historie
  bekommt einen Schritt „Preset aus der Bibliothek“). Meldet ein Autosave trotzdem `EditConflict`
  (Rennen), übernimmt der Editor den Katalogstand und legt seinen eigenen Stand als einen Undo-Schritt
  davor ab: nichts geht verloren, Strg+Z holt ihn zurück. Banner: „Bearbeitung wurde in der Bibliothek
  geändert – neu geladen (Rückgängig stellt deine Version wieder her).“
- Größe: beliebig viele Bilder, eine Transaktion; ab 300 ms Laufzeit zeigt der Dialog einen
  Fortschrittsbalken `batch-progress` (Plugin-Spec-Schwelle), kein Abbrechen (Transaktion ist kurz,
  Ziel ≤ 1,5 s für 1000 Bilder; Dateischreiben und Vorschaubilder laufen danach).
- **Rückgängig der letzten Preset-Anwendung** (Manuel O3 = b):
  - `apply_batch` schreibt in derselben Transaktion den Rückgängig-Datensatz (`batch_undo` +
    `batch_undo_items`: vorheriger Stand je Bild bzw. „kein Edit“, Revision nach dem Batch) und ersetzt
    dabei einen älteren. Er liegt im Katalog und überlebt einen Neustart.
  - **Toast** `batch-toast` mit Knopf `batch-toast-undo` „Rückgängig“, 8 s sichtbar (bei Zeiger oder
    Fokus auf dem Toast angehalten). **Menü** „Bearbeiten → Preset-Anwendung rückgängig“
    (`builtin.presets.batch_undo`) **ohne Zeitgrenze** (WCAG 2.2.1), Titel „„<Preset>“ auf N Bilder
    rückgängig machen“; aus ohne gültigen Datensatz.
  - **Gültig bis zur nächsten Katalog-Änderung eines dieser Bilder**: Prüfung je Bild
    `edits.revision = new_revision` (jede Bearbeitung im Editor, ein weiterer Batch, eine übernommene
    fremde `.lumen` erhöht die Revision); ein entferntes Bild löscht den Datensatz (Kaskade).
    Bewertung/Label/Markierung zählen nicht, weil Rückgängig sie nicht berührt (Entscheidung des
    Spec-Autors zur Lesart von „Katalog-Änderung“). Ein ungültiger Datensatz wird beim nächsten
    Prüfen gelöscht, Menüeintrag aus.
  - **Ablauf**: eine Transaktion `BEGIN IMMEDIATE`; Revisionen prüfen, sonst nichts ändern und
    `batch-error`/Toast „Rückgängig nicht mehr möglich – mindestens ein Bild wurde inzwischen geändert.“;
    je Bild mit vorherigem Stand → `state_json`/`edit_hash`/`provisional` zurück, `revision + 1`,
    `pending_writes('sidecar')`; je Bild ohne vorherigen Stand → Zeile `edits` löschen (zurück zu „kein
    Edit“), offene `pending_writes('sidecar')` verwerfen, und die vom Batch geschriebene `.lumen` nur
    dann löschen, wenn ihre SHA-256 noch `new_sidecar_sha256` ist (Lumens eigene Datei; sonst bleibt sie);
    Datensatz löschen; `COMMIT`; danach `EditChanged` je Bild. Vorschaubilder: Bilder ohne Edit zurück
    auf die eingebettete Vorschau (N6 O5 = a), die anderen über `ThumbRenderer` erneuert.
  - Ansage und Toast „Preset-Anwendung rückgängig gemacht (N Bilder)“. Kein Wiederherstellen. Die
    ruhende Editor-Sitzung lädt wie nach einem Batch neu (Revision bzw. Zeile weg).

## Tastenbelegung (neu in N7)

Änderungen gegenüber der N6-Tabelle (alles in `BINDINGS`, N6-Befehls-IDs übernommen):

| Scope | Taste | Befehl | Bedingung |
|---|---|---|---|
| Library | Enter | `builtin.library.loupe_open` (**statt** N6 `open_editor`) | immer (N6-Regel), Kachel/Zeile fokussiert |
| Library | `C` | `builtin.library.compare_open` (neu) | Einzeltaste |
| Loupe | `0`–`5` | `builtin.library.rate_N` (N6-ID, Ziel aktuelles Bild) | Einzeltaste |
| Loupe | `6`–`9` | `builtin.library.label_*` (N6-ID) | Einzeltaste |
| Loupe | `P`, `X`, `U` | `builtin.library.flag_*` (N6-ID) | Einzeltaste, Umschalt egal |
| Loupe | `E` | `builtin.library.open_editor` (N6-ID) | Einzeltaste |
| Loupe | ← / → | `builtin.loupe.prev` / `builtin.loupe.next` (neu) | **immer** |
| Loupe | `Z` | `builtin.loupe.zoom_toggle` (neu) | Einzeltaste |
| Loupe, Compare (neuer Scope) | `S` | `builtin.loupe.sharpness_cycle` (neu, Nachtrag 2026-12-14) | Einzeltaste |
| Loupe, Vergleich, Dialoge | Esc | Esc-Stapel (`escape_step`) | immer |
| Editor | `P` | `builtin.presets.open` (neu) | Einzeltaste, mit Bild (war `RESERVED`) |

Unverändert aus N6: `0`–`5`, `6`–`9`, `P`/`X`/`U`, `E`, `?`/F1 im Scope `Library`; Buchstaben dort
ignorieren ab N7 Umschalt (Sperrregel 2). Menü-only: `builtin.presets.import_yaml`,
`builtin.presets.export_yaml`, `builtin.presets.batch_apply`, `builtin.presets.batch_undo` (O3 = b),
`builtin.view.loupe_1to1` (O4 = a, auch Knopf `editor-loupe-1to1`),
`builtin.library.auto_advance` (Umschalter, gleicher Zustand wie die Checkbox). Der vorhandene
Keymap-Konflikttest prüft je Scope (gleicher Akkord in verschiedenen Scopes ist erlaubt: `Strg+Z` =
Undo im Editor, `Z` = Zoom in der Lupe; `0` im Editor ≠ Sterne in der Bibliothek).

## Barrierefreiheit und Test-IDs

Alle IDs als AccessKit `author_id` über `ui/ids.rs`, Vollständigkeit in `tests/ui_ids.rs`. Exakt die
Web-Namen:

- Lupe: `loupe`, `loupe-dialog`, `loupe-title`, `loupe-stale`, `loupe-position`, `loupe-zoom-toggle`,
  `loupe-close` (Name „Lupe schließen“), `loupe-prev`, `loupe-next`, `loupe-image`,
  `loupe-placeholder`, `loupe-star-0`…`5`, `loupe-pick`, `loupe-reject`, `loupe-unflag`,
  `loupe-label`, `loupe-label-menu`, `loupe-label-<red|yellow|green|blue|purple>`, `loupe-label-none`,
  `loupe-edit`, `loupe-auto-advance`, `loupe-zoom-viewport`, `loupe-zoom-image`, `loupe-zoom-hint`,
  `loupe-zoom-loading`. Schärfe-Overlay (Desktop-IDs, Nachtrag 2026-12-14): `loupe-sharpness`,
  `loupe-sharpness-status`, `loupe-sharpness-legend`, `compare-sharpness`, `compare-sharpness-legend`.
  (`loupe-zoom-original-loader` entfällt, es gibt kein verstecktes Lade-Bild.)
  Desktop-ID ohne Web-Vorbild: `loupe-sidecar` (Begleitdatei-Hinweis).
- Vergleich: `compare`, `compare-dialog`, `compare-title`, `compare-close`, `compare-open`,
  `compare-<id>`, `compare-<id>-image|-placeholder|-stale|-edit`, `compare-<id>-star-1..5`,
  `compare-<id>-pick|-reject`, `compare-<id>-label…`.
- Bibliothek: `image-loupe-<id>`, `library-announce`, `library-shortcuts-open`, `batch-apply-open`,
  `batch-toast`.
- Presets: `preset-dialog`, `preset-dialog-title`, `preset-close`, `preset-loading`, `preset-list`,
  `preset-item-<id>`, `preset-error`, `preset-apply-<id>`, `preset-export-<id>`, `preset-delete-<id>`,
  `preset-delete-confirm-<id>`, `preset-delete-cancel-<id>`, `preset-update`, `preset-import-input`,
  `preset-save-name`, `preset-save-confirm`, `apply-step-panel`, `apply-cancel`, `apply-confirm`,
  `step-checkboxes`, `step-<key>`, `editor-presets`, `preset-suggestion`,
  `preset-suggestion-apply`, `preset-suggestion-dismiss`.
- Batch: `batch-apply-modal`, `batch-preset-select`, `batch-apply-confirm`, `batch-error`; neu (ohne
  Web-Vorbild, in `ids.rs` als Desktop-ID markiert): `batch-cancel`, `batch-progress`,
  `batch-toast-undo`.
- Editor (O4 = a, Desktop-IDs): `editor-zoom-preview` (Abzeichen „Vorschau“), `editor-loupe-1to1`
  („In der Lupe 1:1 prüfen“).

Weitere Regeln:
- Kachel-/Zeilenname bleibt `image_aria_label` (N6): „Datei, n Sterne[, Label X][, Ausgewählt|Abgelehnt]“.
- Am Rand deaktivierte Blätterknöpfe bleiben fokussierbar (AccessKit `disabled`, kein Fokusverlust).
- Leiste „Bild bewerten“ ist eine AccessKit-Gruppe mit diesem Namen.
- Dialoge: Rolle `Dialog`, `modal = true`, Name = Titel.
- Tastatur allein reicht für alles: jede Aktion hat einen Knopf oder Menüeintrag (H2c-Regel), Zoom
  ohne Maus über `Z` (Mitte) — Verschieben im Zoom ohne Maus ist wie im Web nicht vorgesehen.
- Kontraste: Abzeichen „Vorschau veraltet“ und Hinweise mit Hintergrundfläche (Theme), lesbar auf
  hellen Bildern.

## Fehlerbehandlung

| Fall | Verhalten | Text (strings.rs) |
|---|---|---|
| Decode in der Lupe schlägt fehl | Cache-Bild bleibt, kein Live-Bild; Zoom = Vorschau | Hinweis „Original nicht verfügbar – 1:1 der Vorschau“; ohne Cache Platzhalter „Bild kann nicht gelesen werden.“ + Fehlerdetail wie N2 (`UnsupportedCompression`-Text für Nikon HE) |
| Datei fehlt (`missing`) | Cache/Platzhalter, Meta geht, Editor aus | „Datei fehlt – Ordner wieder verbinden“ |
| GPU-Speicher knapp bei Kachel | Kachel halb so groß (R ohne Erweiterung), erneut; scheitert auch das: hochskaliert + Hinweis | „Zu wenig Grafikspeicher für 1:1 – Vorschau vergrößert“ |
| Gerät verloren | N3-Neustartpfad; Lupe schließt mit dem Neustart | N3 |
| Meta speichern scheitert | N6 Rollback | „Änderung nicht gespeichert“ |
| Preset-Name leer / vergeben | Feld bleibt | „Name darf nicht leer sein.“ / „Ein Preset mit diesem Namen existiert bereits.“ |
| Name > 80 Zeichen (nur YAML; das Feld begrenzt) | nicht importiert | „Name ist zu lang (max. 80 Zeichen).“ |
| YAML zu groß / ungültig / Werte außerhalb der Bereiche / zu viele Masken | nicht importiert | Größe: Web-Text (YAML-Abschnitt); alles Übrige: die N1-Texte von `parse_profile_yaml` unverändert („Profil-Datei hat ungültige Anpassungen: …“, „… ungültige Masken: …“ usw.) |
| YAML schreiben scheitert | Temp-Datei weg, Ziel unberührt | „Profil konnte nicht gespeichert werden: <Grund>“ |
| Kein Dateidialog (Portal fehlt, `DialogMissing`) | N3-Banner | N3-Text |
| Katalog gesperrt / Schreibfehler | Aktion nicht ausgeführt | „Katalog ist gerade nicht beschreibbar – bitte erneut versuchen.“ |
| Batch: Bild ungültig nach Merge | nichts geschrieben | „Preset-Daten ungültig für Bild <Datei>: <Grund>“ |
| Batch: Konflikt (Revision) | nichts geschrieben | „Ein Zielbild wurde während des Anwendens geändert oder gelöscht.“ (Web-Text) |
| Batch: keine Gruppe | Knopf aus | — |
| Preset-Zeile beschädigt | in der Liste markiert, nur Löschen/YAML-Export (Rohtext, Daten retten) | „Preset beschädigt – nur Löschen und YAML-Export möglich“ |
| Preset-Zeile aus neuerer Version (`body_version` zu hoch oder unbekannte Felder im Body) | in der Liste markiert, nur Löschen/Export | „Preset stammt aus einer neueren Lumen-Version“ |
| Editor-Autosave meldet `EditConflict` | Katalogstand übernommen, eigener Stand als Undo-Schritt | „Bearbeitung wurde in der Bibliothek geändert – neu geladen (Rückgängig stellt deine Version wieder her).“ |
| Suggestion-Preset fehlt | Fehlerbanner | Web-Text (oben) |

## Leistung

Bestehende Gates unverändert hart. Neue Messpunkte (Z6III-NEF, Fläche 2560 × 1440 physisch, testbox
UHD 630 bzw. Reference 680M). Die vorgeschlagenen Grenzen legt Plan-Task 1 (Messung, Wegwerf) wie in N5
fest; danach werden sie nicht mehr gelockert. Verfehlt die Messung eine Grenze um mehr als 25 %, kommt
Manuel dran, bevor weitergebaut wird.

| Messpunkt | Vorschlag testbox | Vorschlag Reference | Gemessen mit |
|---|---|---|---|
| `prefetch_render_ms`: Nachbar entwickeln (Proxy-Upload + Develop in Proxy-Ausgabegröße, N4-`FRAME_EDIT`-Edit, ohne Entrauschen) | < 25 ms | < 12 ms | `lumen-bench --gate` (neu) |
| `prefetch_render_denoise_ms`: dasselbe mit Entrauschen (N5-Set `detail`) | Bericht (erwartet ≈ 120–150 ms) | Bericht | `lumen-bench` |
| Blättern zu vorbereitetem Bild (Endrender fertig): Tastendruck → entwickeltes Bild sichtbar | 1 Frame (Texturtausch, kein Develop) | 1 Frame | kittest-Zähler: kein Develop-Aufruf im Blätter-Frame |
| Blättern zu nicht vorbereitetem Bild: Sofortbild sichtbar | 400er aus Kachel-LRU nächster Frame; 1600er/400er aus `thumbs.sqlite` ≤ 50 ms | ≤ 33 ms | `LUMEN_DIAG=loupe` (`loupe_cache_ms_p95`) |
| … live entwickelt | „bearbeitbar“-Gate + `prefetch_render_ms` | dto. | `LUMEN_DIAG=loupe` |
| `zoom_tile_ms`: Kachel schneiden + hochladen + Develop (R ≈ 3840 × 2160, ohne Entrauschen, mit `FRAME_EDIT`) | < 250 ms | < 120 ms | `lumen-bench --gate` (neu) |
| `zoom_tile_denoise_ms`: dasselbe mit aktivem Entrauschen (N5-Set `detail`, R auf 6 MP gedeckelt), **ohne** sigma-Schätzung (die läuft einmal je Bild nach `Full`) | < 700 ms | < 350 ms | `lumen-bench --gate` (neu) |
| `zoom_first_ms`: erster Zoom bei vorhandenem `Full`, inkl. sigma-Schätzung falls noch offen | Bericht | Bericht | `LUMEN_DIAG=loupe` |
| Verschieben im Zoom innerhalb R: UI-CPU je Frame p95 | < 4 ms, kein Develop | < 2 ms | `LUMEN_DIAG=loupe` (`ui_cpu_p95_ms`) |
| Lupe öffnen → erstes Bild | ≤ 1 Frame nach Klick mit der 400er-Kachel-Textur (unscharf), wenn sie in der Kachel-LRU liegt; 1600er wie oben | dto. | kittest |
| `sharpness_ms` / `sharpness_tile_ms` / `sharpness_overlay_ms` (Schärfe-Overlay, Nachtrag 2026-12-14) | < 150 / < 30 / < 1,5 ms | < 80 / < 15 / < 0,8 ms | `lumen-bench --gate` (neu) |
| `batch_apply_1000_ms`: 1000 Bilder, Gruppen Default, Katalog auf NVMe/SSD; misst die Transaktion inkl. `pending_writes`-Zeilen, **ohne** Dateischreiben (1000 × fsync) und Vorschaubilder | < 1500 ms | < 600 ms | `lumen-bench catalog-batch` (neu, synthetischer Katalog) |
| Default-Presets anlegen | < 50 ms | < 20 ms | Test mit Zeitgrenze (weich, nur Bericht) |
| YAML-Import 256 KB | < 50 ms | < 20 ms | Test (Bericht) |
| Speicher Lupe | CPU nach Budget-Tabelle (Lupe); GPU-Spitze ≤ N5-Proxy-Spitze + 3 Ausgabetexturen, im Zoom ≤ eine Kachel samt Vorpass-Puffern + 3 Ausgabetexturen | dto. | `LUMEN_DIAG=loupe` schreibt Spitzen in `lumen-diag.json` |

- `lumen-bench --gate testbox|reference` bekommt die drei GPU-Messpunkte als harte Gates (gleiche
  SKIP/FEHLER-Regeln wie `core_p95`: Software-Adapter oder fehlende Zeitstempel = FEHLER, WARP nur mit
  `--allow-software` und dann SKIP). `ci.sh` ruft wie bisher einen Lauf `--runs 5`; die Abnahme wertet
  zusätzlich `bench5.sh` (schlechtester von 5).
- `LUMEN_DIAG=loupe`: öffnet die Lupe auf einem Ordner aus `LUMEN_DIAG_DIR` (≥ 20 Dateien aus dem
  Korpus, **vorher auf die lokale SSD kopiert**, z. B. nach `~/work/lumen-bench-data/loupe/` wie N6
  `catalog-corpus.sh`; der Korpus auf der USB-Platte `/srv/tbdata` kostet 0,3–1 s Lesezeit je NEF und
  macht `loupe_live_ms` mit den Bench-Zahlen unvergleichbar), blättert 20× vorwärts im 2-s-Takt und 20× im 200-ms-Takt, zoomt je 5× und verschiebt je
  100 Frames; schreibt `loupe_cache_ms_p95`, `loupe_live_ms_p95`, `zoom_tile_ms_p95`,
  `ui_cpu_p95_ms`, Speicherspitzen nach `lumen-diag.json`; schreibt nie Katalog oder Begleitdatei
  (eigene `LUMEN_DATA_DIR`/`LUMEN_CONFIG_DIR` setzen). Läuft auf testbox über `tb-run` im
  eframe-Fenster (wie N3 F9; bei gesperrter Sitzung nur Bericht, kein Gate).
- Editor-Frame: `core_p95`/`edit_p95`/`heavy*`/`detail_p95` dürfen durch die `Geo`-Erweiterung nicht
  steigen (Vergleich N5-Ledger, `shader-stats.sh` Befehlszahl je Variante ≤ N5 + 4 Befehle).

## Windows

- Pfade: Katalog `%LOCALAPPDATA%\Lumen\catalog.sqlite` (N6 A4), Cache `%LOCALAPPDATA%\Lumen\cache`,
  `settings.toml` (inkl. `[presets] last_dir`) im N3-Konfigordner; nie `%APPDATA%` (Roaming-Profil,
  N6 A4). YAML-Dateidialog mit Filter „YAML-Profil
  (*.yaml;*.yml)“, Gerätenamen-Regel beim Exportnamen, atomares Umbenennen mit `MoveFileExW`
  (`std::fs::rename` ersetzt unter Windows vorhandene Dateien; offen gehaltene Zieldatei → Fehlertext).
- Tasten: AltGr = Strg+Alt → keine Einzeltaste ausgelöst (`@` auf deutscher Tastatur ist AltGr+Q);
  Ziffernblock ohne NumLock liefert Pfeile/Pos1 → werden wie Pfeile behandelt.
- HiDPI 125 %/150 %: 1:1 in physischen Pixeln (O2 = a), Fläche und Kachel in physischen Pixeln rechnen
  (`pixels_per_point`), Kachel mit `NEAREST` und auf das Pixelraster gerundet zeichnen (1:1-Zoom).
- `build-windows.sh`: neue Testbinaries in `PFLICHT_TESTS` (lumen-core `keys_library`, `loupe`,
  `presets`, `batch`, `default_presets`; lumen-gpu `view_window`; lumen-catalog `presets`, `batch`; App-
  kittests `loupe`, `compare`, `preset_dialog`, `batch_apply`). `backend/schemas/default-presets.json`
  wird eingebettet (kein Kopieren nötig). Kachel-Paritätstest läuft auf WARP (Funktion, Toleranz wie
  Linux).
- Der Lupen-Schritt kommt in den N6-Selbsttest `lumen --selftest-catalog` (headless, legt ohnehin
  einen eigenen Katalog im Scratch-Datenordner an), nicht in `--selftest` (Einzeldatei ohne Katalog):
  Lupe auf dem importierten Ordner öffnen, einmal blättern, 1:1, Kachel-Hash in
  `catalog-selftest.json`; dazu Default-Presets vorhanden (20) und ein Batch-Apply auf 2 Bilder.
  `install.bat` prüft die Felder.

## Begleitdatei `.lumen` und XMP

- Batch-Apply schreibt je Bild eine Begleitdatei mit dem neuen `editState` (N3-Format,
  `lumenSidecar: 1`) über die N6-Tabelle `pending_writes('sidecar')`, deren Zeilen in der
  Batch-Transaktion entstehen; Regeln unverändert (neuere Version oder unlesbar → nie überschreiben,
  Ausweichordner, `.bak`; nach dem Schreiben merkt der Katalog `sidecar_*`).
- Presets stehen nie in Begleitdateien; ein Edit-State merkt sich kein Preset.
- Meta aus Lupe/Vergleich (Sterne/Label/Markierung) geht über den N6-Pfad `set_meta` und damit in XMP,
  wenn `import.xmp_write` an ist (N6 O1 = b: **Standard an**, nur `xmp:Rating`/`xmp:Label` in
  `<base>.xmp`, nie auf Karten). N7 schreibt kein XMP selbst; Batch-Apply und sein Rückgängig ändern
  nur Edits und damit nie XMP.
  Edits nie XMP.
- Lupe und Vergleich schreiben beim bloßen Ansehen nie eine Begleitdatei (auch nicht, wenn die
  Objektivprofil-Automatik einen Standard-Stand erzeugt; der Standard-Stand ist nur Anzeige).

## Plugin-Nahtstellen

- **Befehls-IDs statt Aktionen**: alle Bibliotheks-Tasten liefern `builtin.*`-IDs (Plugin-Spec
  „Tastenkürzel“); Plugin-Vorschläge für Tasten werden je Scope gegen `BINDINGS` geprüft.
- **`CommandContext::Library`** (N6) und `CommandEnv.surface` (N7) sind die Grundlage für
  `[[contributes.command]] context = "library"` und `[[contributes.library-action]]` (Auswahlleiste
  und Kontextmenü der Kachel bekommen in N7 einen Menüpunkt-Slot „Weitere Aktionen“, leer bis N11).
- **Batch-Gruppen offen**: `GroupSet` bleibt eine Menge von Schlüsseln; die UI baut die Checkbox-Liste
  aus `groups()` + künftig dynamischen `plugin:<id>`-Gruppen (Plugin-Spec „Bibliotheks- und
  Stapel-Aktionen“). N7 baut keine Plugin-Gruppe, `step_checkboxes.rs` nimmt aber eine Liste von
  `(key, label, bildspezifisch)` statt der festen 8.
- **Preset-Body erweiterbar**: `body` JSON + `body_version`; `plugins:` aus der Plugin-Spec kommt
  ohne Spalten-Migration; `deny_unknown_fields` gilt nur für den Katalog-Body (Zeile aus neuerer
  Version → „Preset stammt aus einer neueren Lumen-Version“). YAML-Dateien mit unbekannten Blöcken
  importieren weiter (Parser toleriert sie, YAML-Abschnitt).
- **`PresetSource`** für N9: `origin` + `remote_id` sind die Herkunft; der Dialog zeigt sie in N7 nicht.
- **`MetadataReader`** (N6) liefert Make/Model/Linse/Brennweite für `default_edit_state` und die
  Suggestion; N7 liest nur Katalogfelder.
- **`ViewWindow` + `TileKey`** sind die Naht für N8 (Kachel-Export), für die Plugin-Kachel-LRU von
  N11a (Plugin-Spec, Zeile N7: „Kachel-Schnittstelle“) und für GPU-Pass-Plugins (S1), die dieselbe
  Randregel einhalten müssen (Reichweite deklarieren; Plugin-Spec bekommt in N11 das Feld).
- **GPU-Scheduler** (N6): die Lupe bleibt interaktiver Pfad; N7 hängt nichts an den Scheduler, sendet
  aber `AppEvent::Interaction`, damit Hintergrund-Submits (auch künftige Plugin-Passes) pausieren.

## Teststrategie

**lumen-core (Einheit, schnell, Linux + Windows)**
- `keys_library`: Orakeltest gegen `library_key_action` für alle Tasten × Modifikatoren im Scope
  `Library`, DOM-Taste über die Layout-Tabelle (Buchstaben mit/ohne Umschalt und Feststelltaste lösen
  aus, `Shift+Ziffer` nicht); Scope-Regeln (Lupe: Pfeile immer, Enter/C/? nichts; Vergleich/Dialog
  nichts; Enter in der Bibliothek auch bei ausgeschalteten Einzeltasten); Sperrregeln (`typing`,
  `popup_open`, Einstellung aus); Hilfe-Zuordnung (13 Web-Zeilen wortgleich vorn, jede Bindung genau
  eine Zeile, Ausnahmeliste); Konfliktfreiheit je Scope; `escape_step` mit den neuen Stufen.
- `loupe`: Port der Fälle aus `frontend/tests/h2c-loupe-compare.test.tsx` und
  `h2d-loupe-zoom.test.tsx` (Rand, kein Umlauf, Auto-Weiter inkl. letztes Bild, verlorenes Bild inkl.
  Klemmen und leere Liste, Ansagetexte byte-genau, Zoom-Ansage nur bei Wechsel, Blättern setzt Zoom
  zurück).
- `compare_pair`: Anzeige- statt Klick-Reihenfolge, 0/1/3 ausgewählt → `None`.
- `presets`: Normalisieren (fehlende Felder, `noiseReductionDetail` 0,5), `profile_state`
  Geometrie-Defaults, `validate_preset_name` (Trim, 0/1/80/81 Zeichen in Codepunkten), `validate_body`,
  `export_file_name` (Umlaute → `_`, Gerätenamen).
- `editor::defaults`: `batch_base_without_edit` (JPEG → Server-Form, RAW mit/ohne Profiltreffer),
  `default_edit_state` bitgleich zur bisherigen App-Funktion.
- `default_presets`: 20, Werte = Anhang A, Genre-Namen vorhanden, Rundreise YAML.
- `batch`: PV-Regeln (Bild ohne Edit → 2; Edit ohne PV → 1; Preset ohne PV lässt Bild-PV; Preset mit
  PV 1 setzt 1 nur mit Gruppe `tone`), crop/lens aus per Default, Masken ersetzt (auch durch leere
  Liste), fehlende Geometrie = Defaults, ungültiger Winkel → Fehler mit Index, keine Gruppe → Fehler.
- `apply_profile_groups`: **neue Vektoren** aus `store.ts`
  (`frontend/scripts/vectors/editor_presets.ts` → `fixtures/editor_presets.json`, ≤ 40 KB; Budget
  heute 1,28 MB von 2 MiB belegt, passt) — Klemmen von Crop/Winkel/Linse, PV-Normalisierung,
  Maskenauswahl weg, Undo-Schritt.
- `view_window::zoom_tile_plan`: R/Quellkachel bei 0°, 10°, Crop außermittig, Verzeichnung ±1, TCA,
  Bildrand, Deckel 12 MP bzw. 6 MP mit Entrauschen; Eigenschaft „jeder Punkt in R bildet in die Kachel ab (inkl. 64 Texel Rand)“
  per Zufallsproben gegen die Shader-Referenzfunktion.

**lumen-gpu (testbox, geteiltes Gerät `gpu_fuer_test()`)**
- `view_window_parity`: Kachel-Render == Ausschnitt aus dem Vollbild-Render derselben Quelle, ≤ 1/255
  je Kanal überall in R, für: Identität, Crop + 10°, Linse/TCA, 4+4 Masken, Schärfen + lokaler
  Kontrast, Entrauschen (sigma vom Vollbild), Kachel am Bildrand und in der Mitte.
- `view_none_bitgleich`: `view = None` ergibt bitgleiche Ausgabe zu ohne Feld (alle 70+ Golden-Sets).
- `geo_layout_wie_wgsl` auf 112 B; Goldens unverändert grün; PV1-Snapshot unverändert.

**lumen-catalog**
- Migration 001 → 002 auf leerem und auf befülltem N6-Katalog (Sicherung entsteht, `user_version` 2).
- `seed_defaults` (O1 = c): idempotent, Tombstone verhindert Wiederbelebung, geändertes Default wird
  bei Versionserhöhung nicht überschrieben, Namenskonflikt → „(Lumen)“, dann „(Lumen 2)“,
  Versionserhöhung trägt nur neue nach, `catalog_meta.presets.defaults_version`.
- CRUD: Name eindeutig (exakt), Trim, Sortierung `natural_cmp` in Rust, beschädigte Zeile, Zeile aus
  neuerer Version.
- `batch_undo` (O3 = b): Datensatz entsteht in der Batch-Transaktion und ersetzt den alten; Rückgängig
  stellt Stände bzw. „kein Edit“ wieder her (alles oder nichts); nach Editor-Änderung eines Bildes,
  weiterem Batch oder Entfernen ungültig; Meta-Änderung lässt ihn gültig; eigene `.lumen` mit passender
  SHA-256 gelöscht, geänderte bleibt; überlebt Neustart.
- `upsert_edit` mit `expected_revision`: passt / veraltet / Zeile fehlt / Zeile existiert schon.
- `apply_batch`: alles oder nichts (Fehler beim 500. von 1000 → 0 geschrieben, auch keine
  `pending_writes`), Revisionen, Konflikt bei paralleler Änderung, `edit_hash` = N6-A13-Hash,
  `provisional` → 0, `pending_writes('sidecar')` in derselben Transaktion (Absturz nach COMMIT
  simuliert → Begleitdatei entsteht beim nächsten Start).
- Contract gegen den Server-Weg: dieselben Eingaben (Preset + Gruppen + Basis) wie in
  `backend/tests` für `/presets/{id}/apply` ergeben dieselben Edit-States (JSON-Vektoren aus einem
  pytest-Hilfsskript `backend/scripts/batch_vectors.py`, einmal erzeugt, eingecheckt). Bilder ohne
  Edit: Vektoren mit JPEG bzw. RAW ohne Profiltreffer (dann ist `batch_base_without_edit` gleich dem
  Server-`default_state`); die Objektivprofil-Abweichung prüft ein eigener Test.

**App (egui_kittest, `lumen::setup_context`, Eingaben über `step_with_hook`)**
- Bibliothek: Enter (Lupe)/`E`/`C`/`?`/Ziffern/`Shift+P` auf Kachel und Zeile; Doppelklick → Lupe;
  Einstellung aus → nur Pfeile und Enter; Textfeld fokussiert → nichts; Label-Palette offen → Esc
  schließt nur sie.
- Lupe: öffnen, blättern, Rand-Knöpfe fokussiert lassen, Auto-Weiter-Ansage, verlorenes Bild nach
  Neuladen, leere Liste → Fokus `library-heading`, Fokus-Rückgabe Raster/Liste/Knopf, genau eine
  `library-announce`, `loupe-stale` nur bei anderem `edit_hash` (nie bei Kamera-Vorschau eines
  unbearbeiteten Bildes), `loupe-sidecar`, Blätter-Frame ohne Develop-Aufruf bei fertigem Endrender
  (Zähler am Fake-Renderer), Neu-Render nach vollem Rauschmodell nur mit Entrauschen,
  Interaction-Ereignis bei jedem Blättern.
- Zoom: `Z`/Knopf/Klick-Anker, Esc-Reihenfolge (Zoom, dann Dialog), Ziehen ≥ 4 px verschiebt, Klick
  zurück, „Original wird dekodiert …“ bis `Full`, Zeichenrechteck auf dem physischen Pixelraster bei
  `pixels_per_point` 1,25, 1,5 und 2,0 (ein Bildpixel = ein physisches Pixel, O2 = a).
- Lupe mit fehlendem/offline Bild in der Liste: wird nicht übersprungen, Hinweis, kein Decode,
  `loupe-edit` aus; Editor-Blättern überspringt es (N6 A65).
- Editor-Zoom (O4 = a): `editor-zoom-preview` erst ab `full_scale ≥ 1,0` und nur bei Proxy < Quelle;
  `editor-loupe-1to1` öffnet die Lupe gezoomt am Ausschnitt-Mittelpunkt, Esc kehrt in den Editor
  zurück; lose Datei → Befehl aus.
- Vergleich: Knopf aus ohne `pair`, IDs je Bild, keine Einzeltasten, Esc + Fokus zurück.
- Preset-Dialog: alle IDs, Anwenden-Panel (Defaults bei jedem Öffnen, Bestätigen aus ohne Gruppe, Esc
  nur Panel), Speichern/Fehlertexte, Überschreiben, Löschen zweistufig mit Fokus auf
  `preset-dialog-title` danach, Import (danach `loaded`)/Export mit Fake-Dialog und Scratch-Ordner.
- Batch: IDs, Titel Singular/Plural, Fehler lässt Dialog offen, Toast, Auswahl danach leer, Vorschauen
  als veraltet; Editor-Sitzung lädt nach Batch neu; `EditConflict` → Katalogstand + Undo-Schritt;
  `batch-toast-undo` nach 8 s weg, Menü `builtin.presets.batch_undo` danach weiter aktiv, nach
  Editor-Änderung eines betroffenen Bildes aus.
- Suggestion: Banner aus dem Readback der entwickelten Ausgabe, Anwenden über `builtin_key`,
  umbenanntes Preset weiter gefunden, gelöschtes → Fehlertext.
- `strings_only.rs`, `ui_ids.rs` grün.

**Manuell / Abnahme**: Orca-Durchlauf (Lupe, Ansagen, Fokus), Sichtprüfung 1:1 an einem
Schärfe-kritischen Z6III-Bild gegen einen Ausschnitt aus einem Vollauflösungs-Render (nicht gegen den
Editor bei 100 %, der den Proxy vergrößert), Windows-Selbsttest.

## Abnahme

- [ ] `make -C desktop ci` und `ci.sh` grün auf testbox (inkl. Backend-Sync-Test der Default-Presets);
      Goldens unverändert grün inkl. DX12-WARP.
- [ ] `lumen-bench --gate testbox` und `--gate reference`: alle N3–N5-Gates wie vorher, neu
      `prefetch_render_ms`, `zoom_tile_ms`, `zoom_tile_denoise_ms`, `sharpness_ms`,
      `sharpness_overlay_ms` unter den in Task 1 festgelegten
      Grenzen; `bench5.sh` schlechtester von 5 grün.
- [ ] `lumen-bench catalog-batch`: 1000 Bilder unter der Grenze.
- [ ] Lupe (auf der **Reference-Maschine** CachyTop 680M, Ordner auf NVMe, nachdem Hash-Job und
      Vorschaubild-Jobs des Imports fertig sind; Entscheidung des Spec-Autors): 300-Bilder-Ordner von
      der Karte (N6-Import) im 2-s-Takt durchblättern ohne sichtbare Wartezeit (Live-Bild jeweils schon
      da), im Schnelltakt immer sofort ein Sofortbild; Sterne per Taste mit Auto-Weiter; Fokus nach Esc
      auf dem zuletzt gezeigten Bild. Auf testbox („bearbeitbar“ ~1,65 s allein, bis ~2,05 s neben
      anderen tb-run-Läufen) wird derselbe Lauf nur berichtet (`LUMEN_DIAG=loupe`), kein Gate.
- [ ] 1:1 zeigt an einem Z6III-Bild dieselben Pixel wie ein Ausschnitt aus dem Vollauflösungs-Render
      (Sichtvergleich + `view_window_parity`), auch bei 125 %/150 % Skalierung pixelgenau; Verschieben
      flüssig, beim Verlassen von R keine Leerfläche; kein OOM-Rückfall auf testbox beim Gate-Set.
- [ ] Vergleich zweier Bilder mit eigener Bewertung je Bild.
- [ ] Schärfe-Overlay: in einer Serie mit Fehlfokus zeigen Kanten und Heatmap das scharfe Bild auf
      einen Blick; bei ISO 12 800 leuchtet kein Rauschen; Umschalten mit `S` ohne spürbare Wartezeit;
      im Vergleich gleiche Farbskala für beide Bilder.
- [ ] Alle Einzeltasten wie im Web; Einstellung aus → nur Pfeile in der Lupe; nichts löst im
      Preset-Namensfeld aus.
- [ ] Neuer Katalog hat die 20 Default-Presets (Namen und Werte = Anhang A); gelöschtes Default kommt
      nach Neustart nicht wieder; mit einer Test-JSON `version: 2` (ein neues Default) wird nur das
      neue nachgetragen, ein überschriebenes Default bleibt unverändert (O1 = c).
- [ ] Ein im Web exportiertes YAML-Profil importiert in der App und ergibt nach Anwenden mit
      Default-Gruppen denselben Edit-State wie im Web (Vergleich JSON); App-Export → Web-Import klappt.
- [ ] Batch-Apply auf 200 Bilder: alle Edits und `.lumen`-Dateien geschrieben, Vorschauen als
      veraltet markiert und danach (sichtbare zuerst) erneuert, Dauer bis zur letzten Vorschau
      berichtet; provozierter Fehler → nichts geschrieben; App nach COMMIT hart beendet →
      Begleitdateien entstehen beim nächsten Start. Danach „Bearbeiten → Preset-Anwendung rückgängig“
      (nach Ablauf des Toasts): alle 200 Bilder wieder im vorigen Stand bzw. ohne Edit (O3 = b).
- [ ] Editor ab 100 % zeigt „Vorschau“; „In der Lupe 1:1 prüfen“ springt in die gezoomte Lupe am
      selben Ausschnitt (O4 = a).
- [ ] Smart-Suggestion auf einem Porträt (Brennweite 85 mm) erscheint und wendet „Portrait“ an.
- [ ] Orca-Durchlauf und Windows-Selbsttest (inkl. Lupen-Schritt) dokumentiert.

## Entscheidungen Manuel

Aus dem Auftrag für N6/N7 (verbindlich):

1. N7 = Lupe, Vergleich, 1:1-Zoom, Tasten (Lightroom-Einzeltasten wie Web H2c/H2d, `lumen_core`
   `library_keys`), lokale Presets + 20 Default-Presets (aus `backend/app/auth.py`), Profil-YAML-Import
   und -Export (`lumenProfile: 1`, `profile_yaml` in lumen-core), Batch-Apply mit Schritt-Checkboxen
   (Merge über `edit-groups.json`).
2. Parität mit der Web-App, wo sie existiert (`frontend/src/library`, `pages/Library.tsx`,
   `BatchApplyModal`, `PresetDialog`, `StepCheckboxes`, `profileYaml`).
3. Test-IDs = Web-`data-testid` (AccessKit `author_id`); deutsche UI mit echten Umlauten, Kommentare
   ohne; alle Arbeit außerhalb von `ui()`; `CommandBus` für alle Aktionen; `PanelDesc`-Muster;
   `strings.rs`; Perf-Gates nie lockern; testbox für Builds/Tests; Windows-Check; keine Cloud.
4. N6 = ein zentraler SQLite-Katalog; `.lumen` bleibt und wird weiter geschrieben; XMP nur für
   Bewertungen/Labels (N6), Edits nie XMP.
5. Manuel entscheidet offene Fragen; der Spec-Autor entscheidet Builder-Details selbst und markiert sie.

Antworten auf O1…O4 vom 2026-12-05 (bindend):

6. **O1 = c · Default-Presets mit `builtin_key` und Tombstones.** Die 20 Defaults sind normale,
   änderbare Presets mit stabilem `builtin_key`; spätere App-Versionen tragen nur neue Defaults nach
   (`versionAdded`, `catalog_meta.presets.defaults_version`), gelöschte bleiben gelöscht
   (`preset_builtin_tombstones`), geänderte werden nie überschrieben. Folgen: Tombstone-Tabelle in
   Migration 002, Smart-Suggestion sucht per `builtin_key`, Abschnitte „Default-Presets anlegen (C3)“
   und „Datenquelle“.
7. **O2 = a · 1:1 = ein Bildpixel je physischem Bildschirmpixel.** Folgen: Lupen-Zoom, Anker und
   Kachelplan rechnen in physischen Pixeln, Zeichnen mit `NEAREST` auf dem physischen Raster; auf
   HiDPI wirkt 1:1 kleiner als im Web (CSS-Pixel), wie Lightroom.
8. **O3 = b · Rückgängig der letzten Preset-Anwendung** per Toast (`batch-toast-undo`, 8 s) **und**
   Menüeintrag ohne Zeitgrenze (`builtin.presets.batch_undo`), gültig bis zur nächsten
   Katalog-Änderung eines der betroffenen Bilder. Folgen: Tabellen `batch_undo`/`batch_undo_items` in
   Migration 002, Abschnitt „Batch-Apply → Rückgängig“; keine allgemeine Katalog-Undo-Historie.
9. **O4 = a · Nativer 1:1 nur in der Lupe.** Der Editor zeigt ab 100 % „Vorschau“ und bietet „In der
   Lupe 1:1 prüfen“ (`builtin.view.loupe_1to1`). Folgen: kein Editor-Kachelpfad in N7 (frühestens N8),
   Editor-Gates unberührt, Abschnitt „Editor: Zoom ab 100 %“; die Abnahme vergleicht 1:1 mit einem
   Vollauflösungs-Render, nicht mit dem Editor.

Nachtrag vom 2026-12-14 (bindend):

10. **Schärfe-Overlay in der Lupe (Option C)**: Kanten (Peaking) **und** Heatmap, umschaltbar
    (`S`: Aus → Kanten → Heatmap); gemessen auf dem unbearbeiteten vollen Decode, Schwelle automatisch
    aus dem Rauschmodell; Zustand bleibt beim Blättern, nach Neustart aus; im Vergleich für beide
    Bilder. Ein Schärfewert je Bild ist ein eigener Schritt nach N7. Abschnitt „Schärfe-Overlay“.

## Entscheidungen des Spec-Autors (zum Gegenlesen)

1. **Lupe zeigt das live entwickelte Bild** (A3), Cache nur als Sofortbild. Kosten falls falsch:
   Prefetch-Modul entfällt, Lupe zeigt nur Cache (Web-Verhalten).
2. **Vorab entwickeln, GPU-Quelle der Nachbarn sofort freigeben**; `Full` nur für aktuelles Bild und
   Nachbar in Blätterrichtung (Speicherbudget). Kosten falls falsch: Zahlen im Budget.
3. **Nativer 1:1 über Quellausschnitt** in `lumen-gpu` (B3), `Geo` 80 → 112 B, Rand 64 Texel,
   Render-Bereich +25 % je Seite, Deckel 12 MP, 32 Randproben je Kante. N8 nutzt dieselbe Naht.
4. **Zoom-Hinweis „1:1 – mit Bearbeitung“** statt Web „1:1 des Originals – ohne Bearbeitung und
   Beschnitt“: Desktop zeigt die Entwicklung. Während des Decodes „Original wird dekodiert …“ statt
   „… geladen …“.
5. **Mausrad blättert in der Lupe nicht**; **Enter und Doppelklick** auf Kachel/Zeile öffnen ab N7 die
   Lupe statt des Editors (N6 A21 sah die Umbelegung von Enter vor; Doppelklick zusätzlich, weil
   Lightroom es so macht). Enter bleibt wie in N6 auch bei ausgeschalteten Einzeltasten aktiv
   (Abweichung vom Web, Enter ist kein Zeichen-Kürzel). Kosten falls falsch: zwei Tabellenzeilen.
6. **Eine Tastentabelle** (D3): N6-`BINDINGS` mit `scope` + neuer Scope `Loupe` + `KeyContext.overlay`;
   keine eigene `LIBRARY_BINDINGS`; `library_key_action` bleibt Orakel; Befehls-IDs der N6-Tabelle
   (`builtin.library.rate_N`, `label_*`, `flag_*`) gelten auch in der Lupe. Buchstaben ignorieren
   Umschalt, Ziffern nicht (Web-`e.key`-Verhalten). `EdKey` wird erweitert statt umbenannt.
7. **Batch-Apply in einer Katalog-Transaktion** (E2), ohne 200er-Teile, ohne Teilerfolg; Fortschritt ab
   300 ms, kein Abbrechen; `pending_writes('sidecar')` in derselben Transaktion; `edit_hash` nach
   N6 A13; `provisional` → 0.
8. **Basis für Bilder ohne Edit im Batch = Server-Form (PV2, `crop`/`lensCorrection` `None`) plus
   Objektivprofil-Automatik bei RAW mit Profiltreffer** (`batch_base_without_edit`). Sonst sähe ein per
   Batch bearbeitetes RAW anders aus als dasselbe RAW, das man zuerst im Editor öffnet. Kosten falls
   falsch: ein Argument.
9. **Kein Klemmen im Batch** (Server-Parität); Klemmen beim Laden in Editor **und Lupe**
   (`apply_edit_state`); im Editor-Dialog klemmt `apply_profile_groups` wie `store.ts`.
10. **Preset-Body als ein JSON-Feld** mit `body_version`; Spalten `remote_id`/`genre`/`description` für
    N9 schon angelegt, leer.
11. **Preset-Sortierung `natural_cmp`** in Rust (N6 A9/A49, eine Regel für Dateinamen und Presets),
    Gleichstand nach `id`; Name exakt eindeutig. Ersetzt die frühere DIN-5007-Regel und die Spalte
    `sort_key`.
12. **Kein Preset-Kontingent** lokal.
13. **Default-Datenquelle `backend/schemas/default-presets.json`** mit stabilen Schlüsseln, Backend-
    Sync-Test statt Änderung an `auth.py`.
14. **Namenskonflikt beim Nachtragen von Defaults** → „<Name> (Lumen)“, dann „(Lumen 2)“ … erster freier.
15. **Smart-Suggestion sucht per `builtin_key`, dann per Name**; wendet wie im Web nur Adjustments an;
    Statistik aus dem Readback der **entwickelten** Ausgabe (wie Web-Canvas).
16. **YAML-Import auch aus der Bibliothek** (Menü); Name wird getrimmt; Werte- und Maskenfehler mit den
    N1-Texten von `parse_profile_yaml` (keine eigenen Desktop-Texte); unbekannte YAML-Blöcke werden
    toleriert und gehen in N7 verloren.
17. **Exportname**: JS-`\w` als ASCII nachgebildet, Windows-Gerätenamen mit `_` davor.
18. **Ansage-Wiederholung** per abwechselndem U+00A0.
19. **Revision je Edit** (N6-Spalte): `upsert_edit` mit `expected_revision`; der Editor lädt beim
    Wiederbetreten neu, wenn die Katalog-Revision höher ist; bei `EditConflict` gewinnt der Katalog,
    der eigene Stand wird ein Undo-Schritt.
20. **Lupe/Vergleich schreiben nie Begleitdateien**, auch nicht für den Standard-Stand.
21. **Neue Desktop-IDs** `batch-cancel`, `batch-progress`, `batch-toast-undo`, `loupe-sidecar`;
    `loupe-placeholder` (Web hatte es über `PreviewImage testId="loupe"`, also gleicher Name).
22. **Perf-Grenzen** in der Leistungstabelle sind Vorschläge; Task 1 misst und legt sie fest (N5-Muster).
23. **Sofortbild der Lupe**: 400er aus der Kachel-LRU → 1600er/400er über `lumen-thumb-io` →
    `StageEvent::Preview`; eigener Lupen-Textur-Platz.
24. **„Vorschau veraltet“ nur bei anderem `edit_hash`**, nie für die Kamera-Vorschau unbearbeiteter
    Bilder; die Lupe frischt Vorschaubilder **bearbeiteter** Bilder über den N6-Weg „Editor-Rendern“
    auf (nach 2 s auf dem Bild), unbearbeitete nie (N6 O5 = a).
25. **Lupe rendert in Proxy-Ausgabegröße** wie der Editor (`Target::Full`), egui skaliert; kein
    Herunterrendern auf die Bildfläche (Aliasing, anderer Look). Erledigt die frühere Builder-Frage
    zur Texturgröße.
26. **Rauschmodell im Prefetch**: zuerst Proxy-Modell, sigma auf `Full` für alle drei Bilder (auch den
    Nachbarn gegen die Richtung, vor dem Verwerfen von `Full`), Neu-Render nur bei aktivem Entrauschen.
27. **Grafikspeicher im Zoom**: Proxy-GPU-Quelle und N5-Proxy-Caches der Lupe werden beim Zoomen
    freigegeben und beim Verlassen neu aufgebaut; Kachel-Deckel 12 MP ohne, 6 MP mit Entrauschen.
28. **Echtes 1:1 beim Zeichnen**: `NEAREST`, Ecke auf das physische Pixelraster gerundet.
29. **Quellkachel-Begrenzung inkl. TCA** und bilinearem Fußabdruck.
30. **Lupe ist interaktiver Pfad** (nicht über den `GpuScheduler`), sendet `AppEvent::Interaction`;
    schwere Vorab-Renders (> 8 ms vorhergesagt) erst nach 250 ms ohne Eingabe; `ThumbRenderer` und
    Hash-Job pausieren während Lupen-Decodes.
31. **Ruhende Editor-Sitzung** gibt beim Öffnen der Lupe ihre GPU-Mittel frei (Neuaufbau aus dem
    CPU-Proxy beim Zurückwechseln).
32. **Esc-Stapel** erweitert die vorhandene `escape_step`/`EscStep`, keine zweite Funktion.
33. **Selbsttest**: Lupen-, Preset- und Batch-Schritt im N6-`--selftest-catalog`, nicht in `--selftest`.
34. **Abnahme „300 Bilder im 2-s-Takt“ auf der Reference-Maschine** nach Ende der Import-Jobs; testbox
    berichtet nur. `LUMEN_DIAG=loupe` liest von der lokalen SSD.
35. **Web-Details übernommen**: Auswahl nach Batch-Erfolg leer; Fokus auf `preset-dialog-title` nach
    dem Löschen; importiertes Preset wird im Editor `loaded`; Vergleich bricht bei < 640 logischen
    Punkten Breite um. Desktop-Verbesserung markiert: leere Liste schließt die Lupe.
36. **Fehlende/offline Bilder in der Lupe** werden nicht übersprungen (N6 A71: sie bleiben sichtbar),
    nur der Editor überspringt sie (N6 A65); „Bild i von n“ bleibt gleich dem Raster.
37. **„In der Lupe 1:1 prüfen“** öffnet die Lupe gezoomt am Ausschnitt-Mittelpunkt des Editors, Esc
    kehrt in den Editor zurück; Liste = `display_ids`, sonst nur dieses Bild.
38. **Batch-Rückgängig**: „Katalog-Änderung“ = Edit-Revision oder Entfernen, nicht Meta; Datensatz im
    Katalog (überlebt Neustart); nur Lumens eigene `.lumen` (SHA-256 gleich) wird beim Zurück zu „kein
    Edit“ gelöscht.

## Offen für den Builder

Entscheidet der Builder und trägt es im N7-Ledger ein:
- Modulschnitt in `app/lumen/src/loupe/` und Namen der neuen Befehle (Präfixe wie oben).
- Ob `scope` in `BINDINGS` eine Menge (Bitmaske) wird oder Lupen-Zeilen doppelt stehen (Verhalten
  gleich, Hilfe-Test bleibt).
- Genaue Abstände, Farben und Schatten von Kopfzeile/Leiste/Abzeichen (Theme N3).
- Ob `lumen-loupe-open` ein eigener Thread ist oder der N3-Loader einen zweiten Platz bekommt (Verhalten
  wie oben: ein Decode zugleich, Priorität, Abbruch).
- Format des Upload-Puffers der Kachel (wie N2 `uploadRgb16Texture`, RGB16F in Streifen oder RGBA16F).
- Ob `catalog-batch` ein `lumen-bench`-Unterbefehl oder ein criterion-Bench ist (Gate-Fähigkeit muss
  bleiben).

## Reihenfolge (für den Plan)

0. **Voraussetzungen prüfen**: N5 gemergt (Felder in `edit-groups.json`/`Adjustments`, N5-Gates grün),
   N6-Bausteine vorhanden (`BINDINGS` mit `scope`, `shortcut_gate`, `upsert_edit`, `pending_writes`,
   `thumbs.sqlite`, `GpuScheduler`, `--selftest-catalog`); sonst stoppen und melden.
1. **Messung (Wegwerf)**: `prefetch_render_ms`, `prefetch_render_denoise_ms`, `zoom_tile_ms`,
   `zoom_tile_denoise_ms` (R 6 MP), `sharpness_ms` samt Kalibrierung `K_EDGE`/`MIN_EDGE_FRACTION`/
   Heatmap-Skala am Korpus und die GPU-Spitze im Zoom mit einer provisorischen
   `ViewWindow`-Variante auf UHD 630 und 680M; Grenzen festlegen; > 25 % über Vorschlag oder
   OOM-Rückfall beim Gate-Set → Manuel.
2. lumen-core: `presets`, Default-JSON + Backend-Sync-Test, `batch`, `editor::defaults`
   (`default_edit_state`, `batch_base_without_edit`), `apply_profile_groups` + Vektoren.
3. lumen-catalog: Migration 002, Preset-CRUD, Seeding, `load_edit`/`upsert_edit` mit Revision,
   `apply_batch`.
4. lumen-gpu: `ViewWindow`, `Geo` 112 B, Paritätstests, Bench-Gates.
5. lumen-core: Tasten (Scope `Loupe`, `overlay`, Umschalt-Regel, Hilfe), `escape_step`, `loupe`,
   `compare`, `view_window`.
6. App: Esc-Stapel, `CommandEnv.surface`, Tastentabelle/Hilfe, `library-announce`-Platzierung.
7. App: Lupe (Cache, Live, Prefetch), dann Zoom, dann Vergleich, dann Schärfe-Overlay
   (`sharpness::measure`, Linsenfunktion nach `shared.wgsl`, Pass `sharpness-overlay`, Zoom-Maske).
8. App: Preset-Dialog, Schritt-Checkboxen, YAML (FileDialogPort), Suggestion-Banner.
9. App: Batch-Dialog, Toast, Rückgängig (O3 = b, inkl. `batch_undo`-Tabellen aus Migration 002),
   Editor-Abzeichen „Vorschau“ + `builtin.view.loupe_1to1` (O4 = a).
10. `LUMEN_DIAG=loupe`, Windows-Check, Selbsttest-Schritt, Abnahme.

## Nachtrag N7-Plan (Umsetzung, 2026-12-16)

Was die Umsetzung (Plan `docs/superpowers/plans/2026-12-05-n7-loupe-presets.md`, Ledger
`docs/superpowers/plans/2026-12-05-n7-ledger.md`) gegenüber dieser Spec festgelegt oder geändert hat. Bei
Widerspruch gilt dieser Nachtrag.

### Builder-Rulings 1–20 (Plan, Manuel kann überstimmen)

1. **Enter in der Bibliothek ist immer aktiv** und öffnet die Lupe (`builtin.library.loupe_open`), auch bei
   ausgeschalteten Einzeltasten. In N6 lief Enter noch durch die Einzeltasten-Sperre (N6 A56, Tastentabelle);
   die Behauptung dieser Spec, das sei schon N6-Regel, stimmte nicht. N7 hebt die Sperre auf (Test
   `enter_immer_auch_ohne_einzeltasten`).
2. Der Tasten-Ereignistyp heißt weiter **`KeyEvent`** (`editor/keys.rs`), nicht `KeyInput` (das ist der
   DOM-Typ des Orakels `library::keys`).
3. `scope` ist eine Menge: `Binding.scopes: ScopeSet` (Bitmaske `GLOBAL|EDITOR|LIBRARY|LOUPE|COMPARE`) statt
   Doppelzeilen.
4. `lumen-loupe-open` (Decode) und `lumen-loupe-prep` (Upload, sigma, Kachel-Schnitt, Neuaufbau der Editor-GPU)
   sind eigene Threads, keine Plätze im N3-Loader; `Loader`/`prepare_tx` bleiben privat.
5. Kachel-Upload wie N2: Fenster als eigenes `Rgb16Image` aus `Full` bzw. seit Task 16 per
   `SourceTexture::upload_window` in 4-MiB-Streifen ohne Ausschnitt-Kopie; `PrepareJob::Tile { generation, full,
   r: RenderRef, thresholds }`; `PrepareJob::Proxy.proxy` ist `Arc<Rgb16Image>`.
6. Renderer-Slots `RenderSlot { Editor, Loupe(u8), Tile }`, ein `Developer`, Freigabe je Quelle über
   `Developer::evict_source(source_id)`.
7. **Entfallen** (Rebase auf N8): kein eigener Kachel-Pfad für sigma, `render_uncached_ref` nimmt die
   Entrauschen-Stufen aus `RenderRef.src_size`.
8. **`apply_batch(ids, preset: PresetId, groups)`** statt `apply_batch(…, base_for: impl Fn)`: der Writer lädt
   Preset und Basis selbst (Closures können nicht an den Writer-Thread).
9. Katalog-API asynchron wie N6 (`req: u64`, Antworten als `CatalogEvent`); testbar sind die synchronen
   Kernfunktionen auf `Connection`/`Transaction`.
10. **`sidecar_written` kennt die Revision**: `PendingWrites { sidecar: Vec<(ImageId, PathBuf, ImageEditState,
    i64)> }`, `Catalog::sidecar_written(id, revision, sig, saved_at)`; veraltete Datei → `CatalogEvent::
    SidecarObsolete { id, photo, sha256 }`, die App löscht sie nur bei gleicher SHA-256 und erst bei ruhendem
    Autosave (vorgemerkt in `pending_deletes`); passende Revision mit Undo-Datensatz setzt `new_sidecar_sha256`.
11. Grenzregel Task 1: Grenze = max(Vorschlag, schlechtester p95 aufgerundet – **unter 5 ms auf 0,1 ms**, ab 5 ms
    auf 5 ms), höchstens Vorschlag × 1,25, sonst Stop.
12. `batch_apply_1000_ms` erst in Task 16 gemessen (braucht Migration 002), gleiche Regel.
13. `catalog-batch` ist ein `lumen-bench`-Unterkommando; `ci.sh` ruft es nach dem N6-Katalog-Gate.
14. **`DefaultPresets` mit Version**: `default_presets() -> &'static DefaultPresets { version, presets }`,
    Felder `String`, einmal per `OnceLock` aus der JSON; `DefaultPresets::from_json` für Tests.
15. **Zoom fehlender Bilder**: fehlende/offline Bilder mit Cache-Bild (400/1600/Kamera-Vorschau) lassen sich
    zoomen, hochskaliert mit „Datei fehlt – 1:1 der Vorschau“ bzw. „Original nicht verfügbar – 1:1 der
    Vorschau“, kein Decode; ohne Bild „Keine Vorschau zum Zoomen“.
16. **`is_raw` statt Formatstring**: `default_edit_state(is_raw, …)`, `batch_base_without_edit(is_raw, …)`;
    App aus `SourceFormat::Raw(_)`, Writer aus `images.format LIKE 'raw:%'` (`NULL` = nicht RAW).
17. **Esc-Stapel** `escape_step(&EscInput) -> EscStep`: ClosePopup → ClosePanel → LeaveZoom → CloseOverlay
    (Lupe, Vergleich, Preset-/Batch-Dialog) → CloseModal → EndPicker → LeaveCrop → ClearSelection → Nothing;
    einzige Esc-Regel in `app.rs`/`input.rs`.
18. Batch-Rückgängig-Status läuft auf dem Writer (`batch_undo_status`, prüft und löscht einen ungültigen
    Datensatz in einer Transaktion).
19. Gültigkeit des Rückgängig-Datensatzes: ungültig bei `edits.revision ≠ new_revision`, fehlender `edits`-Zeile
    oder falscher Item-Zahl; jede Stelle, die eine `edits`-Zeile löscht (heute `HashVerdict::Drop`), löscht in
    derselben Transaktion `batch_undo_items` des Bildes.
20. Kein Debug-Schalter für die Default-JSON; „Test-JSON `version: 2`“ deckt der Test
    `geaendertes_default_bleibt_bei_version_2` ab.

### Weitere Abweichungen und Festlegungen

- **Zoom über die N8-Naht statt `ViewWindow`**: Kachel = `RenderRef { src_size, window: source_window(…),
  out_size, out_tile }` + `Developer::render_uncached_ref`; der Abschnitt „lumen-gpu im Detail: Quellausschnitt
  (`ViewWindow`)“ ist damit überholt. Kachelplan `lumen_core::editor::view_window::zoom_tile_plan`.
- **testbox-Ordner** `~/work/lumen-n6` statt `~/work/lumen-n7`.
- **Lupe liest Edits über `Catalog::read_edit`** → `CatalogEvent::EditRead` auf `lumen-catalog-read`; N6
  `load_edit` bleibt für den Editor.
- **`request_thumb_slot`** statt `Target::Thumb` (Vorschaubild auffrischen aus einem Platz).
- **`batch_undo_items.prev_hash` / `new_sidecar_sha256` als `BLOB(32)`** (wie `edits.edit_hash`), `presets.id`
  mit AUTOINCREMENT (N6 A66, nie wiederverwendet).
- **Contract-Vektoren** = 12 Endpoint-Fälle in `backend/tests/test_batch_vectors.py` (echter
  `POST /presets/{id}/apply`), gegen `desktop/crates/lumen-catalog/tests/fixtures/batch_vectors.json` (Drift-Gate in
  `ci.sh`), statt „dieselben Eingaben wie `backend/tests`“.
- **Threads**: Schärfemessung läuft auf eigenem Thread **`lumen-loupe-sharp`**, nicht „CPU in `lumen-prepare`“
  (Abschnitt „Messverfahren“); die Smart-Suggestion-Statistik rechnet der Kurzläufer **`lumen-suggest`** aus einem
  eigenen Readback-Puffer (`request_stats_readback`), nicht `lumen-prepare` (Auto-Ton/Pipette teilen sonst einen
  Puffer). Schneiden/sigma der Lupe laufen auf `lumen-loupe-prep`. `lumen-trim` (Kurzläufer) gibt beim Schließen von
  Lupe/Vergleich Speicher an das System zurück.
- **Beschädigte Preset-Zeile**: Löschen **und YAML-Export** (Rohtext) sind erlaubt, um die Daten zu retten; Text
  „Preset beschädigt – nur Löschen und YAML-Export möglich“ (Tabelle „Fehlerbehandlung“ angepasst).
- **Neue Texte** Batch: „Das Preset gibt es nicht mehr oder es ist beschädigt.“ und „Preset nicht gefunden.“
  (Manuel 2026-12-05).
- **Neuer Hilfe-Abschnitt „Vergleich“** (neben „Bibliothek“ und „Editor“, Test-IDs `shortcut-section-*`).

### Schärfe-Overlay: Kalibrierung und Abweichungen

- Konstanten (Task 1, Korpus): `K_EDGE` = 7,0 (gepooltes reines Rauschen auf ISO-12800-Niveau 0,011–0,019 %),
  `SIGMA_FLOOR` = 1,0 8-Bit-sRGB-Stufe (je Klassenmitte linearisiert), `MIN_EDGE_FRACTION` = 0,02, `HEAT_LO` = 3,1,
  `HEAT_HI` = 5,0 (Heat-Median Z6III 4,99, Z6III mit Gauß σ 2 3,13), Block 64 px, `SOBEL_NOISE_GAIN` =
  sqrt(6(4 − π)) ≈ 2,2695. Testdateien scharf `Nikon_Z6III_lossless.NEF`, unscharf `Nikon_1_S2_portrait.NEF`.
  Die Heat-Skala ist eng (viele Korpusbilder unter `HEAT_LO`), Alternative Blockperzentile liegt bei Manuel.
- Kantenmaske `R8`: 0 nichts, `EDGE_RAND` 1 = dunkler 1-px-Rand (auf der CPU vorgerechnet, Manuel 2026-12-15),
  2..=255 Stärke; der Kanten-Pass liest einen Texel.
- Signaturen: `measure(img, noise, edges_long_edge)` statt `measure(img, noise)`, `heat: Vec<f32>` statt
  `Vec<f16>`; Kachelmaske `measure_tile(img, window, &Thresholds)`.
- **Blättern mit Overlay = 0 Overlay-Pässe**: das Overlay entsteht beim Vorab-Entwickeln des Nachbarn (strenger
  als „Texturtausch + ein Overlay-Pass“).
- JPEG-Testquelle (`jpeg_nur_kanten`) wird aus einem Korpus-RAW (`Nikon_D7100.NEF`, Q90) erzeugt, der Korpus hat
  kein JPEG. Bei glatten JPEG-Quellen zeigt das Kanten-Overlay Blockkanten (Hinweis an Manuel).
- Parität Kachel gegen Ausschnitt nach N8-Regel (Anteil Werte > 1/255, Naht je Kachelkante), nicht „max 1/255“.
- `zoom_tile_ms` enthält `measure_tile`; `sharpness_tile_ms` wird getrennt nur berichtet.

### Gemessene Grenzen (Task 1, Ruling 11; Manuel 2026-12-15)

| Gate | testbox | reference |
|---|---|---|
| `prefetch_render_ms` | 40 (Vorschlag 25, Manuel angehoben) | 40 (Vorschlag 12, Manuel angehoben) |
| `zoom_tile_ms` | 250 | 150 (über Vorschlag 120) |
| `zoom_tile_denoise_ms` | 700 | 350 |
| `sharpness_ms` | 150 | 95 (über Vorschlag 80) |
| `sharpness_overlay_ms` (Kanten, warmer Einzelpass nach Vorarbeit) | 1,7 (über Vorschlag 1,5) | 0,8 |
| `sharpness_tile_ms` | Bericht (Manuel 3b; Spec-Wert 30 passt nicht zur Messung, testbox 53–66 ms, Ledger Task 18) | Bericht |
| `batch_apply_1000_ms` (`catalog-batch`) | 1 500 | 600 |
| `ZOOM_PEAK_MB` (GPU-Delta ab Lupe) | 607 | 607 |

### Umsetzung Task 16 (Messung, Speicher, Upload)

- **Allokator** `lumen_raw::alloc`: `configure()` setzt die glibc-mmap-Schwelle fest auf 16 MiB (nur glibc) als erste
  Zeile in `main` von App **und** `lumen-bench` (Gates messen die ausgelieferte Konfiguration); `trim()`
  (`malloc_trim(0)`) nach jedem vollen Decode und beim Schließen von Lupe/Vergleich. Ursache war der dynamische
  Anstieg der mmap-/Trim-Schwelle, der 1–32-MB-Puffer in den Arenen hielt.
- **Editor-Sitzung gibt `Full` ab**, solange Lupe oder Vergleich offen sind (Budget-Tabelle „Lupe“ ergibt 850 MB nur
  ohne Sitzungs-`Full`); Übergabe an die Lupe ohne Kopie, zurück dasselbe `Arc` oder Neu-Decode im Hintergrund.
  `LUMEN_DIAG=loupe` mit ruhender Editor-Sitzung: `cpu_peak_mb` 738 MB (< 850).
- **Upload unorm16 → Half per F16C** (Laufzeiterkennung, Rundung zum Ungeraden, bitgleich zur LUT für alle 65 536
  Werte, LUT als Rückfall). Ursache der `prefetch_render_ms`-Ausreißer: intel_pstate/HWP senkt den Kerntakt nach dem
  GPU-Warten auf ~2 GHz (Umrechnung 21–23 statt 7,5 ms); Werkzeug `lumen-bench upload-trace`.
- **Overlay-Pass** optimiert (Ausgabetextur je Platz wiederverwendet, Bindungsgruppen gecacht, Heatmap ohne Division):
  testbox Kanten 1,67 ms schlechtester von 5 (Grenze 1,7).
- **Raster/Liste** werden unter offener Lupe/Vergleich nicht gezeichnet (`ui_cpu_p95_ms` 4,45 → 1,55 ms).
- Neue Diagnose `lumen-bench loupe-mem`; Selbsttest `--selftest-catalog` mit Schritten `presets_default`, `lupe`,
  `batch_applied` und Feldern `loupe_tile_hash`, `presets_default`, `batch_applied`, `batch_sidecars`.
- Windows (Task 17): 175 Testbinaries, `PFLICHT_TESTS` um 25 N7-Binaries erweitert, `GESAMT FAILED=0`.

### Zweitmeinung

Mammouth `mm-zweit` (Task 18): kein Ergebnis (Budget vermutlich leer), abgebrochen; ersetzt durch das
Mehragenten-Abschluss-Review (Ledger Task 18).

## Anhang A · Default-Presets (Werte aus `backend/app/auth.py:39-245`)

Spalten: Bel = exposure, Kon = contrast, Lic = highlights, Sch = shadows, Wei = whites, Schw = blacks,
Tmp = temperature, Tnt = tint, Vib = vibrance, Sat = saturation, Shp = sharpness, NR = noiseReduction,
HLR = highlightRecovery, LK = localContrast. Nr. 1–10 setzen nur die zehn Grundregler (Shp/NR/HLR/LK
fehlen → 0); nicht genannte Felder fehlen in der JSON und werden beim Lesen normalisiert
(`noiseReductionColor` 0, `noiseReductionDetail` 0,5).

| # | Schlüssel | Name | Bel | Kon | Lic | Sch | Wei | Schw | Tmp | Tnt | Vib | Sat | Shp | NR | HLR | LK |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | neutral | Neutral | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | – | – | – | – |
| 2 | punchy | Punchy | 0 | 0.30 | 0 | 0.15 | 0 | -0.10 | 0 | 0 | 0.40 | 0 | – | – | – | – |
| 3 | soft-mood | Soft Mood | 0 | -0.15 | -0.30 | 0.20 | -0.10 | 0.10 | 0.05 | 0 | -0.10 | 0 | – | – | – | – |
| 4 | bw-prep | Schwarzweiss-Vorbereitung | 0 | 0.20 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | -1.0 | – | – | – | – |
| 5 | portrait | Portrait | 0 | 0.10 | -0.20 | 0.20 | -0.05 | 0.05 | 0.05 | 0 | 0.20 | 0 | – | – | – | – |
| 6 | landscape | Landschaft | 0 | 0.25 | -0.35 | 0.30 | 0.15 | -0.10 | -0.05 | 0 | 0.40 | 0.10 | – | – | – | – |
| 7 | city | Stadt | 0 | 0.30 | -0.20 | 0.15 | 0.10 | -0.15 | -0.10 | 0 | 0.10 | -0.05 | – | – | – | – |
| 8 | nature | Natur | 0 | 0.20 | -0.25 | 0.25 | 0.05 | -0.05 | 0 | 0 | 0.45 | 0.05 | – | – | – | – |
| 9 | animals | Tiere | 0 | 0.20 | -0.20 | 0.20 | 0.05 | -0.10 | 0.05 | 0 | 0.25 | 0 | – | – | – | – |
| 10 | sport | Sport | 0 | 0.35 | -0.25 | 0.10 | 0.10 | -0.20 | 0 | 0 | 0.30 | 0.05 | – | – | – | – |
| 11 | macro | Macro | 0 | 0.15 | -0.15 | 0.10 | 0 | -0.05 | 0 | 0 | 0.20 | 0 | 0.30 | 0.10 | 0 | 0.30 |
| 12 | astro | Astro | 0 | 0.30 | -0.40 | 0.50 | -0.10 | -0.15 | -0.15 | -0.05 | 0.25 | 0 | 0 | 0.40 | 0 | 0.20 |
| 13 | food | Food | 0.10 | 0.15 | -0.20 | 0.20 | 0.05 | -0.05 | 0.10 | 0 | 0.30 | 0.05 | 0.10 | 0 | 0.20 | 0.20 |
| 14 | wedding | Hochzeit | 0.05 | 0 | -0.30 | 0.25 | -0.10 | 0.05 | 0.05 | 0 | 0.15 | 0 | 0 | 0.10 | 0.40 | -0.10 |
| 15 | indoor | Innen | 0.20 | 0.10 | -0.10 | 0.30 | 0 | -0.05 | 0.05 | 0.05 | 0.10 | 0 | 0 | 0.20 | 0 | 0 |
| 16 | concert | Konzert | 0 | 0.40 | -0.30 | 0.05 | 0.10 | -0.30 | -0.05 | 0 | 0.40 | 0.10 | 0.10 | 0.20 | 0.30 | 0.20 |
| 17 | beach | Strand | 0 | 0.15 | -0.30 | 0.10 | -0.10 | -0.05 | -0.05 | 0 | 0.30 | 0 | 0.10 | 0 | 0.30 | 0.10 |
| 18 | snow | Schnee | -0.15 | 0.10 | -0.20 | 0.20 | -0.25 | 0 | -0.10 | -0.05 | 0.10 | 0 | 0.05 | 0.10 | 0.40 | 0.10 |
| 19 | autumn | Herbst | 0 | 0.20 | -0.20 | 0.20 | 0 | -0.05 | 0.10 | 0.05 | 0.40 | 0.10 | 0.10 | 0 | 0 | 0.20 |
| 20 | architecture-detail | Architektur-Detail | 0 | 0.25 | -0.15 | 0.15 | 0.05 | -0.10 | -0.05 | 0 | 0 | -0.05 | 0.20 | 0 | 0 | 0.40 |

Maßgeblich ist `auth.py`; der Backend-Sync-Test prüft die JSON gegen die Python-Liste, nicht gegen
diese Tabelle. Ob ein Feld in `auth.py` ausdrücklich mit 0 steht oder fehlt, übernimmt die JSON genau so.
