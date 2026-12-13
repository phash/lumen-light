# Lumen Desktop · N4 Geometrie und Masken

Stand: 2026-12-01 · Branch `feat/desktop-n4` (= `main` nach dem N3-Merge,
`fd5e4cc`) · Meilenstein N4 aus
`docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` („Desktop-Spec“,
Zeile 506: „Geometrie und Masken: Crop, Begradigen, Auto-Straighten,
Linse/TCA/Vignette, 4+4 Masken mit Overlays“). Grundlage: N3
(`docs/superpowers/specs/2026-11-30-n3-editor-ui-design.md`, im Folgenden
„N3-Spec“; Plan und Ledger `docs/superpowers/plans/2026-11-30-n3-editor-ui.md`,
`...-n3-ledger.md`), N2-Ledger, Plugin-Spec
`2026-11-28-plugin-system-design.md` („Plugin-Spec“).

Diese Spec soll reichen, um N4 ohne Rückfrage bei Manuel zu planen und zu bauen.
Wo der Web-Editor das Verhalten festlegt, ist er das Orakel; die Zeilenangaben
beziehen sich auf `fd5e4cc`. Pfade ohne Präfix unter `frontend/src/` sind
Web-Quellen, `desktop/…` die Rust-Seite. Wo diese Spec bewusst vom Web abweicht,
steht es ausdrücklich da und ist unter „Entscheidungen des Spec-Autors“
aufgeführt.

## Intent und Warum

Mit N3 lässt sich ein Foto in Ton und Farbe bearbeiten, aber nicht gerade
rücken, nicht beschneiden, nicht lokal aufhellen. Genau das sind die Handgriffe,
die Amateure nach Belichtung und Weißabgleich als Nächstes suchen: schiefer
Horizont, störender Rand, zu heller Himmel, Gesicht im Schatten. Solange sie
fehlen, bleibt jede Bearbeitung mit Lumen Desktop unvollständig, und wer im Web
schon Masken oder Zuschnitt gesetzt hat, sieht sie in der App nicht (heute
nur das Banner „noch nicht unterstützt“, `session.rs:234`).

N4 schließt diese Lücke mit **Gleichstand zum Web-Editor**: Crop mit
Seitenverhältnis, Begradigen samt Automatik, Objektivkorrektur mit den
Lensfun-Profilen, 4 lineare und 4 radiale Masken mit Overlays und Masken-Panel.
Nichts davon ist neu erfunden; die Mathematik liegt bereits vektorgeprüft in
`lumen-core` (`transform.rs`, `mask.rs`, `lens.rs`, `lens_profile.rs`,
`auto_straighten.rs`). N4 baut die GPU-Stufen, das Editor-Verhalten und die
Bedienung.

Zweitens legt N4 das **Fundament für Pixelmasken** (Manuel, Option c): Eine
spätere KI-Maske (Motiv, Himmel, Person) liefert eine Abdeckungs-Textur pro
Maske. Maskendarstellung, GPU-Layout, Begleitdatei und Editor-Zustand werden in
N4 so geschnitten, dass diese Art ohne Umbau dazukommt. N4 selbst liefert nur
linear und radial.

Drittens bleibt das Produktversprechen „Geschwindigkeit vor Funktionsumfang“
hart: `core_p95` < 8 ms auf der UHD 630. N4 bringt pro Pixel Verzeichnung,
Vignette, TCA und bis zu acht Maskenfaktoren. Die Leistungsstrategie ist
deshalb ein eigener Teil dieser Spec, mit Zahlen und einer festen Reihenfolge
von Gegenmaßnahmen.

## Ziele

1. **Crop** wie im Web: Crop-Modus (Knopf, Taste `R`, Esc), Rahmen mit acht
   Griffen und Verschiebefläche, Drittel-Raster, Abdunklung außen,
   Seitenverhältnis Frei/1:1/3:2/4:3/16:9, Tastatur-Schubsen. Ausgabegröße =
   `crop_output_size` (Histogramm, Pipette, Auto-Ton/-WB lesen das beschnittene
   Bild).
2. **Begradigen** per Regler (±10°, Schritt 0,001 rad) und **Auto-Straighten**
   (Analyse des entwickelten Bildes, additiv, Schwelle 0,15).
3. **Objektivkorrektur**: Verzeichnung, Vignettierung, TCA Rot/Blau als GPU-Stufen;
   **automatische Profilwahl** aus Kamera-Make/-Modell und Brennweite beim
   Öffnen eines RAW (18 Profile aus `infra/lensfun/profiles.json`), Status
   „auto“/„manuell überschrieben“.
4. **Masken**: bis zu 4 lineare + 4 radiale, je vier lokale Werte (Belichtung,
   Kontrast, Sättigung, Temperatur) und Übergang; Werkzeugleisten-Gruppe 2,
   Maskenliste, lokales Panel, Overlay mit Griffen für die gewählte Maske,
   Undo wie im Web.
5. **Mask-Fundament (c)**: generisches Masken-Slot-Layout auf der GPU mit
   Bereichen je Maskenart und reservierter Raster-Bindung, `MaskShape` als
   einzige Stelle der Art, Begleitdatei erkennt künftige Maskenarten als
   „neuere Version“ statt als „defekt“.
6. **Goldens**: 7 neue Sets für Geometrie, Linse und Masken; **70 Vergleiche**
   statt 56, grün auf anv, llvmpipe, radv und DX12-WARP.
7. **Leistung**: `core_p95` < 8 ms auf der UHD 630 für das N3-Set, eigenes
   hartes Gate `edit_p95` < 8,8 ms für `FRAME_EDIT` (Objektivprofil + 1 Verlauf
   + 1 Radial; Manuel 1b, +10 % Toleranz seit Manuel E2 = A), hartes Gate `heavy_p95` < 9,6 ms (4+4 Masken, Linse,
   TCA auf dem vollen Proxy, 8 ms + 20 % Toleranz; Manuel 2b) und hartes Gate
   `heavy_drag_p95` < 8 ms (dasselbe auf dem Drag-Proxy, Masken-Wirkungs-Textur
   in jedem Frame neu gerendert). Masken wirken über eine gecachte
   Masken-Wirkungs-Textur (Manuel E2 = A, Abschnitt „Masken-Wirkungs-Textur“).
8. **Test-IDs** = Web-`data-testid`-Namen für alle neuen Elemente, deutsche UI
   mit echten Umlauten, AccessKit für Overlay-Griffe.
9. `pending_features` meldet Masken, Crop und Linse nicht mehr; die Banner-Texte
   `PENDING_MASKS`, `PENDING_CROP`, `PENDING_LENS` entfallen.
10. `make -C desktop ci` grün; `ci.sh` grün bis auf die in N3 bekannten Punkte.

## Nicht-Ziele (N4)

- **KI-Masken** (Motiv, Himmel, Person) und jede andere Raster-/Pixelmaske,
  auch Pinselmasken. Sie werden ein **eigener späterer Meilenstein
  („KI-Masken“, nach N9, Manuel 3b)**. N4 baut nur
  die Nahtstellen (Abschnitt „Raster-Naht“).
- Maskenfunktionen, die das Web nicht hat: Invertieren, Ein/Aus je Maske,
  Umbenennen, Umsortieren, Duplizieren, Maske löschen per Entf-Taste,
  Masken-Overlay-Einfärbung („rote Folie“), mehr als vier lokale Werte.
- Manuelle Auswahl eines Objektivprofils (das Web hat keine; nur Automatik und
  Regler). Objektivnamen aus `RawMeta.lens` (Profile kennen keine Objektive).
- Lensfun-Stützstellen-Interpolation, TCA-Werte aus Profilen (G4, Backlog).
- Automatisches Beschneiden der Ränder beim Drehen („Constrain to image“),
  Perspektive/Upright, Spiegeln, 90°-Drehung.
- Speichern des Seitenverhältnisses (bleibt Sitzungszustand wie im Web).
- Export und Vorschaubilder (N8, N6); N4 legt nur die Regel der Ausgabegröße
  fest (siehe „Export, Vorschau“).
- `applyMasks` und `applyProfileGroups` (Presets, Profile, N7).
- Schärfen, Rauschminderung, lokaler Kontrast, Lichterrettung (N5); ein
  separater Geometrie-Pass (gehört zu N5, siehe Ansätze).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es läuft)

- Ein Golden mit Geometrie oder Masken weicht ab, oder ein bestehendes der 56
  Vergleiche wird rot.
- `core_p95` reißt auf der UHD 630 die 8 ms, oder die Grenze wird gelockert,
  oder das Frame-Set wird verkleinert, um sie zu halten.
- Das N3-Frame-Set (ohne Masken/Linse) wird durch N4 langsamer, weil der Shader
  mehr Register braucht (SIMD16 → SIMD8, Spills).
- Eine im Web gesetzte Maske, ein Crop oder eine Linsenkorrektur geht beim
  Öffnen in der App verloren oder wird anders gerendert.
- Eine Begleitdatei einer späteren Version (Rastermaske) wird als „defekt“
  nach `.bak` verschoben und überschrieben.
- Die Begleitdatei wird beim bloßen Öffnen geschrieben, weil die
  Profil-Automatik den Zustand ändert.
- Der Crop-Rahmen zeigt einen anderen Ausschnitt als den, der nach „Crop
  fertig“ übrig bleibt.
- Ein Ziehen am Overlay ruckelt, oder Arbeit (Readback, Pipeline-Bau,
  Texturneuanlage) hängt an `ui()`.
- Die Seitenleiste bekommt Platzhalter für die KI-Masken.

## Rahmenbedingungen

- Alles aus der N3-Spec gilt weiter (Versionen gepinnt, Lizenzen,
  Plattformen, TDD, Sprache, Datendateien per `include_str!` bis N9). N4 braucht
  **keine neue Crate-Abhängigkeit**; egui zeichnet gestrichelte Linien und
  Polygone selbst (`Shape::dashed_line`, `Shape::convex_polygon`/`Path`).
- **Leistung:** `core_p95` < 8 ms auf dem vollen Proxy auf jeder unterstützten
  GPU, durchgesetzt auf der UHD 630 (testbox) von `lumen-bench` in `ci.sh`
  (tb-ci). Stand N3: 7,42 ms (7,4–7,9 ms, Ledger N3 :622), Spielraum also
  0,1–0,6 ms. **Reißt N4 die Grenze, ist das ein in N4 zu behebender Fehler;
  die Grenze und das Frame-Set werden nicht gelockert** (Manuel).
- **Drag-Proxy** existiert (N3, Ruling 8) und wird für alle neuen Zieh-Gesten
  mitbenutzt.
- **Keine Arbeit an `ui()`**: Readbacks, Pipeline-Varianten, Texturneuanlage
  und Profilsuche laufen in `logic()` bzw. auf Hintergrund-Threads
  (egui-Gotcha KWin/DPMS, CLAUDE.md).
- **Begleitdatei bleibt der Bearbeitungsspeicher**, Format Version 1
  unverändert; Masken im `editState` im heutigen Wire-Format (`PresetMask`).
- **Test-IDs** = Web-`data-testid`-Namen als AccessKit-`author_id`; UI-Texte
  deutsch mit echten Umlauten; Code-Kommentare und Testnamen deutsch ohne
  Umlaute.
- Rust 1.100.0, wgpu 30.0.2, egui/eframe 0.37.0 wie N3.

## Ansätze

### GPU-Leistung

Grundlage der Zahlen: N3-Ledger Task 9 (UHD 630, Z6III-Proxy 2560×1706,
419 Befehle SIMD16, keine Spills): ein Shader-Befehl je Pixel kostet etwa
0,02–0,035 ms je Frame. Alles statisch geschätzt; Task 1 des Plans misst nach
(siehe „Leistungsplan“).

| Ansatz | Kurz | Masken 1+1 | Masken 4+4 | Bewertung |
|---|---|---|---|---|
| A · Web 1:1 portiert | Schleifen wie `shaders.ts:285-306`, Division je Pixel, Uniform-Zweige | +0,8–1,4 ms | +3–5,5 ms | reißt das Gate sicher |
| **B · Koeffizienten + Varianten** | CPU rechnet je Maske Koeffizienten (keine Division im Shader, ~8 Befehle statt ~19), lokale Werte als `vec4`, Masken mit lokalen Werten 0 fallen beim Packen weg; WGSL-`override`-Varianten `MASK_STAGE`/`TCA_STAGE` | +0,3–0,5 ms | +1,3–2,2 ms | **gewählt**; N3-Frame-Set bleibt innerhalb der Golden-Toleranz gleich (nicht bitgleich: `v_uv` kommt künftig interpoliert aus dem Vertex-Shader statt `pos.xy/target_size`, das kann einige ulp abweichen) und gleich schnell; bytegleich sind nur die Varianten untereinander |
| C · Δ-Feld je Frame | eigener Pass schreibt Σ mᵢ·localᵢ in jedem Frame in eine RGBA16F-Textur, Develop liest sie per `textureLoad` | +0,9–1,2 ms (Bandbreite 35 MB/Frame) | +0,9–1,2 ms | **ersetzt durch C′** (Manuel E2 = A): je Frame neu gerendert lohnt es erst ab ~5 Masken |
| **C′ · Masken-Wirkungs-Textur (gecacht)** | wie C, aber der Pass läuft nur, wenn Masken, Crop/Begradigen, Raster-Geometrie oder Zielgröße sich ändern; Develop liest je Pixel einen Wert | Reglerzug: Lesen ~0,1–0,4 ms statt ~1,1 ms Rechnen; Maskenzug: Pass + Lesen | Reglerzug wie 1+1; Maskenzug auf dem Drag-Proxy | **gewählt ab Task 10** (Manuel E2 = A, 2026-12-02); Entwurf in „Masken-Wirkungs-Textur“ |
| D · Geometrie-Pass | Crop/Rotation/Verzeichnung/TCA einmal in eine Textur | spart bei Reglerzügen mit Linse | — | ändert Nachbarschafts-Sampling der N5-Stufen gegenüber Web; **gehört zu N5** mit eigenem Ruling |
| E · Linear-Light-Quelle | −0,67 ms | — | — | bleibt abgelehnt (N3): mit N4 wird Zwischentexel-Sampling der Normalfall |

Kosten der übrigen N4-Stufen in B: Crop/Rotation ±0 (UV im Vertex-Shader;
Crop senkt die Pixelzahl), Verzeichnung ~0,1 ms, Vignette ~0,1 ms (beide nur
wenn ≠ 0, uniformer Zweig), TCA +0,3–1,0 ms (zwei zusätzliche Fetches, nur in
der Variante `TCA_STAGE`).

**Erwartung Gate-Frame-Set N4** (N3-Set + Profil `nikon-d7100-dx-wide` +
1 Verlauf + 1 Radial, siehe Leistungsplan): 7,42 + 0,2 + 0,4 ≈ **8,0 ms**.
Bei der im N3-Ledger (:58-60) gemessenen Streuung von ±0,4 ms zwischen Läufen
ist das ohne Gegenmaßnahmen ein Münzwurf oder rot. Der Plan rechnet deshalb von
Anfang an mit der Leiter der Gegenmaßnahmen, misst vor der UI-Arbeit und
zielt auf einen Abstand zur Grenze (siehe Leistungsplan, „Arbeitsziel“).
`FRAME_EDIT` steht als eigenes hartes Gate `edit_p95` < 8,8 ms im Bench
(Manuel 1b, +10 % seit E2 = A), `core_p95` bleibt das N3-Set.

**Nachtrag E2 (2026-12-02):** Die Leiter 1–5 hat `edit_p95` nicht unter 8 ms
gebracht (Ledger Task 9: schlechtester 9,21 / Mittel 8,89 ms). Die E2-Diagnose
im Ledger zeigt: Linse ≈ 0,44 ms rein ALU (Verzeichnung −0,7 und 1e-4 kosten
gleich, keine zusätzlichen Sends), Masken ≈ 1,1 ms in `FRAME_EDIT` (davon
0,6–0,7 ms Fixanteil der Masken-Variante), heavy-Masken ≈ 2,55 ms. Ein
Geometrie-Pass (Ansatz D) spart nichts (D-Hauptpass edit 9,92 ms Wand =
edit 9,89; der Pass selbst kostet 4,2 ms, bandbreitengebunden). Manuel hat
deshalb **E2 = A** entschieden: Masken-Wirkungs-Textur (C′), `edit_p95` mit
+10 % Toleranz.

### Masken-Fundament (Option c)

| Ansatz | Kurz | Bewertung |
|---|---|---|
| **1 · Art im Enum, generische Slots** | `MaskShape` bekommt später `Raster(…)`; GPU-Puffer mit festen Bereichen je Art, eine Schleife je Art, reservierte Textur-Bindung; Begleitdatei additiv über den `type`-Tag | **gewählt**: parametrische Masken bleiben bitgleich zum Web, neue Art = neue Variante + neue Schleife, `match` ohne `#[non_exhaustive]` zeigt jede Stelle |
| 2 · Alles als Raster | auch linear/radial vorab in Abdeckungs-Texturen rendern | einheitlich, aber 8 Texturen Speicher, Rundung weicht vom Web-Golden ab, jeder Griff-Zug = Neuberechnen |
| 3 · Trait-Objekte / Masken-Anbieter | `dyn MaskProvider` je Art | überdimensioniert, schwer in WGSL abzubilden, keine Plugins für Masken in v1 |

### Crop-Rahmen bei gedrehtem Bild

Das Web zeichnet den Rahmen im Crop-Modus mit den Source-UV-Werten direkt als
Anzeige-Koordinaten (`CropOverlay.tsx`: `left/top/width/height` = Crop in
Quell-UV, ohne die Drehung über die UV-Matrix zurückzurechnen). Das stimmt nur bei
Winkel 0 oder Crop-Mitte 0,5; bei 10° und Mitte 0,25 liegt der Rahmen bis zu
~4 % der Bildbreite neben dem späteren Ergebnis. Gewählt: **exakter Rahmen**
über eine Anzeige-↔-Quell-Umrechnung (siehe Crop), bei Winkel 0 bitgleich zum
Web (gleiche Vektoren). Alternative „Web-Eigenheit übernehmen“ verworfen
(Anti-Ziel: Rahmen ≠ Ergebnis).

## Architektur

### Übersicht

```
lumen-core                     lumen-gpu                        app/lumen
 transform.rs  (+crop_display)  params.rs  DevelopParams+Geo   ui/overlay/{crop,linear,radial}.rs
 mask.rs       (+Kind-Tabellen) masks.rs   MaskSlot-Packen     ui/mask_list.rs
 lens_profile.rs (+auto_lens)   pipeline.rs Bind 5/6/7,Varianten builtin_panels.rs (+geometry,lens,mask)
 auto_straighten.rs (+apply)    shaders/develop.wgsl             toolbar.rs (Crop, Gruppe 2)
 editor/actions.rs (+N4-Akt.)   shader.rs  Codegen Slots         commands.rs, keymap.rs
 editor/overlay.rs (neu, rein)  tests/goldens.rs (70)            render.rs (Zielgroessen)
 editor/keys.rs (R, Esc 4)                                       app.rs (Readback, Profil, before_dirty)
lumen-sidecar: read.rs (unbekannter Masken-type -> Newer)
tools/bench: Frame-Set + Heavy-Set      frontend: golden/sets.ts, harness.ts, scripts/vectors/editor_store.ts
```

### lumen-core

**`editor/actions.rs`** bekommt die Geometrie- und Masken-Aktionen (Tabelle
unter „Editor-Zustand und Undo“). Der Kopfkommentar `:7` („kommen mit N4/N7“)
wird auf „Presets/Profile kommen mit N7“ gekürzt.

**`transform.rs`** (neu, nur Rust, mit Unit-Tests; TS hat kein Gegenstück):

```rust
/// Rechteck des Crops in Anzeige-UV des Crop-Modus (Identitaets-Crop, Winkel).
/// Mitte = inverse Abbildung der Crop-Mitte, Breite/Hoehe unveraendert.
/// Darf bei Drehung teilweise ausserhalb [0,1] liegen (gueltiger Quell-Crop).
pub fn crop_display_rect(crop: &CropRect, angle: f64, aspect: f64) -> CropRect;
/// Verschiebung der Anzeige-Mitte -> Verschiebung der Quell-Mitte
/// (linearer Teil L = D^-1 R D von F). Bei angle = 0 die Identitaet.
pub fn display_delta_to_source(du: f64, dv: f64, angle: f64, aspect: f64) -> (f64, f64);
```

Herleitung: Im Crop-Modus bildet `F = uv_transform_matrix(IDENTITY, θ, a)`
Anzeige-UV auf Quell-UV ab, `F(p) = 0,5 + L·(p − 0,5)` mit `L = D⁻¹RD`. Der
Crop-Bereich ist `{c + L·δ}` mit `δ ∈ [±cw/2]×[±ch/2]`; in Anzeige-UV ist das
genau das achsenparallele Rechteck mit Mitte `F⁻¹(c)` und Größe `cw×ch`.
Verschiebt sich die Anzeige-Mitte um Δ, verschiebt sich die Quell-Mitte um
`L·Δ`. Bei `θ = 0` sind beide Funktionen die Identität (Test). Ein
`crop_from_display_rect` gibt es nicht: Gerechnet und geklemmt wird nur in
Quell-UV (Crop, „Ziehen“; Entscheidung des Spec-Autors 25).

**`mask.rs`** bekommt Tabellen je Art, damit spätere Arten nur eine Zeile
ergänzen:

```rust
impl MaskKind {
    pub const ALL: [MaskKind; 2] = [MaskKind::Linear, MaskKind::Radial];
    pub const fn max_count(self) -> usize;   // 4 / 4
}
pub fn count_by_kind(masks: &[MaskInstance], kind: MaskKind) -> usize;
```

`MaskShape` und `MaskKind` bekommen **kein** `#[non_exhaustive]`; jede
Verzweigung über die Art ist ein vollständiges `match` (Compiler zeigt beim
Hinzufügen von `Raster` jede Stelle).

**`lens_profile.rs`** bekommt den Lade-Helfer:

```rust
/// Profil-Automatik beim Oeffnen (Editor.tsx:806-816).
pub fn auto_lens(make: Option<&str>, model: Option<&str>, focal_len: Option<f64>)
    -> Option<(LensCorrection, &'static str /* profile id */)>;
```

**`auto_straighten.rs`** bekommt die Anwendungsregel als reine Funktion:

```rust
/// None = nichts tun (kein Ergebnis oder confidence < MIN_APPLY_CONFIDENCE),
/// sonst neuer Winkel = aktuell + angle_rad (Klemmen macht set_straighten_angle).
pub fn next_straighten_angle(current: f64, r: Option<&StraightenResult>) -> Option<f64>;
```

**`editor/overlay.rs`** (neu, rein, ohne egui): Griff-Positionen, Treffertest
und Zieh-/Tasten-Mathematik für Crop, Verlauf und Radial auf Basis von
`apply_uv`, `invert_uv_transform`, `update_crop_on_drag`, `nudge_delta`.
Eingang sind Bildschirm-Rechteck des Bildes, Zeigerposition in Pixeln und die
Matrizen; Ausgang sind Store-Aktionen als Daten (z. B.
`OverlayEdit::LinearPoint { id, which, uv }`). Die App ruft danach die Aktion.
So sind alle Overlay-Regeln ohne Fenster testbar.

**`editor/keys.rs`**: neue Befehls-IDs (siehe Tastenbelegung), `R` wird echte
Belegung (aus `RESERVED` entfernt; Test in `app/lumen/src/keymap.rs:211`
angepasst), `escape_step` bekommt den Parameter `crop_mode` und die Stufe
`LeaveCrop` nach `EndPicker`.

### lumen-gpu

**`DevelopParams`** (`params.rs:12`) wird erweitert:

```rust
pub struct DevelopParams {
    pub adjustments: Adjustments,
    pub bypass: bool,
    /// Crop (im Crop-Modus vom Aufrufer auf Identitaet gesetzt), Winkel, Linse.
    pub geometry: Geometry,
    /// Masken in Store-Reihenfolge; das Packen sortiert nach Art.
    pub masks: Vec<MaskInstance>,
}
pub struct Geometry { pub crop: CropRect, pub straighten_angle: f64, pub lens: LensCorrection }
```

`from_adjustments` bleibt (Geometrie Identität, keine Masken), damit alle
N2/N3-Aufrufer unverändert gelten; neu `with_geometry`, `with_masks`.
Seitenverhältnis und Zielgröße sind keine Parameter, sondern folgen aus der
Quelle: `aspect = src.width / src.height` (wie `aspectOf(r)`,
`Canvas.tsx`), `output_size(src_w, src_h, &params) = crop_output_size(src_w,
src_h, &params.geometry.crop)`. Hilfsfunktion `pub fn output_size(...)` in
`params.rs`, von App, Goldens und Bench gemeinsam genutzt.

**`render_to_rgba8`** (`pipeline.rs:370`) rendert in `output_size(...)` statt
fest in Quellgröße. Der bekannte `try_recv`-nach-`poll(wait)`-Wettlauf
(Ledger N3 :624) wird dabei behoben, weil N4 mehr GPU-Golden-Tests hat: nach
`poll(Wait)` `recv_timeout(10 s)` statt `try_recv` (Empfehlung N3-Ledger :625;
ein verlorener Callback darf nicht ewig blockieren), Zeitüberschreitung =
Fehler `ReadbackTimeout` (Entscheidung des Spec-Autors 18).

**Neue Module** `masks.rs` (Packen in `MaskSlot`, Abschnitt „GPU-Stufen“) und
die Varianten-Verwaltung in `pipeline.rs`.

**`shader.rs`** erzeugt zusätzlich ins Prelude: `MASK_SLOTS`
(= `MAX_LINEAR_MASKS + MAX_RADIAL_MASKS` = 8), `LINEAR_BASE = 0`,
`RADIAL_BASE = MAX_LINEAR_MASKS`. Snapshot des Prelude (insta) wird angepasst.

### lumen-sidecar

Nur `read.rs`: unbekannter Wert eines Diskriminators → `Newer` (Abschnitt
„Begleitdatei“). Format, Schema-Datei und Schreibweg bleiben.

### App (`app/lumen`)

- **`render.rs`**: Zielgrößen folgen `output_size`; Neuanlage der Ziele bei
  Größenwechsel (siehe „Ausgabegröße und Ziele“).
- **`app.rs`**: `DevelopParams` aus dem ganzen Zustand (Crop-Modus setzt Crop
  auf Identität); Render nur, wenn sich die Parameter seit dem letzten Render
  geändert haben (Crop-Ziehen im Crop-Modus ändert sie nicht); `before_dirty`
  bei jeder Änderung an Geometrie oder Linse (N3-Ledger :636);
  `ReadbackPurpose::AutoStraighten`; Profil-Automatik bei `Editable`.
- **`ui/viewport.rs`**: `ViewUi` bekommt `crop_mode: bool`, `aspect:
  AspectRatio` (beide nicht im Verlauf; `reset_for_new_image` setzt nur
  `crop_mode = false` wie `Editor.tsx:745`, `aspect` bleibt für die Sitzung);
  die Overlay-Ebene wird nach dem Bild und vor dem Vergleichs-Balken
  gezeichnet.
- **`ui/overlay/`**: `crop.rs`, `linear.rs`, `radial.rs` zeichnen und leiten
  Eingaben an `lumen_core::editor::overlay` weiter.
- **`ui/mask_list.rs`**: Maskenliste als fester Block der Seitenleiste (wie das
  Histogramm kein `PanelDesc`, Begründung unter Plugin-Nahtstellen).
- **`builtin_panels.rs`**: neue Panels `builtin.masks.local`,
  `builtin.geometry`, `builtin.lens` (7 Panels, Host-Felder `chrome`/`shown`,
  siehe „Seitenleiste“). Im Test `:469` fallen nur „Geometrie“ und „Objektiv“
  aus der Verbotsliste (und ein neuer Test verlangt sie in ihren Panels);
  „Detail“ und „Lichter retten“ bleiben verboten (N5), ebenso die
  N5-Regler-Prüfung `:473-481`.
- **`toolbar.rs`**: Crop-Knopf in Gruppe 1, Gruppe 2 Masken.
- **`session.rs`**: `PENDING_MASKS`, `PENDING_CROP`, `PENDING_LENS` und ihre
  Zweige in `pending_features` entfallen; das Banner bleibt für N5-Felder.

## Editor-Zustand und Undo

### Zustand

`EditorState` (`core/editor/state.rs:38`) trägt bereits alle Felder
(`masks`, `crop_rect`, `straighten_angle`, `lens_correction`,
`lens_profile_id`, `manual_lens_override` im Verlauf; `selected_mask_id`
außerhalb). N4 ändert die Struktur nicht. Crop-Modus und Seitenverhältnis sind
Ansichtszustand der App (`ViewUi`), wie im Web lokaler Komponentenzustand
(`Editor.tsx:481-482`).

### Aktionen (Port aus `store.ts`, exakte Semantik)

„Snapshot“ = `capture_before(aktueller Snapshot, now)` vor der Mutation, **auch
wenn sich nichts ändert** (wie `_snapshotBefore`); „bewacht“ = Snapshot erst
nach bestandenen Frühausstiegen. Alle Aktionen bekommen `now: Millis`.

| Aktion | `store.ts` | Verhalten |
|---|---|---|
| `set_crop_rect(r)` | 340 | Snapshot, `clamp_crop_rect(r, 0.05)` |
| `set_straighten_angle(a)` | 344 | Snapshot, Klemmen auf ±`MAX_STRAIGHTEN_RADIANS` (10°); NaN: wie TS (`Math.max/min` mit NaN → NaN; Rust über `lumen_core::js::{max,min}`, danach `normalized()` beim Speichern) |
| `set_lens_correction(partial, source)` | 353 | Snapshot; Felder aus `partial` (`Option` je Feld) über den aktuellen Stand, dann `clamp_lens`; `source = Manual` setzt `manual_lens_override = true`, `Auto` lässt es unverändert |
| `set_lens_profile(id: Option<String>)` | 361 | Snapshot, `lens_profile_id = id`, `manual_lens_override = false` |
| `reset_geometry()` | 365 | Snapshot; Crop 0,0,1,1, Winkel 0, Linse 0, Profil `None`, Override `false` |
| `add_mask(kind) -> Option<MaskId>` | 375/389 | bewacht: bei `count_by_kind == max_count` → `None`; Snapshot; Standardmaske der Art (`LinearMask::default()` 0,5/0 → 0,5/1, Feather 0; `RadialMask::default()` Mitte 0,5/0,5, rx = ry = 0,25, Feather 0), lokale Werte 0, **hinten angehängt und ausgewählt**; ID aus der `MaskIdSource` |
| `remove_mask(id)` | 403 | Snapshot **auch bei unbekannter ID**; entfernen; Auswahl nur leeren, wenn es die gewählte war |
| `select_mask(id: Option<MaskId>)` | 411 | **kein** Verlauf; `None` leert; unbekannte ID → keine Änderung |
| `set_linear_mask_point(id, which, uv)` | 416 | Snapshot; nur wenn ID existiert **und** linear: Punkt = `clamp_uv(uv)` |
| `set_radial_mask_center(id, uv)` | 426 | Snapshot; nur radial: `clamp_uv` |
| `set_radial_mask_radii(id, rx, ry)` | 436 | Snapshot; nur radial: beide `clamp_radius` (0,02..1) |
| `set_mask_feather(id, f)` | 449 | Snapshot; jede Art: `clamp_feather` (0..1) |
| `set_mask_local_adjustment(id, key, v)` | 462 | Snapshot; `clamp_local_adjustment(key, v)` (NaN → 0; Belichtung ±3, Rest ±1) |
| `remove_selected_mask()` | 478 | bewacht: ohne Auswahl nichts; Snapshot, entfernen, Auswahl leer |
| `clear_masks()` | 487 | Snapshot, alle weg, Auswahl leer |

Bestehende Aktionen behalten ihr Verhalten: `reset_all` lässt Masken und
Geometrie stehen (Test `:440`), `apply_edit_state` leert die Auswahl,
`reset_for_new_image` leert Masken und Auswahl, `undo`/`redo` stellen Masken
und Geometrie wieder her und lassen `selected_mask_id` stehen; eine Auswahl,
deren ID nach Undo nicht mehr existiert, gilt als „nichts gewählt“
(`selected_mask()` liefert `None`, wie `store.ts:643`). Nach Undo eines
`remove_mask` bekommt die zurückgeholte Maske ihre alte ID (sie steckt im
Snapshot). **Die Auswahl kommt dabei nicht zurück:** `remove_mask` der
gewählten Maske hat `selected_mask_id` bereits geleert (`store.ts:407-408`),
und `undo` stellt die Auswahl nicht wieder her (`store.ts:597-606`). Nach dem
Undo ist also nichts gewählt; die Maske steht wieder in der Liste und lässt
sich per Klick wählen. War eine andere Maske gewählt, bleibt diese gewählt.
Web-Verhalten, so portiert (Entscheidung des Spec-Autors 28).

### Verlauf und Gesten

Wie N3: 250-ms-Bündelung mit gleitender Frist. Jede Geste sendet ihre Aktion
**bei jedem Frame mit geänderter Zeigerposition** und beim Drücken:

- Crop-Griff, Crop-Fläche, Masken-Griff ziehen ohne Pause > 250 ms = ein
  Undo-Schritt; mit Pause = mehrere (wie Regler).
- Tastenschubser: jede Taste eine Aktion; schnelle Folge (< 250 ms) = ein
  Schritt.
- Auto-Straighten = ein `set_straighten_angle` = ein Schritt.
- Profil-Automatik beim Öffnen: **nicht** im Verlauf (siehe Objektiv).
- Crop-Modus an/aus, Seitenverhältnis, Maskenauswahl: nie im Verlauf.

### Vektoren gegen TS

`frontend/scripts/vectors/editor_store.ts` und `tests/editor_store.rs:97
spiele` lernen neue Ops: `crop`, `angle`, `lens` (Teilobjekt + Quelle),
`lensProfile`, `resetGeometry`, `addLinear`, `addRadial`, `removeMask(index |
"unbekannt")`, `selectMask(index | null | "unbekannt")`, `linPoint(index, which,
uv)`, `radCenter`, `radRadii`, `feather`, `local(index, key, v)`,
`removeSelected`, `clearMasks`. Masken werden **über den Listenindex**
adressiert (IDs sind nicht deterministisch vergleichbar); der Prüfpunkt
enthält wie in N3 die Wire-Form plus neu `selectedIndex` (Index der gewählten
Maske oder `null`, auch `null` bei verwaister ID). Pflicht-Szenarien: jede
Aktion einzeln inkl. falscher Art (Punkt an Radialmaske), unbekannter ID,
NaN, Grenzwerte (Radius 0,01 → 0,02, Feather 1,5 → 1, Winkel 0,3 → 0,1745…);
fünfte Maske einer Art (→ `None`, kein Verlauf); Undo nach `remove_mask` der
gewählten Maske (Erwartung wie TS: Maske zurück, `selectedIndex: null`) und
einer nicht gewählten (Auswahl bleibt); Linsen-Regler `manual` nach `set_lens_profile`; `reset_all` mit
Masken; Griff-Zug in 10 Schritten < 250 ms = ein Schritt. Budget: die Datei
bleibt ≤ 64 KiB (heute 32,7 KB); reicht das nicht, kommt eine zweite Datei
`editor_store_n4.json` mit eigener 64-KiB-Kappe. Gesamtbudget 2 MiB
(belegt ~1,25 MB). Erzeugen auf testbox (libm-Drift).

## Funktionen im Detail

### Werkzeugleiste

Gruppe 1 bekommt **nach Bypass** (Web-Reihenfolge `EditorToolbar.tsx:121`) den
Crop-Knopf. Gruppe 2 (Mitte) wird gezeichnet:

| Knopf | Test-ID | Text / Tooltip | Verhalten |
|---|---|---|---|
| Beschneiden | `editor-crop-toggle` | „Beschneiden“ bzw. „Crop fertig“ (Web-Wortlaut); Tooltip „Beschneiden (R)“ | Umschalter, `aria-pressed`/AccessKit `toggled` = Crop-Modus; deaktiviert ohne bearbeitbares Bild (bewusste Abweichung: im Web nie deaktiviert; in der App folgt der Knopf der N3-Regel `needs_editable` aller Bearbeitungsbefehle, Entscheidung des Spec-Autors 27) |
| + Verlauf | `editor-linear-mask-toggle` | „+ Verlauf“; „Linearen Verlaufsfilter hinzufügen“ | `add_mask(Linear)`; deaktiviert bei 4 linearen |
| + Radial | `editor-radial-mask-toggle` | „+ Radial“; „Elliptische Radialmaske hinzufügen“ | `add_mask(Radial)`; deaktiviert bei 4 radialen |

Die Gruppe-2-Knöpfe sind Tabellenzeilen über `MaskKind::ALL` (Art → Text,
Tooltip, Test-ID, Befehl); eine spätere Art fügt eine Zeile hinzu. Bei HE alles
deaktiviert.

### Seitenleiste

Reihenfolge wie Web (`EditorSidebar.tsx`):

1. Histogramm
2. Licht, Farbe (N3)
3. **Maskenliste** (nur bei ≥ 1 Maske) und darunter **Lokal-Panel** (nur bei
   gewählter Maske)
4. Farben (HSL), Tonkurve (N3)
5. **Geometrie** (`builtin.geometry`, zu)
6. **Objektiv** (`builtin.lens`, zu)
7. „Alles zurücksetzen“

Auf/Zu der neuen Sektionen Geometrie und Objektiv wird wie in N3 unter
`sections.<panelId>` in `settings.toml` gespeichert; das Lokal-Panel hat keine
Kopfzeile und keinen Eintrag.

**Umsetzung in der Seitenleiste** (Entscheidung des Spec-Autors 29, löst die
Builder-Frage „PanelDesc ein-/ausblenden, Kopfzeile, Maskenliste“). Nur auf
der Host-Seite; `PanelDesc`, `Widget`, WIT und Plugin-Spec bleiben unverändert
(kein Sync-Test-Task):

- `builtin_panels::all()` liefert 7 Panels in der festen `after`-Kette
  `light → color → masks.local → hsl → curve → geometry → lens`
  (`[BuiltinPanel; 7]`, `panel_id::ALL` entsprechend). `builtin.masks.local`
  ist **immer** in `PanelCache::descs()` enthalten, auch ohne gewählte Maske;
  damit bleibt die `after`-Kette lückenlos und der Test `reihenfolge_und_ids`
  (`builtin_panels.rs:441`) gilt mit 7 Einträgen weiter. Ohne Auswahl liefert
  `describe` einen leeren Knotenbaum.
- `BuiltinPanel` bekommt zwei **Host-Felder** (nicht im `PanelDesc`):
  `chrome: SectionChrome { Collapsible, Bare }` (Bare = keine Kopfzeile,
  Inhalt immer offen, kein `sections.*`-Eintrag) und `shown: fn(&EditorState)
  -> bool` (Standard immer `true`; Lokal-Panel: `selected_mask().is_some()`).
  `PanelCache` berechnet daraus je Frame in `logic()` eine Zeile
  `SectionView { chrome, shown, container_test_id }` je Beschreibung; für
  Plugin-Panels immer `Collapsible`, `true`, `None`.
- `ids::panel_container` wird zu einer Funktion des Zustands, die der
  `PanelCache` aufruft: Lokal-Panel → `local-mask-section` bzw.
  `radial-mask-section` nach Art der gewählten Maske (vollständiges `match`
  über `MaskKind`); Geometrie → `geometry-section`, Objektiv → `lens-section`.
  `ids::section_toggle` bekommt die Zweige Geometrie/Objektiv
  (`geometry-section-toggle`, `lens-section-toggle`), für das Lokal-Panel
  keinen.
- `sidebar::show` überspringt Beschreibungen mit `shown = false` ganz und
  zeichnet bei `Bare` statt `section_header` eine Überschrift ohne
  Klickfläche. Die **Maskenliste** wird als Einschub direkt **vor** dem Panel
  `builtin.masks.local` gezeichnet (Anker in der Schleife über die Panels,
  `SidebarView` bekommt `mask_list: Option<MaskListView>`; `None` bei 0 Masken).
  Damit liegt sie ohne Teilen der Schleife und ohne `after`-Trick zwischen
  Farbe und HSL, auch wenn das Lokal-Panel gerade ausgeblendet ist. Ein
  Plugin-Panel mit `after: builtin.color` landet zwischen Farbe und
  Maskenliste (dokumentiert, kein Test-Fall in N4).
- Die AccessKit-Beschriftung, die vom sichtbaren Text abweicht („Auto“ →
  „Automatisch begradigen“), kommt aus einer Host-Tabelle je Befehl
  (`ids::command_a11y_label`, neben `ids::command_test_id`, `ui/panels.rs:292`);
  deaktivierbare Knöpfe (Auto während des Readbacks) nutzen das vorhandene
  `Node.enabled` (wird in `ui/panels.rs:255` schon ausgewertet).
  `ChoiceStyle::Combo` zeichnet `ui/panels.rs` noch nicht; der Builder ergänzt
  es (egui `ComboBox`).

### Crop

**Datenmodell.** `crop_rect: CropRect` in normierter Quell-UV, Standard 0,0,1,1,
Mindestgröße 0,05 (`clamp_crop_rect`). Gespeichert im `editState.crop`. Das
Seitenverhältnis ist nur Sitzungszustand.

**Crop-Modus.**

- Einschalten: Knopf `editor-crop-toggle`, Taste `R` (ohne Modifikator,
  Einzeltaste), Menü „Bearbeiten → Beschneiden“. Ausschalten: dieselben oder
  Esc (Esc-Stufe 4). Bildwechsel setzt ihn zurück.
- Im Modus rendert die App mit **Identitäts-Crop und Begradigungswinkel**
  (`Canvas.tsx:214, 258, 324, 344, 364`): das ganze gedrehte Bild ist sichtbar,
  Ecken zeigen Randpixel (Sampler `ClampToEdge`, `pipeline.rs:194`, wie
  `webgl.ts:289-292`). Linse und Masken wirken normal.
- Im Modus schwenkt Ziehen im Bild **nicht** (`Editor.tsx:1029`); Zoom bleibt
  möglich. Vergleich und Bypass bleiben unabhängig; die Vorher-Seite wird
  ebenfalls mit Identitäts-Crop gerendert.
- Erst beim Verlassen wird die Ausgabe auf den Crop verkleinert (Ziele neu,
  siehe „Ausgabegröße und Ziele“). Zoom und Schwenk bleiben; der Schwenk wird
  mit den N3-Regeln auf die neue Bildgröße geklemmt.

**Overlay** (nur bei bearbeitbarem Bild und Crop-Modus), Test-ID
`crop-overlay`:

- Rahmen: Anzeige-Rechteck `crop_display_rect(crop, θ, aspect)` auf das
  Bildrechteck abgebildet (`view::image_rect`). Außen Abdunklung Schwarz 50 %,
  Rahmen `#fde68a` 80 %, 1 px; Drittel-Linien `#fde68a` 30 %.
- Verschiebefläche `crop-move` = Rahmeninneres ohne Griff-Trefferflächen,
  Zeiger „Greifen“. AccessKit-Label „Zuschnitt verschieben (Pfeiltasten, Shift
  für größere Schritte)“, Rollenbeschreibung „Zuschnittfläche“.
- Acht Griffe `crop-handle-{nw,n,ne,e,se,s,sw,w}`: sichtbarer Punkt 12 px,
  Trefferfläche 24 px, konstante Bildschirmgröße bei jedem Zoom (bewusste
  Abweichung: im Web skalieren Griffe und Striche mit dem Zoom, weil das
  Overlay im transformierten Container liegt; Entscheidung des Spec-Autors 27);
  Zeiger je Griff wie Web (`nwse`/`ns`/`nesw`/`ew`-resize). AccessKit-
  Rollenbeschreibung „Ziehpunkt“ (Web `aria-roledescription`). AccessKit-Labels wie Web:
  „Zuschnitt-Ecke oben links verschieben (Pfeiltasten)“, „Zuschnitt-Kante oben
  verschieben (Pfeiltasten)“, … (`CropOverlay.tsx:28-35, 212`).
- **Ziehen** (immer absolut ab Drag-Beginn, `rectAtStart`, Zeiger gefangen):
  `dx`, `dy` = Zeigerweg in Pixeln geteilt durch Breite bzw. Höhe des
  Bildrechtecks. **Klemmregel: Gerechnet und geklemmt wird nur in Quell-UV,
  nie in Anzeige-UV** (Entscheidung des Spec-Autors 25). Dann
  1. Griff: `r1 = update_crop_on_drag(CropDrag { current: crop_start, handle,
     dx, dy, aspect: gewähltes Verhältnis, image_aspect: a })` auf dem
     **Quell-Crop**; daraus Größe `r1.w×r1.h` und Mitten-Verschiebung
     `Δ = mitte(r1) − mitte(crop_start)` (in Anzeige-Richtungen gedacht); neue
     Quell-Mitte = `mitte(crop_start) + display_delta_to_source(Δ, θ, a)`;
     Rechteck aus Mitte und Größe → `set_crop_rect` (klemmt mit
     `clamp_crop_rect`).
     Fläche: neue Quell-Mitte = `mitte(crop_start) + display_delta_to_source(dx,
     dy, θ, a)`, w/h behalten, Position in **Quell-UV** auf `[0, 1−w]` bzw.
     `[0, 1−h]` geklemmt (`CropOverlay.tsx:90-97`, dort in Quell-UV = Anzeige-UV
     bei θ = 0) → `set_crop_rect`.
  2. Der Rahmen wird in jedem Frame aus dem **gespeicherten** Crop gezeichnet
     (`crop_display_rect(crop, θ, a)`), nie aus einem Zwischenrechteck: Rahmen =
     Ergebnis, kein Sprung beim ersten Zug (Start ist ein gültiger Quell-Crop,
     bei `dx = dy = 0` ändert sich nichts).
  Bei `θ = 0` ist `L` die Identität und das exakt die Web-Rechnung. Bei `θ ≠ 0`
  wirkt die interne Klemmung von `update_crop_on_drag` am Rand nur genähert
  (sie klemmt die achsenparallele Quell-Form); maßgeblich ist das abschließende
  `clamp_crop_rect`. Test: Rahmen-Ecken = Ecken der späteren Ausgabe, auch am
  Rand bei 10°.
- **Rahmen außerhalb des Bildes:** Ein in Quell-UV gültiger Crop kann bei
  Drehung in Anzeige-UV teils über [0,1] hinausragen (bis ~0,065 bei 10°,
  Seitenverhältnis 1,5, Mitte 0,25). Rahmen, Griffe und Trefferflächen werden
  dann außerhalb des Bildrechtecks im Viewport gezeichnet (nicht
  abgeschnitten); die Abdunklung deckt nur das Bildrechteck außerhalb des
  Rahmens (Entscheidung des Spec-Autors 25).
- **Seitenverhältnis** (`update_crop_on_drag`): `free` frei; sonst
  `targetCropH = cropW · imageAspect / ratio`, e/w-Griffe passen die Höhe
  symmetrisch um die alte Mitte an, n/s-Griffe die Breite, Ecken: x führt, die
  Höhe hängt an der gegenüberliegenden Ecke. Das abschließende Klemmen darf das
  Verhältnis am Bildrand brechen (Web-Verhalten, bleibt).
- **Tasten** bei Fokus auf Griff oder Fläche: Pfeile ±0,01, mit Umschalt ±0,05
  (`nudge_delta`), als `dx/dy` in dieselbe Rechnung; Taste verbraucht,
  Fokus-Sperrfilter für Pfeile wie beim Regler.
- Treffer-Priorität: Masken-Griffe vor Crop-Griffen vor Crop-Fläche (Web:
  Masken-Overlays liegen im DOM über dem Crop-Overlay: in
  `EditorOverlayCanvas.tsx` steht `CropOverlay` bei `:136-143`, die
  Masken-Overlays folgen bei `:144-164`).
- **WB-Pipette und Overlays** (Entscheidung des Spec-Autors 26): Im Web hängt
  `onCanvasClickForWb` am Viewport-`onClick` (`Editor.tsx:1433`); Griffe
  stoppen nur `pointerdown`, der Klick blubbert weiter. Beide wirken also. Die
  App übernimmt das: Bei aktiver Pipette bleiben die Overlays bedienbar, und
  ein **Klick ohne Ziehen** (egui `clicked`) irgendwo im Bild, auch auf einem
  Griff oder der Crop-Fläche, setzt den WB-Punkt. Ein **Zug** an einem Griff
  setzt ihn nicht (bewusste Abweichung: im Web löst auch ein Zug, der auf
  demselben Element endet, einen Klick und damit die Pipette aus).

**Geometrie-Sektion** (`builtin.geometry`, Titel „Geometrie“, Test-ID
`geometry-section`, Kopf `geometry-section-toggle`, standardmäßig zu):

- „Seitenverhältnis“ (Web zeigt „Aspect-Ratio“; deutscher Text gewählt):
  Auswahl `aspect-select` mit „Frei“, „1:1“, „3:2“, „4:3“, „16:9“. Wechsel ändert
  das Rechteck nicht, gilt ab dem nächsten Ziehen.
- Begradigen-Regler (siehe unten), Knopf „Auto“ (`auto-straighten`).
- Knopf „Geometrie zurücksetzen“ (`editor-reset-geometry`) → `reset_geometry`.

### Begradigen

- Regler `straighten-slider` (Param `straightenAngle`), Bereich
  ±0,1745 rad (±`MAX_STRAIGHTEN_RADIANS`), Schritt 0,001, Standard 0,
  Doppelklick 0; Label „Begradigen“, Wertanzeige in Grad mit einer
  Nachkommastelle und Punkt wie im Web (`straightenDegrees`,
  `EditorSidebar.tsx:31`): z. B. „2.5°“, „-0.3°“; derselbe Text als
  AccessKit-Wertetext. Regler-Tasten wie N3 (`LumenSlider`), Zieh-Geste mit
  Drag-Proxy.
- Positiver Winkel dreht das Bild im Uhrzeigersinn (`uv_transform_matrix`).

**Auto-Straighten** (`auto-straighten`, Text „Auto“, AccessKit-Label
„Automatisch begradigen“, Befehl `builtin.geometry.auto_straighten`):

1. `ReadbackPass` auf `out_full` (wie Auto-Ton: ohne Bypass, ohne Drag-Proxy;
   ist Bypass gehalten, erst normaler Render). Im Crop-Modus ist das das ganze
   gedrehte Bild, sonst das beschnittene; beides wie im Web
   (`analyzeCanvasStraightenAngle` auf dem Canvas).
2. CPU: Flächenmittelung auf `ANALYSIS_SIZE`² = 256×256, Seitenverhältnis
   gestaucht (vorhandene Funktion aus `auto_adjust`), dann
   `analyze_straighten_angle`.
3. `next_straighten_angle(current, result)`: `None` oder `confidence < 0,15`
   → nichts; sonst `set_straighten_angle(current + angle_rad)`.
4. Hat sich `straighten_angle` zwischen Anforderung und Ergebnis geändert
   (Readback trägt die Zustands-Generation), wird das Ergebnis verworfen.
5. Bis das Ergebnis da ist, ist der Knopf deaktiviert; zweiter Klick wird
   ignoriert. Läuft in `logic()`, nie in `ui()`.
6. Ohne Ergebnis: keine sichtbare Meldung (Web), aber eine `Polite`-Ansage
   „Keine eindeutige Neigung gefunden.“ für Screenreader (Entscheidung des
   Spec-Autors).

Abweichung zum Web: Der Browser skaliert per `drawImage` (bilinear), die App
mittelt flächig. Das Ergebnis kann sich in der dritten Nachkommastelle des
Winkels unterscheiden; Tests prüfen das App-Ergebnis gegen die Rust-Funktion,
nicht gegen den Browser.

### Objektivkorrektur

**Profil-Automatik** (Web `Editor.tsx:806-816`, `lensProfile.ts`):

- Nur für RAW-Quellen; JPEG/PNG/TIFF nie (Web: nur RAW-Pfad). Die Bedingung
  hängt am **erkannten Format**, nicht am Vorhandensein von `RawMeta`: auch
  JPEG/TIFF füllen make/model/focal_len über EXIF (`image_decoder.rs:151`), und
  die Endung zählt in `lumen-raw` nicht. Dafür bekommen
  `StageEvent::Editable` (`lumen-raw/src/staged.rs:99`) und
  `LoaderEvent::Editable` (`app/lumen/src/loader.rs:35`) ein Feld `format:
  SourceFormat` (aus `detect_format`/`refine_format`); die Automatik läuft nur
  bei `SourceFormat::Raw(_)` (Entscheidung des Spec-Autors 23). Der
  Kamera-Banner (`is_raw_ext`, `app.rs:1528`) bleibt unverändert.
- Eingang: `auto_lens(meta.make, meta.model, meta.focal_len as f64)`
  (`find_lens_profile`: Make exakt ohne Groß-/Kleinschreibung, Modell enthält
  `modelMatch` ohne Groß-/Kleinschreibung, Brennweite inklusiv und nur geprüft,
  wenn bekannt; erster Treffer; `profile_to_correction`: `distortion =
  clamp(k1/0,4)`, `vignette = clamp(v)`, TCA 0).
- **Wann es greift:** Der Anfangszustand eines Bildes ist entweder der Stand
  aus der Begleitdatei (Fall „passend“) **oder** der Standard-Stand plus
  Profil-Automatik (alle anderen Fälle: keine Datei, defekt, neuere Version,
  anderes Bild). Das entspricht dem Web, wo der gespeicherte Stand die
  Automatik überschreibt (`applyServerEdit`, `Editor.tsx:1375-1377`).
- Die Automatik läuft **als Teil des Anfangszustands**: kein Verlauf-Eintrag,
  keine Nutzeränderung, gehört zur Autosave-Baseline. Das Öffnen schreibt also
  keine Begleitdatei (N3-Anti-Ziel). Technisch: `apply_edit_state` mit einem
  `ImageEditState`, der Linse, `lensProfileId` und `manualLensOverride = false`
  schon enthält. Auf der Platte landet die Korrektur erst mit der ersten echten
  Änderung (dann als Teil des ganzen Stands, wie im Web).
- **Ablauf in der Ereignisfolge** (Entscheidung des Spec-Autors 24; löst die
  Builder-Frage „Automatik vs. später eintreffender Fingerabdruck“):
  - `meta` und `format` kommen mit `LoaderEvent::Editable` (`app.rs:1522`);
    `Session::ready_for_editing` verlangt `decoded`, also sind beide in
    `try_become_editable` **immer** bekannt. Ein vor `Editable` eintreffender
    Fingerabdruck wird nur gespeichert (`on_fingerprint`, `app.rs:~1814`) und
    erst am Ende von `try_become_editable` geprüft, also auch nach der
    Automatik. Der Fall „Fingerabdruck vor `Editable` ohne `meta`“ kommt damit
    nicht vor.
  - Eine Hilfsfunktion `App::default_state_for_open_image() -> ImageEditState`
    liefert `EditorState::new().to_edit_state()` plus, bei RAW mit Treffer,
    `lensCorrection`, `lensProfileId`, `manualLensOverride = false`. **Jede
    Stelle, die heute für das offene Bild den Standard-Stand einsetzt, nimmt
    stattdessen diese Funktion.** Das sind genau:
    1. `try_become_editable` (`app.rs:~1670`), Zweige `Missing`/`None`,
       `Corrupt`, `Newer`, `Unreadable` und `Ok` mit falscher Größe („anderes
       Bild“): `apply_edit_state(default_state_for_open_image())` **vor**
       `autosave.loaded(…)`, damit die Autosave-Baseline den Stand mit
       Automatik enthält (`Autosave::new` übernimmt den übergebenen Stand als
       Baseline, `autosave.rs:659-673`). Nur der Zweig `Ok` mit passender
       Größe setzt den Dateistand ohne Automatik.
    2. `check_fingerprint` → `ForeignUnchanged` (`app.rs:1860-1870`): statt
       `EditorState::new()` der Standard-Stand mit Automatik, danach wie heute
       `set_baseline` mit diesem Stand. Keine Datei wird geschrieben, kein
       Verlaufseintrag (wie N3).
    3. `sidecar_discard` („Verwerfen“ nach `ForeignChanged`, `app.rs:2053`):
       der Standard-Stand mit Automatik als ein Undo-Schritt
       (`apply_external_edit`, wie N3); es ist eine Nutzerentscheidung und wird
       wie heute über `answer_discard` geschrieben.
  - **Ohne Automatik** bleiben alle Wege, die einen vorhandenen Stand
    übernehmen: `Ok` mit passender Größe, ein noch ungespeicherter eigener
    Stand aus `autosave.loaded` (er enthält die Automatik schon, falls sie
    beim ersten Öffnen griff), `ForeignChanged` → „Behalten“
    (`sidecar_keep_anyway`), „Trotzdem anwenden“ (`sidecar_apply_anyway`,
    übernimmt den Dateistand komplett, also auch dessen Linse oder deren
    Fehlen), `apply_external_edit` bei geänderter Datei auf der Platte
    (`app.rs:~2000`) und „Fremden Stand übernehmen“ (`sidecar_take_foreign`).
  - kittest-Fälle: (a) ohne Datei → „(auto)“, keine Datei geschrieben, kein
    Undo; (b) passende Datei ohne Linse → Datei gewinnt, „Kein Profil“; (c)
    `Editable` vor Fingerabdruck, dann `ForeignUnchanged` → „(auto)“, keine
    Datei geschrieben, `set_baseline` mit Automatik-Stand; (d) Fingerabdruck
    vor `Editable` mit fremder Datei → dasselbe Ergebnis wie (c); (e)
    „Verwerfen“ → „(auto)“, ein Undo-Schritt; (f) „Trotzdem anwenden“ → Linse
    der Datei; (g) JPEG mit EXIF-Kamera D7100 → keine Automatik.
- Abweichung Web: Dort erzeugt die Automatik **einen** Undo-Schritt
  (`setLensCorrection` und `setLensProfile` laufen direkt nacheinander und
  fallen in dieselbe 250-ms-Bündelung, `history.ts:79-89`), den gleich darauf
  `applyEditState` wieder verwirft, wenn ein Stand existiert. Ohne Stand ist er
  im Web rückgängig machbar; in der App nicht. Bewusst: Undo soll nie „hinter“
  den Ladezustand führen.

**Objektiv-Sektion** (`builtin.lens`, Titel „Objektiv“, Test-ID `lens-section`,
Kopf `lens-section-toggle`, standardmäßig zu):

- Status `lens-profile-status` (Label): „Kein Profil“ bei `lens_profile_id =
  None`, sonst „{id} (auto)“ bzw. „{id} (manuell überschrieben)“ bei
  `manual_lens_override`. Die ID wird roh angezeigt (Web); auch unbekannte IDs
  aus fremden Dateien.
- Vier Regler, je −1..1, Schritt 0,01, Standard 0, Doppelklick 0, Wertanzeige
  `round(v·100)` (Web), Zieh-Geste mit Drag-Proxy; jede Änderung
  `set_lens_correction({feld}, Manual)`:

| Label | Test-ID | Param | Wertetext negativ / positiv |
|---|---|---|---|
| Verzeichnung | `lens-distortion-slider` | `lensCorrection.distortion` | „Tonnenverzeichnung ausgleichen“ / „Kissenverzeichnung ausgleichen“ |
| Vignettierung | `lens-vignette-slider` | `lensCorrection.vignette` | „Ränder abdunkeln“ / „Ränder aufhellen“ |
| CA Rot | `lens-tca-r-slider` | `lensCorrection.tcaR` | „Korrektur roter Saum“ (beide Richtungen) |
| CA Blau | `lens-tca-b-slider` | `lensCorrection.tcaB` | „Korrektur blauer Saum“ (beide Richtungen) |

  AccessKit-Wertetext über eine Portierung von `lensValueText`
  (`EditorSidebar.tsx:42-51`): „0 % (keine Korrektur)“, sonst „+N %“/„-N %“
  (ASCII-Minus wie im Web) plus Bedeutung in Klammern. Tooltips der CA-Regler
  wie Web (`:468`, `:490`).
- Test-ID des Status-Labels: `ids::label_test_id` (`ui/ids.rs:190`, kennt heute
  nur LIGHT) bekommt den Zweig `builtin.lens` → `lens-profile-status`
  (Host-Tabelle, keine Plugin-API-Änderung).
- Kein Profil-Auswahlfeld (Nicht-Ziel).
- „Geometrie zurücksetzen“ (Geometrie-Sektion) setzt auch die Linse zurück
  (Web), danach greift die Automatik nicht erneut.

### Masken

**Datenmodell** (unverändert, `lumen_core::mask`): `MaskInstance {id, shape:
MaskShape, local_adj}`; lokale Werte nur Belichtung (±3), Kontrast,
Sättigung, Temperatur (±1). Kein Invertieren, kein Ein/Aus.

**Wirkung** (exakt Web, Abschnitt „GPU-Stufen“): Faktor m ∈ [0,1] je Maske,
`eff = global + Σ m·local`, lineare vor radialen, in Listenreihenfolge, ohne
Klemmen; Auswertung in Quell-UV **nach** Crop/Rotation und **vor** der
Verzeichnung.

- **Linear:** `d = p2 − p1`; `len2 < 1e-8` → 0; `t = dot(uv − p1, d)/len2`;
  `hf = max(0,001, feather·0,5)`; `m = smoothstep(0,5 − hf, 0,5 + hf, t)`.
  Der Umschlag liegt **in der Mitte zwischen p1 und p2**, die p2-Seite hat
  m = 1 (der Kommentar in `mask.ts:130-133` ist halb falsch: „1 nach p2“
  stimmt, der Umschlag liegt aber in der Mitte, nicht bei p1/p2; portiert wird
  die Formel).
- **Radial:** `d = (uv − c)/max(r, 0,001)`, `dist2 = dot(d, d)`; `m = 1 −
  smoothstep(1 − hf, 1 + hf, dist2)` (Übergang auf dem **Quadrat** des
  normierten Abstands, innen 1).

**Maskenliste** (fester Block, Test-ID `mask-list`, nur bei ≥ 1 Maske):

- Kopf „Masken (n)“.
- Je Maske eine Zeile `mask-list-item-{i}` (i = Listenindex ab 0): Auswahlknopf
  mit Text „Verlauf k“ bzw. „Radial k“ (k = 1-basierter Index **innerhalb der
  Art**), AccessKit `toggled` = gewählt (Web `aria-pressed`,
  `data-mask-selected`), Beschreibung = Art („linear“/„radial“, Web
  `data-mask-type`); Klick → `select_mask(Some(id))`, Klick auf die gewählte
  Zeile lässt sie gewählt (Web).
- Löschknopf `mask-list-delete-{i}` mit Symbol „✕“, AccessKit-Label „Verlauf k
  löschen“ bzw. „Radial k löschen“ → `remove_mask(id)`.
- Gewählte Zeile: Hintergrund `#fde68a` 15 %, linke Kante `#fcd34d`
  (amber-300).

**Lokal-Panel** (`builtin.masks.local`, nur bei gewählter Maske):

- Wie im Web **ohne** aufklappbare Kopfzeile (`LocalMaskPanel.tsx`): kein
  `section_toggle`, kein Eintrag `sections.builtin.masks.local` in
  `settings.toml`; der Titel steht als nicht klickbare Überschrift über den
  Reglern. Ein- und Ausblenden, Kopfzeilen-Art und Test-ID regelt nur der Host
  (Abschnitt „Seitenleiste“, Darstellung je Panel), die Plugin-API bleibt
  unverändert (Entscheidung des Spec-Autors 29).
- Titel „Lokal · Verlauf“ bzw. „Lokal · Radial“; Test-ID der Sektion
  `local-mask-section` (linear) bzw. `radial-mask-section` (radial), Präfix
  der Regler `local` bzw. `radial`.
- Vier Regler `{präfix}-{exposure|contrast|saturation|temperature}-slider`,
  Labels Belichtung, Kontrast, Sättigung, Temperatur; Bereich aus
  `LOCAL_ADJUSTMENT_LIMITS`; Schritt 0,05 (Belichtung) bzw. 0,01; Anzeige
  Belichtung mit zwei Nachkommastellen (`toFixed(2)`), sonst `round(v·100)`;
  Doppelklick 0. Aktion `set_mask_local_adjustment(selected, key, v)`.
- Regler „Übergang“ `{präfix}-feather-slider`, 0..1, Schritt 0,01, Anzeige
  `round(v·100)`, Doppelklick 0 → `set_mask_feather`.
- Knopf `editor-reset-mask` „Verlauf entfernen“ bzw. `editor-reset-radial`
  „Radial entfernen“ → `remove_selected_mask`.
- Zieh-Gesten an diesen Reglern nutzen den Drag-Proxy.

**Overlays** (nur für die **gewählte** Maske, auch im Crop-Modus):

Matrizen: `forward = uv_transform_matrix(crop_mode ? IDENTITY : crop, θ,
aspect)` (Ausgabe-UV → Quell-UV), `inverse = invert_uv_transform(forward)`.
Griff-Position = `inverse(Quellpunkt)` auf das Bildrechteck abgebildet.

- **Verlauf** `linear-mask-overlay`: gestrichelte Linie p1→p2 (`#fde68a` 70 %,
  1,5 px, Strich 4/Lücke 4 px Bildschirm); Griffe `linear-mask-handle-p1`,
  `linear-mask-handle-p2` (16-px-Punkt, 24-px-Treffer, konstante
  Bildschirmgröße). AccessKit-Labels „Verlaufsfilter Startpunkt verschieben
  (Pfeiltasten, Shift für größere Schritte)“ bzw. „… Endpunkt …“.
- **Radial** `radial-mask-overlay`: Ellipse in gleichem Stil; Griffe
  `radial-mask-handle-center`, `radial-mask-handle-rx` (Ostseite,
  Zeiger ew-resize), `radial-mask-handle-ry` (Südseite, ns-resize). Labels
  „Radialmaske Zentrum verschieben (…)“, „Radialmaske horizontaler Radius (…)“,
  „Radialmaske vertikaler Radius (…)“. Griff-Positionen wie Web:
  `inverse(c + (rx, 0))`, `inverse(c + (0, ry))`.
- Abweichung Web (bewusst): Die Ellipse wird **exakt** gezeichnet (64 Punkte
  der Quell-Ellipse über `inverse` abgebildet, also mit Drehung), das Web
  zeichnet sie achsenparallel und ignoriert die Drehung
  (`RadialMaskOverlay.tsx:148-159`).
- Abweichung Web (bewusst, Entscheidung des Spec-Autors 4): Die rx-/ry-Griffe
  sitzen **auf der exakt gezeichneten Ellipse**, also bei `inverse(c + (rx,
  0))` bzw. `inverse(c + (0, ry))`. Das Web projiziert auf die Achse:
  `rxOut = |inverse(c+(rx,0)).x − centerOut.x|`, Griff bei `(centerOut.x +
  rxOut, centerOut.y)`, ry analog (`RadialMaskOverlay.tsx:116-140`). Bei
  Winkel 0 sind beide Positionen gleich (Test mit den Web-Werten), bei Drehung
  weichen sie ab; dafür liegt der Griff dort, wo die Ellipse ihn zeigt. Die
  Zieh-Rechnung (unten) ist die des Webs und passt zu beiden Lagen: Zieht man
  den Griff an seinen Ort, ergibt `|src.u − c.u|` wieder `rx`.
- Griffgrößen wie Web: Zentrum 16-px-Punkt, rx/ry 12-px-Punkt, alle 24-px-
  Treffer; Rollenbeschreibung „Ziehpunkt“ (Web `aria-roledescription`).
- **Ziehen** (Zeiger gefangen, verhindert Schwenken): Zeiger → Ausgabe-UV,
  geklemmt 0..1 → `forward` → `src` → Aktion:
  - Punkt/Zentrum: `src` geklemmt 0..1 → `set_linear_mask_point` /
    `set_radial_mask_center`;
  - rx-Griff: `set_radial_mask_radii(id, |src.u − c.u|, ry)`;
    ry-Griff: `set_radial_mask_radii(id, rx, |src.v − c.v|)` mit
    **ungeklemmtem** `src` (Web `RadialMaskOverlay.tsx:68-71`; die Aktion
    klemmt den Radius auf 0,02..1).
- **Tasten** bei Fokus (Pfeile ±0,01, Umschalt ±0,05, `nudge_delta`, dy nach
  unten positiv):
  - Punkt/Zentrum: `inverse` → +Delta → klemmen → `forward` → klemmen.
  - rx: Delta = dx, wenn dx ≠ 0, sonst −dy (rechts/hoch wächst);
    `max(0,01, rx + Delta)`, ry bleibt.
  - ry: Delta = dy, wenn dy ≠ 0, sonst dx (runter/rechts wächst);
    `max(0,01, ry + Delta)`. Die Aktion klemmt danach auf ≥ 0,02 (Web-Eigenheit
    0,01 vs. 0,02 bleibt).
  - *Nachtrag Review 2026-12 (CORE-11 Runde 1, CORE-1/CORE-3 Runde 2, ersetzt
    die zwei Punkte darüber für Desktop):* Radien per Taste werden wie die
    Aktion geklemmt, `clamp_radius(r + Delta)` = 0,02 bis 1 (Untergrenze 0,02
    statt 0,01, dazu Obergrenze 1). Ändert ein Tasten-Nudge nichts (Radius an
    0,02 bzw. 1, Punkt/Zentrum am Bildrand nach dem Klemmen, Rundungsrest
    ≤ 1e-9), liefert `nudge` keinen Edit: kein leerer Undo-Schritt, kein
    Autosave. Abweichung vom Web (dort entsteht an den Grenzen ein leerer
    Undo-Schritt); der kleinste Radius 0,01 ist per Taste nicht erreichbar,
    die Aktion hätte ihn ohnehin auf 0,02 geklemmt.
- Keine Auswahl per Klick ins Bild, kein Abwählen per Klick daneben, keine
  Entf-/Esc-Wirkung auf Masken (Web).

### Ausgabegröße und Ziele

- Zielgröße `out_full` = `output_size(proxy_w, proxy_h, params)`, `out_drag`
  = `output_size(drag_w, drag_h, params)`, `out_before` wie `out_full`. Im
  Crop-Modus ist der Crop in `params` Identität, die Ziele haben also
  Proxy-Größe; Crop-Ziehen ändert die Größe nie.
- Größenwechsel (Crop-Modus verlassen, Undo/Redo eines Crops, Laden,
  Proxy-Neuaufbau): in `logic()` neue Texturen anlegen, die festen egui-IDs per
  `update_egui_texture_from_wgpu_texture` umhängen (N3-Muster),
  `GpuTimer::invalidate()`, `before_dirty`. Anlage in
  `push_error_scope(OutOfMemory)`; Fehler → Banner (siehe Fehlerbehandlung).
- `layout_size` und `image_rect` folgen der Zielgröße; Pipette (`uv_to_texel`
  auf `out_full`), Histogramm, Auto-Ton/-WB und Auto-Straighten sehen damit das
  beschnittene Bild (wie Web).
- **Render überspringen**, wenn `DevelopParams` und Ziel gleich dem letzten
  Render sind (Crop-Ziehen im Crop-Modus, Maskenauswahl, Seitenverhältnis).

### Bypass und Vergleich

- Bypass behält Crop, Rotation, Verzeichnung und TCA; Masken und Vignette
  fallen weg (Shader gibt `src` an der Web-Stelle `shaders.ts:283` zurück, die
  Vignette kommt erst am Ende). Das ist Web-Semantik und war in N3 schon so
  vorgesehen (N3-Spec Bypass-Flag).
- Vorher-Seite des Vergleichs = Bypass-Render mit derselben Geometrie; sie wird
  bei jeder Geometrie- oder Linsenänderung neu gerendert (`before_dirty`), nicht
  bei Masken (die wirken im Bypass nicht).

### Export, Vorschau (Regel für N6/N8)

Ausgabegröße = `crop_output_size(w, h, crop)` der jeweiligen Quelle;
Vorschaubild = volles Crop, auf die lange Kante eingepasst; Export =
Originalquelle, gespeicherter Crop, kein Bypass, kein Crop-Modus
(`Canvas.tsx:381-433`). N4 baut davon nichts, `output_size` ist die
gemeinsame Funktion.

## GPU-Stufen und Bindungen

### Reihenfolge im Fragment-Shader (`develop.wgsl`, Referenz `shaders.ts`)

1. **UV** (`v_uv`) kommt aus dem Vertex-Shader:
   `out.uv = (M · vec3(uv01, 1)).xy` mit `uv01 = ((x+1)/2, (1−y)/2)` der
   Vollbild-Dreieck-Ecke (Zeile 0 oben, wie das WebGL-Quad) und `M` aus
   `geo.uv_c0..c2`. Affin, also exakt interpoliert. Ersetzt `pos.xy /
   u.target_size` (`develop.wgsl:227`); `target_size` bleibt im Uniform (wird
   für Nachbar-Texel in N5 gebraucht).
2. **Verzeichnung** (`shaders.ts:236-239`): `dc = v_uv − 0,5`, `dr2 =
   dot(dc, dc)`, `kg = distortion · DISTORTION_GAIN`, `src_uv = dc·(1 + kg·dr2)
   + 0,5`. Nur wenn `geo.flags.x != 0` (Verzeichnung ≠ 0 oder TCA aktiv),
   sonst `src_uv = v_uv`.
3. **Quelle lesen**: Variante `TCA_STAGE` und `geo.flags.z != 0` (|tcaR| oder
   |tcaB| > 0,001, Web-Schwelle): `kr = kg + tcaR·TCA_GAIN`, `kb` analog,
   R bei `src_uv_r`, G und A bei `src_uv`, B bei `src_uv_b`
   (`textureSampleLevel`, drei Fetches). Sonst ein Fetch bei `src_uv`.
4. (N5: Rauschminderung, unverändert offen.)
5. **Bypass** → `return src` (vorhanden).
6. **Masken** (Variante `MASK_STAGE`): `eff = vec4(exposure, contrast,
   saturation, temperature)` aus `u`, dann bis Task 9 Schleifen (unten), ab
   Task 10 (Manuel E2 = A) `eff += textureLoad(mask_effect,
   vec2<i32>(pos.xy), 0)` aus der Masken-Wirkungs-Textur (Bindung 8, eigener
   Abschnitt); die Schleifen wandern unverändert in den Masken-Pass. Danach
   `eff_exposure = eff.x`, … (ersetzt `develop.wgsl:243-246`; `eff_saturation`
   an der Marke `:271`).
7. Stufen 1–7c wie N3 (Weißabgleich mit `eff.w`, Belichtung `eff.x`, Ton mit
   `eff.y`, Sättigung `hsl.y *= 1 + eff.z`).
8. **Vignette** (`shaders.ts:434-437`) vor der Schlussklemmung: wenn
   `geo.flags.y != 0`: `c *= 1 + vignette·VIGNETTE_GAIN·dot(dc, dc)` mit dem
   **unverzeichneten** `dc`.

Alle „N2:“/„N4:“-Marken im Shader werden auf den neuen Stand gebracht.

### Bindungen (Gruppe 0)

| Bindung | Inhalt | Stand |
|---|---|---|
| 0 | `Params` (160 B, unverändert, Test `uniform_layout_wie_wgsl`) | N2/N3 |
| 1 | `src_tex` | N2 |
| 2 | Sampler linear, ClampToEdge | N2 |
| 3 | `HslLut` | N3 |
| 4 | `curve_lut` (`Rg8Unorm` 257×1) | N3 |
| **5** | `Geo` (uniform, 80 B), Sichtbarkeit **`VERTEX` und `FRAGMENT`** (der Vertex-Shader liest die UV-Matrix; alle heutigen Einträge `pipeline.rs:104-144` sind nur `FRAGMENT`) | **N4** |
| **6** | `Masks` (uniform, 400 B), `FRAGMENT` (gebaut: Stufe 3 „Varyings“ zurückgenommen, also nur `FRAGMENT`; seit E3 (a) liest nur der Masken-Pass sie, Develop prüft `Params.mask_effect_on`) | **N4** |
| **7** | `mask_raster: texture_2d_array<f32>` — **reserviert**: in N4 ein 1×1×1-`R8Unorm`-Platzhalter (Wert 0), in Layout und Bind-Group vorhanden, vom Shader nicht gelesen | **N4 (Naht)** |
| **8** | `mask_effect: texture_2d<f32>` (`Rgba16Float`, Zielgröße, `FRAGMENT`, `textureLoad`, kein Sampler) — Masken-Wirkungs-Textur; 1×1-Nullplatzhalter, wenn keine Maske gepackt ist | **N4 Task 10 (E2 = A)** |

`Params` bleibt unangetastet, damit das N3-Layout und seine Tests stabil sind;
`Geo` und `Masks` werden nur geschrieben, wenn sich ihre Bytes ändern
(Vergleich mit dem zuletzt geschriebenen Inhalt, wie der LUT-Upload).

```wgsl
struct Geo {
  uv_c0: vec4<f32>,  // Spalte 0 der UV-Matrix (xyz), w = 0
  uv_c1: vec4<f32>,
  uv_c2: vec4<f32>,
  lens: vec4<f32>,   // distortion, vignette, tca_r, tca_b (geklemmt, roh)
  flags: vec4<u32>,  // x: Verzeichnung rechnen, y: Vignette, z: TCA, w: 0
}

struct MaskSlot {
  geom: vec4<f32>,   // Art-spezifische Koeffizienten (unten)
  ramp: vec4<f32>,   // Art-spezifisch
  local: vec4<f32>,  // exposure, contrast, saturation, temperature
}
struct Masks {
  counts: vec4<u32>,                // x: linear, y: radial, z: raster (N4: 0), w: reserviert
  slots: array<MaskSlot, MASK_SLOTS>,
}

override MASK_STAGE: bool = true;
override TCA_STAGE: bool = true;
```

Größen: `Geo` 80 B, `MaskSlot` 48 B, `Masks` 16 + 8·48 = 400 B. Ein Test
`geo_und_masken_layout_wie_wgsl` vergleicht jeden Offset per naga wie der
N3-Test. Die Rust-Seite nutzt `#[repr(C)]` + `bytemuck` mit Größen-Asserts.

**Slots je Art an festen Basen** (Codegen): linear `[LINEAR_BASE,
LINEAR_BASE + counts.x)`, radial `[RADIAL_BASE, RADIAL_BASE + counts.y)`. Eine
Schleife je Art mit konstanter Grenze und `if (i >= counts.*) { break; }`
(GLSL-ES-konformes Muster aus dem Web, bleibt auch in WGSL), kein `switch` je
Pixel. *Gebaut (Stufe 2 der Leiter, Ledger Task 9):* `if (i < counts.*) { … }`
ohne `break`, damit anv die Schleifen ausrollt; seit Task 10 stehen sie nur
noch im Masken-Pass.

**Koeffizienten** (CPU in f64 rechnen, als f32 schreiben; `lumen-gpu/src/masks.rs`):

- Linear: `d = p2 − p1`, `len2 = dot(d,d)`. `len2 < 1e-8` → `geom = (0, 0,
  −1, 0)` (ergibt m = 0). Sonst `s = 1/(2·hf)`, `a = d/len2·s`, `b =
  (−dot(p1, d)/len2 − 0,5 + hf)·s`; `geom = (a.x, a.y, b, 0)`. Shader:
  `x = clamp(dot(v_uv, geom.xy) + geom.z, 0, 1)`, `m = x·x·(3 − 2x)`.
- Radial: `r = max(r, 0,001)` je Achse, `geom = (1/rx, 1/ry, −cu/rx,
  −cv/ry)`, `ramp = (s, −(1 − hf)·s, 0, 0)` mit `s = 1/(2·hf)`. Shader:
  `q = v_uv·geom.xy + geom.zw`, `x = clamp(dot(q,q)·ramp.x + ramp.y, 0, 1)`,
  `m = 1 − x·x·(3 − 2x)`.
- Jede Maske: `eff += m · local`.
- **Nicht-endliche Eingaben** (NaN/±∞ in Punkten, Radien oder Feather; die
  Aktionen lassen NaN wie TS durch, `clamp_*` in `mask.rs:234-244`): `masks.rs`
  packt eine solche Maske **nicht** (Beitrag 0), statt das Verhalten von
  `max(r, 0,001)` mit NaN offen zu lassen. Geprüft wird vor dem Rechnen mit
  `is_finite()`; Test im Packen. Aus einer Begleitdatei kommt NaN nicht (JSON
  kennt es nicht, `Validate`), nur über Aktionen (Entscheidung des
  Spec-Autors 30).
- **Masken mit allen vier lokalen Werten 0 werden nicht gepackt**: Sie tragen
  exakt 0 bei (`eff + 0·m = eff`). Die relative Reihenfolge der übrigen bleibt
  (Summationsreihenfolge wie Web: linear vor radial, Listenreihenfolge).
- `MASK_STAGE`-Variante nur, wenn nach dem Packen `counts.x + counts.y > 0`.

Genauigkeit: Gegenüber der Web-Formel unterscheidet sich `t` um ~1e-6
relativ; selbst bei Feather 0 (`hf = 0,001`, Rampe 0,002 in t ≈ 5 Pixel des
2560er-Proxys bei |p2−p1| = 1, auf den 512 px breiten Goldens unter 1 px) bleibt der Faktorfehler ≤ ~1e-3, also deutlich unter 2/255.
Test `koeffizienten_wie_factor`: 10 000 Zufallspunkte je Maske aus
`tests/fixtures/mask.json`-Masken, f32-Shader-Formel auf der CPU gegen
`MaskShape::factor`, |Δ| ≤ 2e-3.

### Pipeline-Varianten

- Vier Varianten über WGSL-`override`: (`MASK_STAGE`, `TCA_STAGE`) ∈ {aus,an}².
  Der Mechanismus existiert (`HSL_STAGE`, `Developer::__with_overrides`); neu
  ist, dass die Varianten produktiv genutzt werden.
- `Developer::new` baut synchron nur die Variante (an, an) („Uber“, korrekt für
  alles). Die drei anderen baut ein Hintergrund-Thread `lumen-pipelines`
  (`wgpu::Device` ist `Send + Sync`); bis eine fertig ist, rendert die App mit
  der Uber-Variante. Wahl je Frame auf der CPU: die spezifischste fertige
  Variante.
- Test `varianten_gleich_uber`: für Parameter ohne Masken/TCA liefern (aus,aus)
  und (an,an) bytegleiche Ausgaben, mit Masken (an,aus) = (an,an), usw.
- `lumen-bench` misst immer mit der spezifischen Variante (wartet auf alle).
- Ab Task 10 (Manuel E2 = A) heißt `MASK_STAGE` „liest die
  Masken-Wirkungs-Textur (Bindung 8)“; die Masken-Schleifen stehen dann nur
  noch im Masken-Pass (eigene Pipeline, keine Variante). Zahl und Wahl der
  Varianten ändern sich dadurch nicht.
- **Das N3-Frame-Set läuft damit in der Variante (aus, aus)**; Prüfung mit
  `INTEL_DEBUG=fs` auf testbox: Befehlszahl, SIMD16 und keine Spills wie im
  N3-Ledger Task 9; Ergebnis ins N4-Ledger.
- **Override-Konstanten im Produktivbetrieb sind neu** (der Kommentar
  `pipeline.rs:86-88` „Produktionscode setzt nie eine Override-Konstante“ wird
  angepasst). Ob naga/der Treiber die Variante (aus, aus) wirklich ohne die
  Zweige und ohne zusätzliche Register übersetzt, zeigt erst die
  `INTEL_DEBUG=fs`-Prüfung in Task 1. Zeigt sie Restkosten, erzeugt
  `shader.rs` die Varianten stattdessen per Codegen (Prelude mit `const
  MASK_STAGE = false;` usw. statt `override`), ohne sonstige Änderung
  (Entscheidung des Spec-Autors 31).
- **Varianten × Ausgabeformat** (Entscheidung des Spec-Autors 31): Der
  `Developer` hält die Varianten je Ausgabeformat. In der App ist das
  Ausgabeformat `Rgba8Unorm` = `READBACK_FORMAT`, `readback_pipeline`
  (`pipeline.rs:64, :190`) ist dort also `None`, und es gibt genau 4
  Pipelines. Weicht das Ausgabeformat ab (nur Tests/Diagnose), baut
  `render_to_rgba8` nur die Uber-Variante in `READBACK_FORMAT` (höchstens 5
  Pipelines). *Nachtrag N4-Plan (gebaut):* mit Stufe 5 (`LENS_STAGE`) gibt es
  8 Develop-Varianten (`Variant::COUNT` = 8) plus 1 Pipeline `mask-effect` je
  `Developer` (Task 10), also **9 Pipelines** in der App; bei abweichendem
  Ausgabeformat höchstens 10. Siehe „Nachtrag N4-Plan“ am Ende. Readbacks der App (Auto-Ton, Auto-WB, Pipette, Histogramm,
  Auto-Straighten) lesen das bereits gerenderte `out_full` und nutzen damit die
  Variante dieses Renders. Goldens und `render_path.rs` warten auf alle
  Varianten (`Developer::wait_variants()`, nur Tests/Bench) und prüfen die
  **spezifische** Variante, also die, die die App nutzt; der Hintergrund-Thread
  baut nur die drei fehlenden Varianten im App-Ausgabeformat.

### Masken-Wirkungs-Textur (Manuel E2 = A, ab Task 10)

Ersetzt die Stufe 6 „Δ-Feld“ der Leistungsleiter und den Geometrie-Pass als
Ausweg. Grundgedanke: Masken ändern sich selten (Maskenzug, Maske anlegen,
Crop), globale Regler oft. Die gemeinsame Wirkung aller Masken wird deshalb
nur bei Bedarf in eine Textur gerendert; der Develop-Pass liest je Pixel einen
Wert statt die Masken zu rechnen.

**Inhalt und Format.** Ein Texel = `Σ mᵢ · localᵢ` (vec4: Belichtung, Kontrast,
Sättigung, Temperatur), Summationsreihenfolge wie bisher (linear vor radial,
Listenreihenfolge). Die globalen Werte stecken **nicht** darin: Develop rechnet
`eff = vec4(u.exposure, u.contrast, u.saturation, u.temperature) +
textureLoad(mask_effect, vec2<i32>(pos.xy), 0)`. Globale Regler machen die
Textur deshalb nie ungültig. Format **`Rgba16Float`** (Manuel), Größe =
Zielgröße des Develop-Passes (voller Proxy bzw. Drag-Proxy bzw.
Crop-Ausgabegröße), Nutzung `RENDER_ATTACHMENT | TEXTURE_BINDING`; ein Texel je
Ausgabepixel, Lesen per `textureLoad` ohne Filter (gleiche Pixelzuordnung wie
der Develop-Pass, keine Kantenverschmierung bei Feather 0).

**Masken-Pass.** Eigene Pipeline `mask-effect` (`shaders/mask_effect.wgsl`):
derselbe Vertex-Shader wie Develop (UV-Matrix aus `Geo`, gleiche
`v_uv`-Interpolation), Fragment-Shader = die Masken-Schleifen aus Task 9
(Koeffizienten-Form, Stufe 2) unverändert, Ausgabe `vec4` ohne Blending,
`LoadOp::Clear`. Bindungen mit denselben Nummern wie Develop (gemeinsamer
Codegen-Block der Deklarationen): 5 `Geo` (`VERTEX | FRAGMENT`), 6 `Masks`,
7 `mask_raster` (Platzhalter), 2 Sampler (für Raster später). Develop liest
die Masken-Wirkung an **Bindung 8** (`mask_effect: texture_2d<f32>`,
`FRAGMENT`); ohne gepackte Maske ein 1×1-Nullplatzhalter. Bindung 6 bleibt im
Develop-Layout (Layout-Tests unverändert), Develop liest sie nicht mehr.
`MASK_STAGE` bedeutet ab Task 10 „liest Bindung 8“; die Variantenmenge
(`Variant::COUNT` = 8) und `for_params` bleiben unverändert.

**Cache und Ungültigkeit.** Der `Developer` hält einen `MaskEffectCache` mit
höchstens **zwei Einträgen** (voller Proxy und Drag-Proxy; LRU, ein Readback
oder Export in anderer Größe verdrängt den ältesten). Jeder Eintrag trägt
Textur und Schlüssel `MaskEffectKey`:

| Auslöser | im Schlüssel als | Wirkung |
|---|---|---|
| Masken (anlegen, löschen, Reihenfolge, Punkte, Mitte, Radien, Feather, lokale Werte) | Bytes des gepackten `Masks` (Koeffizienten, lokale Werte, `counts`) | neu rendern |
| Crop, Seitenverhältnis, Begradigen | Bytes der UV-Matrix (`geo.uv_c0..c2`) | neu rendern |
| Zielgröße (Crop-Ausgabegröße, anderer Proxy, Bildwechsel, Neuanlage der Ziele) | `[w, h]` | neu rendern bzw. eigener Eintrag |
| Drag-Proxy | eigene Größe → eigener Eintrag | voller Proxy bleibt gültig, kein Neurendern nach dem Zug, solange die Masken gleich sind |
| Linsen-Geometrie (Verzeichnung) | **nur bei `counts.z > 0`** (Rastermasken): `geo.lens.x` und Raster-Generation | parametrische Masken liegen in `v_uv` vor der Verzeichnung (Web) und hängen nicht von der Linse ab; in N4 lösen Verzeichnung, TCA und Vignette also **kein** Neurendern aus |
| globale Regler, Bypass, HSL, Kurve | nicht im Schlüssel | nie neu rendern (Bypass rendert ohne Masken-Pass, Cache bleibt) |
| Gerät verloren, Ziel-Neuanlage nach OOM | Cache wird geleert | nächster Frame rendert neu |

Masken, die beim Packen wegfallen (alle lokalen Werte 0, nicht endlich), ändern
den Schlüssel nicht. Sind nach dem Packen keine Masken übrig, läuft kein Pass,
Develop nutzt die Variante ohne Masken und den Platzhalter. Der Pass wird im
selben Encoder vor dem Develop-Pass aufgezeichnet; der `GpuTimer`-Bereich
beginnt vor dem Masken-Pass (falls er in diesem Frame läuft) und endet nach dem
Develop-Pass. Texturen werden im OOM-Fehlerbereich der Ziele angelegt (voller
Proxy 2560×1706 × 8 B ≈ 35 MB, Drag-Proxy ≈ 8,7 MB).

**Raster-Naht.** Rastermasken (KI-Meilenstein) werden im selben Masken-Pass
aufsummiert: Lesen von Bindung 7 bei `src_uv` (Grün-Koordinate, gleiche
Verzeichnung aus `Geo`), Beitrag `m · local` wie parametrisch. Develop bleibt
bei einem Fetch für beliebig viele Masken; `counts.z`, Verzeichnung und
Raster-Generation stehen dann im Schlüssel (Tabelle). Bindung 7 bleibt in N4
in beiden Layouts (Platzhalter); ob sie später aus dem Develop-Layout
verschwindet, entscheidet der KI-Meilenstein.

**Genauigkeit.** Die Faktoren `mᵢ` rechnet der Masken-Pass mit denselben
f32-Formeln bei demselben `v_uv` wie bisher Develop; neu ist nur die Rundung
der Summe auf f16 (relativ 2⁻¹¹). Belichtung: |Σ| ≤ 8 · 3 = 24 EV im
theoretischen Extrem → Fehler ≤ 0,006 EV (≤ 0,4 %), im heavy-Set |Σ| ≤ 2,4 →
≤ 0,0006 EV; Kontrast/Sättigung/Temperatur |Σ| ≤ 8 → ≤ 0,002 absolut. Beides
liegt weit unter 2/255. Erwartung: Goldens **70/70** grün, jede Zeile der
Golden-Tabelle innerhalb ±1/255 der Task-9-Tabelle (Ledger), bestehende
Golden-PNGs unverändert; die CPU-Referenz `MaskShape::factor` gegen die
zurückgelesene Textur ≤ 2e-3 · Σ|local| + f16-Rundung.

**Leistungserwartung (aus der E2-Diagnose, UHD 630).** Reglerzug mit
`FRAME_EDIT` = Cache-Treffer: Kosten wie Serie 2 „nur Linse“ (p95 Mittel 7,85 /
schlechtester 8,04 ms) plus ein `textureLoad` von 8 B/Pixel (35 MB/Frame). Der
Develop-Shader ist ALU-gebunden (~7 GB/s), die reine f16-Kopie (8e) erreicht
~17 GB/s; das Lesen wird also größtenteils verdeckt: erwartet +0,1–0,4 ms →
`edit_p95` ≈ 8,0–8,4 ms (Grenze 8,8). Der Fixanteil der Masken-Variante
(0,6–0,7 ms) entfällt im Develop-Pass. `heavy` (Cache-Treffer): Serie 7e
(Linse + TCA ohne Masken, 8,05 / 8,31) + Lesen → ≈ 8,2–8,7 ms (Grenze 9,6).
`heavy_drag` mit Masken-Pass in jedem Frame auf dem Drag-Proxy (1280×853):
Develop ≈ 4 ms + Pass ≈ 0,7 ms Rechnen + ≈ 1 ms Bandbreite → ≈ 5–6 ms
(Grenze 8). Einmalige Kosten nach einem Maskenzug auf dem vollen Proxy
(Masken-Pass + Develop) ≈ 12–14 ms, nur Diagnose. `core_p95` unverändert
(Variante ohne Masken, kein Lesen). Risiko: Wird das Lesen nicht verdeckt
(> 0,5 ms), liegt `edit_p95` nahe 8,8; dann Bericht an Manuel mit Zahlen,
keine weitere Lockerung.

### Raster-Naht (Option c, Entwurf für den KI-Masken-Meilenstein)

N4 implementiert davon nur die mit „N4“ markierten Teile.

- **lumen-core (später):** `MaskShape::Raster(RasterMask { asset: Sha256,
  origin: RasterOrigin, invert: bool, dims: [u32; 2] })`, `MaskKind::Raster`,
  `max_count(Raster)` (z. B. 4). Rastermasken sind bildgebunden: Presets und
  Profil-YAML tragen sie nie (Regel wie Crop/Linse). Dafür bekommt
  `ImageEditState.masks` dann einen eigenen Typ (Obermenge von `PresetMask`,
  gleicher `type`-Tag); die Wire-Änderung ist rein additiv
  (`{"type":"raster",…}`). **N4:** keine Variante, aber vollständige `match`es
  und Tabellen je Art (siehe lumen-core). **N4 führt außerdem schon den
  eigenen Namen ein** (Entscheidung des Spec-Autors 32): `pub type EditMask =
  PresetMask;` in `lumen-core` (Modul von `ImageEditState`);
  `ImageEditState.masks: Vec<EditMask>`, und `edit_state`,
  `mask_serializer::wire_to_masks`/Rückweg sowie die Begleitdatei-Validierung
  verwenden `EditMask`. Presets und Profil-YAML bleiben bei `PresetMask`. Der
  spätere Meilenstein ersetzt dann nur den Alias durch ein eigenes Enum
  (Obermenge) und ergänzt die `match`es; die Signaturen des Edit-State-Pfads
  bleiben. Wire, Schema `lumen-sidecar.schema.json` und Vektoren ändern sich in
  N4 nicht (der Alias ist für serde/schemars unsichtbar; Test mit
  `LUMEN_BLESS` bleibt grün). Das spätere Neu-Erzeugen des Schemas bleibt
  Arbeit des KI-Masken-Meilensteins.
- **Bewusst später** (nicht Teil der Naht in N4): wo Pixeldaten für Undo
  liegen (Momentaufnahmen klonen nur die `Sha256`; ein inhaltsadressierter
  Speicher mit Referenzzählung ist naheliegend) und Aktionen/ID-Quelle für
  Rastermasken (`EditorState.ids` ist fest `CountingIds`, `state.rs:47`).
- **Raum:** Rastermasken liegen im **Quellbildraum** und werden bei `src_uv`
  (TCA: Grün-Koordinate) gelesen; sie überstehen damit Crop-, Dreh- und
  Linsenänderungen, und die KI läuft auf dem dekodierten Proxy ohne
  Develop-Pass. Parametrische Masken bleiben in `v_uv` (Web-kompatibel). Diese
  Aufteilung ist hiermit festgelegt.
- **GPU:** Slots ab `RASTER_BASE = RADIAL_BASE + MAX_RADIAL_MASKS`,
  `counts.z`, `geom.x` = Layer-Index, `geom.y` = Invertieren, `local` wie
  bisher; Bindung 7 wird zur echten `texture_2d_array<f32>` (`R8Unorm`, feste
  Layer-Kante 1024–2048, Upload resampled) und wird mit dem vorhandenen Sampler
  gelesen. Kein `binding_array` (optionales Feature, unsicher auf WARP).
  `MASK_SLOTS` wächst per Codegen; der Layout-Test zieht nach. **N4:**
  `counts.z` = 0, Bindung 7 als Platzhalter, `RASTER_BASE` im Codegen schon
  vorhanden (ungenutzt), Test „Bindung 7 im Layout vorhanden“ läuft auch auf
  WARP.
- **Mehr lokale Werte** pro Maske (später): zweites `vec4` im Slot; Slotgröße
  per Codegen.
- **Masken-Wirkungs-Textur** (Ansatz C′, Manuel E2 = A, ab Task 10):
  Rastermasken berühren nur den Masken-Pass, nicht den Develop-Pass (Abschnitt
  „Masken-Wirkungs-Textur“).
- **Begleitdatei (später):** `lumenSidecar` 2 **nur, wenn eine Rastermaske
  vorhanden ist** (Dateien ohne bleiben für v1-Builds lesbar). Pixeldaten nie
  im JSON (`MAX_SIDECAR_BYTES`), sondern inhaltsadressiert neben der
  Begleitdatei als `<foto>.lumen-masks/<sha256>.png` (8 bit Grau), gleiche
  Ausweichordner-Regeln. Fehlende Maskendatei → Maske inaktiv + Hinweis, nicht
  „defekt“. Das Web-Backend (Pydantic `extra=forbid`) lehnt `raster` ab; das
  ist in Ordnung (Desktop-only, Web endet mit N9). **N4:** Leseregel „unbekannte
  Maskenart = neuere Version“ (nächster Abschnitt).
- **Editor-Zustand:** `selected_mask_id` ist artunabhängig; Aktionen prüfen die
  Art (wie `set_linear_mask_point`), Rastermasken bekommen eigene Aktionen;
  Overlay-Zeichnung ist ein `match` über `MaskShape` (Raster später:
  eingefärbte Abdeckung statt Griffe).

## Begleitdatei `.lumen`

**Format bleibt Version 1**, kein neues Feld. N3 hat Masken, Crop, Winkel und
Linse bereits gelesen, im Zustand gehalten und unverändert zurückgeschrieben;
N4 wertet sie nur aus.

- **Von N3 geschriebene Dateien** öffnen in N4 unverändert und werden jetzt
  gerendert. **Von N4 geschriebene Dateien** lesen N3-Builds ohne Fehler
  (gleiches Format).
- **Web-Stände** (Edit-State aus `GET /images/{id}/edit` bzw. `toEditState`,
  `Editor.tsx:139-149`): Masken ohne ID in Listenreihenfolge, `crop` darf
  `null` sein, `lensCorrection` darf `null` sein, snake_case-Aliase
  (`straighten_angle`, `tca_r`, …) erlaubt. Laden über `apply_edit_state`
  (`normalized()`: Crop geklemmt, Winkel ±10° geklemmt, Linse geklemmt), Masken
  über `wire_to_masks` mit frischen IDs, Auswahl leer. Mehr als 4 Masken einer
  Art oder Werte außerhalb der Bereiche → `Validate` scheitert → „defekt“
  (wie Backend, unverändert).
- **Rundreise**: Laden → Speichern ohne Änderung erzeugt denselben `editState`
  (Maskenreihenfolge, Zahlen über `float_roundtrip`); `crop: null` wird beim
  Schreiben zu `{0,0,1,1}` (heutiges N3-Verhalten, unverändert).
- **Leseregel neu (Naht c):** In Stufe 3 (`read.rs` `walk`) gilt: Hat ein Objekt
  an einer Stelle mit getaggtem Union-Schema (alle Zweige tragen eine
  `const`-Eigenschaft unter demselben Schlüssel, heute `masks[].type`) einen
  Tag-Wert, den **kein** Zweig kennt, ist das eine **neuere Version**
  (`Parsed::Newer`), nicht „defekt“. Heute rutscht z. B. `{"type":"raster",
  "localAdj":{…}}` ohne unbekannten Schlüssel durch Stufe 3 und scheitert in
  Stufe 4 als `Corrupt` → `.bak` und Überschreiben. Tests: unbekannter Tag
  ohne weitere Schlüssel → `Newer`; unbekannter Tag mit unbekannten Schlüsseln
  → `Newer`; Tag als Zahl oder fehlend → `Corrupt`; bekannte Tags unverändert.
- Das Schema `schemas/lumen-sidecar.schema.json` ändert sich nicht (Test mit
  `LUMEN_BLESS` bleibt grün).

## Tastenbelegung

Ergänzung zur N3-Tabelle (reine Funktion `editor_key_action`):

| Taste | Befehl | Bedingung |
|---|---|---|
| `R` (ohne Modifikator) | `builtin.geometry.crop_toggle` | Einzeltaste (Sperrregel 4), bearbeitbares Bild |
| Esc | `builtin.escape` | neue Stufe „Crop-Modus verlassen“ |
| Pfeile (±Umschalt) bei Fokus auf Overlay-Griff/Crop-Fläche | Schubsen (siehe oben) | vom Widget verbraucht |

- `RESERVED` behält `P` (N7) und Strg+E (N8).
- **Esc-Reihenfolge** (eine Wirkung je Druck): 1. Menü/Popup schließen;
  2. modalen Dialog schließen; 3. WB-Pipette beenden; **4. Crop-Modus
  verlassen**; 5. Vergleich bleibt; 6. sonst nichts.
- **Fokus und Pfeile:** Overlay-Griffe und Crop-Fläche setzen bei Fokus den
  Fokus-Sperrfilter für Pfeile (wie Regler) und gehören in
  `raw_input_hook` zur Liste, bei der ←/→ **nicht** blättern. Einzeltasten
  sperren sie nicht (Web: Griffe sind `role=group`, nicht `slider`); `R` bei
  fokussiertem Crop-Griff beendet den Modus, der Fokus fällt dann auf den
  Viewport zurück.
- Neue Befehle im Bus (`CommandBus::builtin()`, Spalten id, Titel, Menü,
  Kontext, needs image, needs editable):
  `builtin.geometry.crop_toggle` („Beschneiden“, Bearbeiten), 
  `builtin.geometry.auto_straighten` („Automatisch begradigen“),
  `builtin.geometry.reset` („Geometrie zurücksetzen“, Bearbeiten),
  `builtin.mask.add_linear` („Verlauf hinzufügen“, Bearbeiten),
  `builtin.mask.add_radial` („Radialmaske hinzufügen“, Bearbeiten),
  `builtin.mask.remove_selected` („Maske entfernen“).
  Alle `needs_editable`; die Add-Befehle zusätzlich deaktiviert bei vollem
  Kontingent der Art. Auswahl und Löschen einzelner Listenzeilen sind
  Widget-Aktionen der Maskenliste, keine Bus-Befehle.
- Die Hilfe-Tabelle wird wie in N3 aus der Keymap erzeugt und zeigt `R`.

## Barrierefreiheit und Test-IDs

Alle neuen IDs in `app/lumen/src/ui/ids.rs` als Konstanten, Namen exakt aus dem
Web:

- Werkzeugleiste: `editor-crop-toggle`, `editor-linear-mask-toggle`,
  `editor-radial-mask-toggle`.
- Crop: `crop-overlay`, `crop-move`, `crop-handle-{nw,n,ne,e,se,s,sw,w}`.
- Geometrie: `geometry-section`, `geometry-section-toggle`, `aspect-select`,
  `straighten-slider`, `auto-straighten`, `editor-reset-geometry`.
- Objektiv: `lens-section`, `lens-section-toggle`, `lens-profile-status`,
  `lens-distortion-slider`, `lens-vignette-slider`, `lens-tca-r-slider`,
  `lens-tca-b-slider`.
- Masken: `mask-list`, `mask-list-item-{i}`, `mask-list-delete-{i}`,
  `local-mask-section`, `radial-mask-section`,
  `local-{exposure,contrast,saturation,temperature,feather}-slider`,
  `radial-{exposure,contrast,saturation,temperature,feather}-slider`,
  `editor-reset-mask`, `editor-reset-radial`, `linear-mask-overlay`,
  `linear-mask-handle-p1`, `linear-mask-handle-p2`, `radial-mask-overlay`,
  `radial-mask-handle-{center,rx,ry}`.

Hinweis: Die Geometrie-/Objektiv-Sektionsköpfe heißen im Web
`{testId}-toggle` (`CollapsibleSection`), nicht `editor-section-…-toggle` wie
Licht/Farbe; die Abbildung in `ids.rs:198` bekommt dafür einen eigenen Zweig.

- Overlay-Griffe: fokussierbar über egui-Fokus (Tab-Reihenfolge: Viewport →
  Overlay-Griffe in Zeichenreihenfolge → Seitenleiste → Werkzeugleiste),
  AccessKit `Role::Group` mit Web-Label (Rolle wie Web `role=group`) und
  Wertetext der Position in Prozent der Quelle, z. B. „x 50 %, y 25 %“
  (Radien: „Radius 25 %“). Fokusring 2 px Bernstein.
- Crop-Modus an/aus und hinzugefügte/entfernte Masken werden als `Polite`
  angesagt („Beschneiden aktiv“, „Beschneiden beendet“, „Verlauf 2
  hinzugefügt“, „Radial 1 entfernt“).
- Neue UI-Texte stehen in `strings.rs`; der Glyphen-Test deckt „✕“, „·“, „°“,
  „±“ ab.

## Fehlerbehandlung

| Fall | Verhalten |
|---|---|
| Auto-Straighten ohne Ergebnis oder `confidence < 0,15` | nichts ändern, `Polite`-Ansage |
| Readback-Fehler (Auto-Straighten) | nichts ändern, Meldung auf stderr (wie Auto-Ton) |
| Ziel-Neuanlage scheitert (OOM-Fehlerbereich) | Fehlerbanner „Zu wenig Grafikspeicher für diesen Ausschnitt.“ + Details; letzte Ziele bleiben, Crop-Modus bleibt an |
| Hintergrund-Pipeline-Bau scheitert | Uber-Variante bleibt in Gebrauch, Meldung auf stderr und in `LUMEN_DIAG`; kein Banner (funktional gleich) |
| Begleitdatei mit unbekannter Maskenart | „neuere Version“-Banner (N3-Text), kein Schreiben |
| Begleitdatei mit > 4 Masken einer Art / Werte außerhalb | „defekt“ (N3-Verhalten) |
| Profil-ID im Stand unbekannt | Status zeigt die ID, Korrektur gilt wie gespeichert |
| `add_mask` bei vollem Kontingent (z. B. per Menü, Wettlauf) | `None`, nichts passiert; Knöpfe sind ohnehin deaktiviert |
| Rotation lässt Ränder sichtbar | gewollt (Web), keine Meldung |
| Degenerierter Verlauf (p1 = p2) | Faktor 0, keine Meldung (Web) |

## Leistungsplan (`core_p95`)

**Frame-Sets in `tools/bench/src/measure.rs`:**

- **Gate (`core_p95`, `drag_p95`)**: `FRAME_ADJUSTMENTS` bleibt
  („combo-pv2 + vibrance 0.3 + HSL aus hsl-mix + Kurve aus curve-s“); neu
  `FRAME_EDIT` = Objektiv aus Profil `nikon-d7100-dx-wide` (distortion −0,7,
  vignette 0,3, TCA 0) + 1 Verlauf (p1 0,5/0,1 → p2 0,5/0,6, feather 0,5,
  exposure −0,8, temperature −0,2) + 1 Radial (Mitte 0,45/0,55, rx 0,3,
  ry 0,25, feather 0,6, exposure 0,5, contrast 0,2, saturation 0,15), kein
  Crop, Winkel 0. Begründung: Für jedes RAW mit Profil ist die Linse
  automatisch an; Himmelverlauf plus Lichtpunkt ist die typische
  Maskennutzung. `FRAME_EDIT` ist ein **eigenes hartes Gate
  `edit_p95` < 8,8 ms** (8 ms + 10 % Toleranz, Manuel E2 = A) auf der UHD 630
  (testbox) und auf der Referenz; `core_p95` bleibt das N3-Set (Manuel 1b).
  Ab Task 10 misst `edit` den Reglerzug (Belichtung schwankt, Masken gleich →
  Cache-Treffer der Masken-Wirkungs-Textur).
- **Neu `heavy_*`**: 4 Verläufe + 4 Radial (alle lokalen Werte ≠ 0), Linse aus
  demselben Profil plus TCA Rot 0,6 / Blau −0,6. `heavy_drag_p95` (Drag-Proxy)
  ist **neues Gate < 8 ms** auf testbox und Referenz (Ziehen bleibt flüssig im
  schlimmsten Fall); `heavy_p95` (voller Proxy) ist **neues hartes Gate
  < 9,6 ms** (8 ms + 20 % Toleranz, Manuel 2b) auf testbox und Referenz.
  Ab Task 10: `heavy` = Reglerzug (Cache-Treffer); `heavy_drag` = **Maskenzug**
  (Mitte von Radial 0 schwankt je Frame um ±1e-4, der Masken-Pass läuft in
  jedem Frame auf dem Drag-Proxy, schlimmster Fall). Zusätzlich nur zur
  Diagnose: `edit_maskpass` und `heavy_maskpass` (Masken-Pass in jedem Frame
  auf dem vollen Proxy = erster Frame nach einem Zug).
- Ausgabe in `lumen-bench`-JSON: `edit_p95_ms`, `heavy_p95_ms`,
  `heavy_drag_p95_ms`, Variante je Messung; ab Task 10 je Serie die Zahl der
  Masken-Pässe (`mask_passes`).

**Erwartung** (statisch, UHD 630): `edit_p95` ≈ 8,0 ms (7,42 + Linse ~0,2 +
2 Masken ~0,4); `heavy_p95` ≈ 9–10,5 ms (Grenze 9,6 ms: ohne Leiter
voraussichtlich rot); `heavy_drag_p95` ≈ 5–6 ms; Radeon 680M alles ≈ 2 ms.
**Gemessen nach Stufe 5** (Ledger Task 9): `edit_p95` 9,21 / 8,89,
`heavy_p95` 11,10 / 10,74 (schlechtester / Mittel). **Erwartung mit
Masken-Wirkungs-Textur** (E2-Diagnose): `edit_p95` ≈ 8,0–8,4, `heavy_p95`
≈ 8,2–8,7, `heavy_drag_p95` ≈ 5–6 ms (Abschnitt „Masken-Wirkungs-Textur“).

**Messstreuung und Arbeitsziel** (Entscheidung des Spec-Autors 33): Das
N3-Ledger nennt für `core_p95` eine Streuung von ±0,4 ms zwischen Läufen
(:58-60, gemessen 7,4–7,9 ms). Ein Ergebnis knapp unter 8 ms ist deshalb kein
grünes Gate. Task 1 misst `FRAME_EDIT` in **5 Läufen** à `--runs 5` und gilt
erst als erledigt, wenn der **schlechteste** der 5 Läufe < 8 ms liegt
(Arbeitsziel: Mittel ≤ 7,6 ms; seit E2 = A für `edit_p95`: schlechtester
< 8,8 ms, Arbeitsziel Mittel ≤ 8,4 ms, gleicher Abstand von 0,4 ms). Für `heavy_p95` gilt dasselbe mit der
Grenze 9,6 ms (schlechtester von 5 Läufen < 9,6 ms, Arbeitsziel Mittel
≤ 9,2 ms). Die Grenzen selbst bleiben; das Arbeitsziel ist nur die
Abbruchbedingung der Leiter.

**Reihenfolge im Plan:** Task 1 (vor jeder UI-Arbeit) baut Shader, Uniforms,
Varianten und das Bench-Frame-Set und misst auf testbox mit `INTEL_DEBUG=fs`.
*Nachtrag N4-Plan (Ruling 1):* aufgeteilt in Task 1 (Frame-Sets, Gates,
N3-Basis), Task 2 (GPU-Prototyp, erste Messung), Task 9 (Leiter 2–5) und
Task 10 (Masken-Wirkungs-Textur); grün sein mussten alle vier Gates als
schlechtester von 5 erst **vor Task 12** (erster App-Task). Siehe „Nachtrag
N4-Plan“ am Ende.
Liegt das Gate über dem Arbeitsziel, wird in dieser Reihenfolge nachgelegt,
jeweils messen, Ergebnis ins Ledger. Für `FRAME_EDIT` (Linse ≠ 0, also läuft
der Linsenzweig immer) helfen nur die Stufen, die die Masken- und
Linsenrechnung selbst verbilligen; was nur bei Linse = 0 spart, steht am Ende:

1. Koeffizienten-Form, Null-Masken-Wegfall, Varianten (Pflicht, ohnehin Teil
   von Task 1). Verzeichnung/Vignette nur bei ≠ 0 (uniformer Zweig, Pflicht;
   spart nur im N3-Set, nicht in `FRAME_EDIT`).
2. Rundungsgleiche Umformungen wie N3-Ledger Task 9 (gemeinsame
   Teilausdrücke, `dc`/`dr2` einmal, `eff` als `vec4`). Realistisch ≤ 0,1–0,2 ms,
   die großen Umformungen sind seit N3 Task 9 ausgeschöpft.
3. **Affine Maskenteile im Vertex-Shader:** Linear-`x` vor dem Klemmen
   (`dot(v_uv, geom.xy) + geom.z`) und Radial-`q` sind affin in `v_uv`, also
   exakt interpolierbar; der Vertex-Shader gibt sie als zusätzliche Varyings
   aus (bis 2 Verläufe + 2 Radial in den Varyings, der Rest im Fragment-Shader
   wie bisher). Auf Intel kostet jede interpolierte Komponente selbst ~1
   Befehl, der Gewinn ist also klein, aber messbar. Golden-Toleranz prüfen
   (Interpolation statt Pixel-Rechnung, Rundung im ulp-Bereich).
4. **Radialmasken per Bounding-Box überspringen:** außerhalb der um die
   Rampe erweiterten Ellipsen-Box ist m = 0 exakt (`x` klemmt auf 1); ein
   Pixel-Zweig `if (any(abs(q) > box)) { continue; }` vor dem Smoothstep. Der
   Zweig ist in großen zusammenhängenden Flächen kohärent.
5. Weitere Varianten (`LENS_STAGE`), falls der uniforme Linsenzweig Register
   kostet (hilft dem N3-Set, nicht `FRAME_EDIT`).
6. **Masken-Wirkungs-Textur** (Ansatz C′, Manuel E2 = A, ersetzt das
   frühere je Frame gerenderte Δ-Feld): für **alle** Frames mit Masken, also
   `FRAME_EDIT` und `heavy_*`; der Masken-Pass läuft nur bei geänderten
   Masken, Crop/Begradigen, Raster-Geometrie oder Zielgröße. Entwurf im
   Abschnitt „Masken-Wirkungs-Textur“. Ein Geometrie-Pass (Ansatz D) kommt
   nicht: laut E2-Diagnose ist die Linse ALU-gebunden und D spart nichts.
7. Erst wenn 1–6 erschöpft sind und eine Grenze (`edit_p95` < 8,8,
   `heavy_p95` < 9,6, `heavy_drag_p95` < 8, `core_p95` < 8) weiter reißt:
   Befund mit Messwerten an Manuel (die Grenzen bleiben; das ist der einzige
   Punkt, an dem der Builder fragen darf).

Das N3-Frame-Set allein (ohne `FRAME_EDIT`) wird zusätzlich gemessen und darf
gegenüber N3 nicht schlechter werden (Variante aus/aus, gleiche Befehlszahl
± 5 %).

**`LUMEN_DIAG=frames`** in der App rendert zusätzlich `FRAME_EDIT`; Messung auf
CachyTop wie F9, Ergebnis ins Ledger.

## Goldens

**Neue Sets** in `frontend/golden/sets.ts` (nur für die Voll-Fixtures
`Nikon_D7100` und `Nikon_1_S2_portrait`, Ruling R7). `GoldenSet` bekommt ein
optionales Feld `edit?: { crop?, straightenAngle?, lensCorrection?, masks? }`
(Wire-Form wie `ImageEditState`); `sets.json` trägt es als neuen Schlüssel
`edit`.

| Set | Adjustments | edit |
|---|---|---|
| `crop-rotate` | neutral PV2 | crop 0,10/0,15 → 0,85/0,90, Winkel 0,06 rad |
| `lens-distortion-vignette` | neutral PV2 | distortion −0,7, vignette 0,3 |
| `lens-tca` | neutral PV2 | distortion 0,3, tcaR 0,6, tcaB −0,6 |
| `mask-linear` | neutral PV2 | 1 Verlauf p1 0,3/0,2 → p2 0,6/0,7, feather 0 (harte Kante; Rampe 0,002·|p2−p1| ≈ 0,002·0,583·512 ≈ 0,6 px auf dem 512×341-Golden, ≈ 3 px auf dem 2560er-Proxy), exposure 1,0, temperature −0,3 |
| `mask-radial` | neutral PV2 | 1 Radial Mitte 0,4/0,45, rx 0,3, ry 0,2, feather 0,5, exposure −1,0, contrast 0,3, saturation 0,5 |
| `masks-max` | combo-pv2 | 4 Verläufe + 4 Radial, verschiedene Werte, Feather 0,2–0,8, eine Maske mit lokalen Werten 0, ein degenerierter Verlauf (p1 = p2) |
| `geo-combo-pv1` | combo, PV 1 | crop + Winkel −0,04 + distortion −0,3 + vignette −0,4 + 1 Verlauf + 1 Radial |

**Harness** (`frontend/golden/harness.ts:79`): ohne `edit` exakt der heutige
Aufruf (bestehende PNGs bleiben **bytegleich**, Test vor dem Commit); mit
`edit` `renderer.render(adj, false, uvTransformMatrix(crop, angle,
small.width/small.height), distortion, vignette, buildMasksUniforms(masks),
cropOutputSize(small.width, small.height, crop), tcaR, tcaB)`; dafür wird
`buildMasksUniforms` aus `Canvas.tsx` exportiert (oder in `webgl.ts`
verschoben; reiner Umzug, Frontend-Tests bleiben grün). Erzeugen auf testbox
(`cd frontend && pnpm golden`, SwiftShader).

**`lumen-gpu/tests/goldens.rs`:** `edit` lesen (serde in die
`lumen_core`-Typen, `deny_unknown_fields`), `DevelopParams` mit Geometrie und
Masken, Ausgabe in `output_size`. `UMSETZBAR_N4 = UMSETZBAR_N3` + die 7 Sets,
`NOCH_NICHT_IM_SHADER` bleibt leer, `sets.len() == 30`, **`GEPRUEFT_N4 = 70`**
(56 + 7·2). Toleranz und ΔE-Modus unverändert (max 2/255, `LUMEN_DE_MODE`).
Größe der neuen PNGs ins Ledger (Fixture-Ordner `tests-fixtures/goldens`,
nicht das lumen-core-Budget).

**`app/lumen/tests/render_path.rs`** bekommt `geo-combo-pv1` und `masks-max`,
über die App-Aktionen gesetzt (Zustand → `DevelopParams` → Shader).

## Teststrategie

- **lumen-core (rein):** Vektoren `editor_store` (oben); Unit-Tests
  `crop_display_rect`/`display_delta_to_source` (Identität bei θ = 0,
  Mitte bei θ ≠ 0 gegen direkte Matrixrechnung, Rahmen-Ecken bilden auf die
  Ecken der späteren Ausgabe ab, auch nach Griff-/Flächen-Zug am Rand bei 10°;
  erster Zug ohne Weg ändert nichts); `next_straighten_angle`
  (Schwelle, additiv); `auto_lens` (Treffer, kein Make, Brennweite fehlt,
  Grenzen inklusiv, erster Treffer); `overlay` (Griff-Positionen mit Drehung,
  Treffer-Priorität, Fläche verschieben mit Klemmen, Radius-Tasten-Semantik
  inkl. dx/dy-Rückfall und Klemmen auf 0,02..1 ohne Edit an den Grenzen
  (Nachtrag Review 2026-12: `radius_am_minimum_kein_edit`,
  `radius_am_maximum_kein_edit`, `punkt_am_rand_kein_edit`), Zeiger außerhalb des Bildes
  geklemmt); `keys` (`R`, Esc-Stufe 4, R nicht bei Texteingabe, R nicht in
  `RESERVED`); `count_by_kind`, `max_count`.
- **lumen-gpu:** Goldens 70/70 (anv, llvmpipe, radv, DX12-WARP); Layout-Tests
  `Params` (unverändert), `Geo`, `Masks`; `koeffizienten_wie_factor`;
  `varianten_gleich_uber`; Null-Masken-Wegfall bytegleich; TCA unter Schwelle
  (0,0005) = ohne TCA bytegleich; Bypass behält Geometrie/Verzeichnung, ohne
  Vignette und Masken (gegen eigenen Render ohne Adjustments); `output_size`
  und `render_to_rgba8` in Crop-Größe; Bindung 7 im Layout; Upload von
  `Geo`/`Masks` nur bei Änderung (Zähler).
- **lumen-sidecar:** neue Leseregel (vier Fälle oben); Rundreise eines
  Web-Stands mit 4+4 Masken, `crop: null`, snake_case-Aliasen; N3-Datei mit
  Masken öffnet unverändert.
- **App (kittest, Attrappen-Renderer):** Crop-Modus per Knopf, `R`, Esc
  (Reihenfolge mit Pipette), Bildwechsel setzt zurück; Rendern im Modus mit
  Identitäts-Crop (Attrappe protokolliert Parameter und Zielgröße); Verlassen
  ändert die Zielgröße; Griff ziehen = ein Undo-Schritt, mit Pause zwei;
  Seitenverhältnis 1:1 hält das Verhältnis beim Eckenziehen; Schwenken im Modus
  aus; Masken: + Verlauf viermal, fünfter Knopf deaktiviert; Liste, Auswahl,
  Löschen, Overlay nur für die gewählte; Lokal-Regler und Übergang; Undo nach
  Löschen der gewählten Maske holt die Maske zurück, die Auswahl bleibt leer
  (Lokal-Panel und Overlay verschwinden, Web); Griff-Tasten; ←/→ bei Griff-Fokus
  blättert nicht; Begradigen-Regler mit Gradanzeige, Doppelklick; Auto mit
  Attrappen-Readback (Ergebnis, Schwelle, verworfenes Ergebnis nach
  Winkeländerung); Profil-Automatik beim Öffnen ohne Begleitdatei
  (Status „(auto)“, **keine Datei geschrieben**, kein Undo-Schritt), mit
  Begleitdatei (Datei gewinnt), Regler danach → „(manuell überschrieben)“;
  „Geometrie zurücksetzen“; Pending-Banner ohne Masken/Crop/Linse; HE: alles
  deaktiviert; alle neuen IDs existieren und tragen ein Label.
- **Render über den App-Pfad:** `render_path.rs` (oben).
- **Benchmark-Gate:** neue Gates `edit_p95` < 8,8 (Manuel E2 = A),
  `heavy_p95` < 9,6 und `heavy_drag_p95` < 8 ms (testbox und Referenz),
  Unit-Test der Gate-Auswertung (`gate.rs`, `edit_p95` 8,79 besteht, 8,8
  reißt), `ci.sh` auf testbox.
- **Masken-Wirkungs-Textur:** Ungültigkeit je Auslöser der Tabelle (Treffer
  bei globalen Reglern, Bypass und Linse ohne Rastermaske; neu bei Masken,
  Crop, Begradigen, Zielgröße), zwei Einträge für vollen und Drag-Proxy,
  Textur gegen CPU-Faktoren, Goldens 70 innerhalb ±1/255 der Task-9-Tabelle.
- **Windows:** `build-windows.sh` unverändert im Ablauf; Goldens 70/70 auf
  WARP; Selbsttest lädt zusätzlich einen Stand mit Masken und Crop aus einer
  Begleitdatei und prüft gegen `geo-combo-pv1`.
- **Hand-Abnahme** auf CachyTop: Crop, Begradigen, Auto, Linse, Masken mit Maus
  und Tastatur; Orca-Durchlauf über Crop-Griffe und Maskenliste.

## Plugin-Nahtstellen

- **Befehlsbus:** alle neuen Aktionen als `builtin.*`-Befehle (Tastenbelegung);
  Plugins dürfen sie später über Menü/Tasten auslösen.
- **Panels:** `builtin.geometry`, `builtin.lens` und `builtin.masks.local` sind
  `PanelDesc`-Daten wie die N3-Sektionen. Benötigte Widgets existieren in der
  API: `Choice{Combo}` (Seitenverhältnis, UI-Param `builtin.geometry.aspect`,
  Werte 0–4; Zeichnung in `ui/panels.rs` ergänzt der Builder), `Slider`,
  `Button` (deaktivierbar über `Node.enabled`), `Label`, `Section`.
  Sichtbarkeit und Kopfzeilen-Art des Lokal-Panels sind Host-Felder von
  `BuiltinPanel`, keine `PanelDesc`-Felder („Seitenleiste“); die Plugin-API und
  ihre Sync-Tests bleiben unverändert. Lokal-Panel über `describe`:
  Titel und Präfix nach Art der gewählten Maske, Params
  `builtin.mask.{exposure,contrast,saturation,temperature,feather}` wirken auf
  die gewählte Maske. Regler-Definitionen für Nicht-Adjustment-Params
  (Bereich, Schritt, Standard, Formatierung, Wertetext) kommen in eine
  Tabelle `param_defs` neben `AdjustmentDefinition`.
- **Maskenliste ist kein Panel** (wie das Histogramm): Sie zeigt
  Editor-eigene Masken-Instanzen; Plugins haben in v1 keinen Zugriff auf
  Masken (Plugin-Spec), und eine Liste mit Auswahlzustand und Zeilenaktionen
  bräuchte neue WIT-Widgets. Kommt Maskenzugriff für Plugins, entscheidet die
  Plugin-Spec über ein Listen-Widget.
- **Overlays** sind in v1 nicht durch Plugins erweiterbar; die
  Overlay-Mathematik liegt rein in `lumen_core::editor::overlay`, damit eine
  spätere Overlay-API darauf aufsetzen kann.
- **Ereignisse:** `edit-changed` deckt Geometrie und Masken ab (History-Commit);
  `interaction` wird bei Overlay-Gesten gesetzt (GPU-Scheduler N6).
- **Edit-State:** Plugin-Werte weiterhin nie in Masken oder `adjustments`.

## Abnahme

- [ ] `make -C desktop ci` grün auf testbox; `ci.sh` grün bis auf die in N3
      bekannten Punkte; Goldens **70/70** inkl. DX12-WARP.
- [ ] `lumen-bench --gate testbox`: `edit_p95` (`FRAME_EDIT`) < 8,8 ms auf der
      UHD 630 (schlechtester von 5 Läufen), `heavy_p95` < 9,6 ms,
      `heavy_drag_p95` < 8 ms, `core_p95` (N3-Set) < 8 ms;
      N3-Frame-Set nicht langsamer als in N3 (Ledger mit
      `INTEL_DEBUG=fs`-Zahlen).
- [ ] `LUMEN_DIAG=frames` auf CachyTop mit `FRAME_EDIT`: `edit_p95_ms` < 8,8.
- [ ] Crop mit allen Griffen, Fläche, Seitenverhältnissen, Tasten; Rahmen =
      Ergebnis auch bei 10° und außermittigem Crop (Sichtprüfung + Test).
- [ ] Begradigen per Regler und Auto auf einem schiefen Horizont-Foto aus dem
      Korpus; wiederholtes Auto konvergiert.
- [ ] D7100-RAW: Profil-Automatik greift, Status „(auto)“, keine
      Begleitdatei beim Öffnen; Regler → „(manuell überschrieben)“.
      Z6III-RAW: kein Profil (die 18 Profile in `infra/lensfun/profiles.json`
      kennen nur die D7100, kein Z-Modell), Status „Kein Profil“, keine
      Begleitdatei beim Öffnen. JPEG mit D7100-EXIF: keine Automatik.
- [ ] 4 + 4 Masken anlegen, bearbeiten, löschen, Undo/Redo; Overlay nur für die
      gewählte; Ziehen flüssig.
- [ ] Eine im Web bearbeitete Datei (Edit-State mit Masken, Crop, Linse als
      `.lumen`) öffnet in der App gleich aussehend (Sichtvergleich mit dem
      Web-Editor) und bleibt nach Speichern ohne Änderung gleich.
- [ ] Begleitdatei mit `{"type":"raster",…}` → Banner „neuere Version“, Datei
      unberührt.
- [ ] Orca-Durchlauf und Windows-Selbsttest dokumentiert.

## Offen für den Builder

Entscheidet der Builder selbst und trägt es im N4-Ledger ein:

- Modulschnitt in `app/lumen/src/ui/overlay/` und `lumen_core::editor::overlay`.
- Genaue Strichstärken, Schatten unter Griffen für Kontrast auf hellen Bildern.
- Ob die Hintergrund-Pipelines beim Start oder beim ersten Bild gebaut werden.
- Die konkreten Werte in `masks-max` (Vorgaben oben einhalten).
- Ob die zweite Vektor-Datei nötig ist.
- Reihenfolge der Ansagetexte, solange sie in `strings.rs` stehen.
- Ob Stufe 3 der Leistungsleiter (Varyings) 2+2 oder weniger Masken abdeckt.

Die Fragen an Manuel sind beantwortet: siehe „Entscheidungen Manuel zu den
offenen Punkten“.

## Entscheidungen Manuel zu den offenen Punkten (2026-12-01)

1. **(b)** `core_p95` bleibt das N3-Set; `FRAME_EDIT` (Linse + 1 Verlauf + 1 Radial) wird ein eigenes, gleich
   hartes Gate `edit_p95` < 8 ms (testbox und Referenz). **Geändert durch E2 = A (Punkt 4): < 8,8 ms.**
2. **(b) mit Toleranz:** `heavy_p95` (4+4 Masken, Linse, TCA, voller Proxy) ist ein **hartes** Gate mit
   +20 % Toleranz: `heavy_p95` < 9,6 ms (8 ms × 1,2). `heavy_drag_p95` bleibt hart < 8 ms. Reichen die
   Stufen der Leistungsleiter dafür nicht, kommt das Δ-Feld (Stufe 6) in N4. Grenzen nicht weiter lockern.
   (Stufe 6 ist seit E2 = A die Masken-Wirkungs-Textur, Punkt 4.)
3. **(b)** Der KI-Masken-Meilenstein kommt nach N9 (nach der Web-Abschaltung); N4 trägt ihn so in Roadmap
   und Desktop-Spec-Tabelle ein.
4. **E2 = A (2026-12-02):** Gecachte Masken-Wirkungs-Textur: Die gemeinsame Wirkung aller parametrischen
   Masken (später auch Rastermasken) wird nur dann in eine `Rgba16Float`-Textur gerendert, wenn sich
   Masken, Crop/Geometrie oder Zielgröße ändern; der Develop-Pass liest je Pixel einen Wert, statt die
   Masken auszuwerten. `edit_p95` bekommt wie heavy eine Toleranz von +10 %: **hartes Gate
   `edit_p95` < 8,8 ms** (testbox und Referenz). `heavy_p95` < 9,6, `heavy_drag_p95` < 8 und
   `core_p95` < 8 bleiben. Der bisherige Task 10 (Δ-Feld) entfällt; ein Linsen-/Geometrie-Pass kommt
   nicht, weil die E2-Diagnose zeigt, dass die Linse ALU-gebunden ist und ein Geometrie-Pass nichts spart.
   Grenzen nicht weiter lockern. Entwurf: Abschnitt „Masken-Wirkungs-Textur“.

Zur Kenntnis (bewusste Abweichungen vom Web, von Manuel jederzeit umkehrbar): exakter Crop-Rahmen bei
Drehung (Entscheidung 3), Radial-Griffe auf der exakten Ellipse (4), Profil-Automatik ohne Undo-Schritt (5),
Griffe/Striche in konstanter Bildschirmgröße und Crop-Knopf ohne Bild deaktiviert (27), Pipette löst bei
Griff-Zug nicht aus (26).

## Entscheidungen Manuel

Verbindlich, Stand 2026-12-01:

1. **N4 = Gleichstand mit dem Web-Editor:** Crop, Begradigen und
   Auto-Straighten, Objektivkorrektur (Verzeichnung, TCA, Vignette,
   Lensfun-Profile wie im Web), 4 lineare + 4 radiale Masken mit Overlays und
   Masken-Panel.
2. **KI-Masken** (Motiv/Himmel/Person) sind **nicht** in N4; sie werden ein
   eigener späterer Meilenstein (nach N9, siehe oben 3b).
3. **Option c:** N4 baut das Fundament (Maskendarstellung, GPU-Bindungen und
   Uniform-Layout, Begleitdatei-Format, Editor-Zustand), damit spätere
   Raster-/Pixelmasken (z. B. eine KI-Abdeckungs-Textur je Maske) ohne Umbau
   dazukommen. N4 liefert nur linear/radial.
4. Aus N3 weiter gültig: `.lumen` bleibt der Bearbeitungsspeicher (Masken im
   `editState`-Wire-Format wie heute); Test-IDs = Web-`data-testid`-Namen;
   deutsche UI mit echten Umlauten; keine Arbeit an `ui()`; Grenzen werden nie
   gelockert (`core_p95` < 8 ms auf der UHD 630 hart; reißt N4 sie, behebt N4
   das); der Drag-Proxy existiert.
5. **E2 = A (2026-12-02):** gecachte Masken-Wirkungs-Textur (`Rgba16Float`,
   neu gerendert nur bei Änderung von Masken, Crop/Geometrie oder Zielgröße);
   hartes Gate `edit_p95` < 8,8 ms (+10 %, testbox und Referenz);
   `heavy_p95` < 9,6, `heavy_drag_p95` < 8, `core_p95` < 8 bleiben; der
   Δ-Feld-Task und ein Geometrie-Pass entfallen; Grenzen nicht weiter lockern
   (Wortlaut in „Entscheidungen Manuel zu den offenen Punkten“, Punkt 4).

## Entscheidungen des Spec-Autors (zum Gegenlesen)

1. GPU: Ansatz B (CPU-Koeffizienten ohne Division, `vec4`-Lokalwerte,
   Null-Masken-Wegfall, Varianten `MASK_STAGE`/`TCA_STAGE`); Δ-Feld nur als
   Stufe 6 der Leistungsleiter und nur für `heavy_*`; Geometrie-Pass nach N5.
   *Überholt durch Manuel E2 = A:* Stufe 6 = gecachte Masken-Wirkungs-Textur
   für alle Frames mit Masken.
2. Masken-Fundament: Art nur in `MaskShape`, kein `#[non_exhaustive]`, feste
   Slot-Basen je Art, `counts.z` und Bindung 7 für Raster reserviert,
   Rastermasken im Quellbildraum bei `src_uv`, parametrische in `v_uv`.
3. Crop-Rahmen exakt über `crop_display_rect`; bei Winkel 0 identisch mit
   dem Web (Rechnen und Klemmen siehe 25).
4. Radial-Ellipse exakt gedreht gezeichnet; rx-/ry-Griffe auf der exakten
   Ellipse (`inverse(c+(rx,0))`), nicht auf die Achse projiziert wie im Web
   (gleich bei Winkel 0); Zieh-Rechnung wie Web.
5. Profil-Automatik als Teil des Anfangszustands: kein Undo-Schritt (Web:
   einer), keine Nutzeränderung, kein Schreiben beim Öffnen; Begleitdatei
   gewinnt.
6. Neue Uniform-Puffer `Geo` (Bindung 5) und `Masks` (6) statt `Params` zu
   vergrößern; Upload nur bei Änderung.
7. `v_uv` im Vertex-Shader aus der UV-Matrix; Verzeichnung und Vignette nur bei
   ≠ 0 (uniformer Zweig), TCA mit Web-Schwelle 0,001.
8. `FRAME_EDIT` (Profil `nikon-d7100-dx-wide` + 1 Verlauf + 1 Radial) wird
   gemessen und als eigenes Gate `edit_p95` < 8 ms verlangt (Manuel 1b; seit
   E2 = A < 8,8 ms);
   neue Gates `heavy_drag_p95` < 8 ms und `heavy_p95` < 9,6 ms (Manuel 2b).
9. Feste Leiter der Gegenmaßnahmen mit Messung vor der UI-Arbeit; Rückfrage an
   Manuel erst nach Stufe 5 (`FRAME_EDIT`) bzw. 6 (`heavy_p95`,
   `heavy_drag_p95`).
10. Hintergrund-Thread `lumen-pipelines` für Varianten, Uber-Variante bis dahin.
11. Render wird übersprungen, wenn Parameter und Ziel gleich sind.
12. Auto-Straighten per asynchronem Readback mit Generationsprüfung,
    Flächenmittelung statt `drawImage`; `Polite`-Ansage ohne Ergebnis.
13. Maskenliste als fester Seitenleisten-Block (kein `PanelDesc`); Lokal-Panel,
    Geometrie und Objektiv als `PanelDesc` mit `param_defs`.
14. „Seitenverhältnis“ statt Web-„Aspect-Ratio“ als Beschriftung (Test-ID
    bleibt `aspect-select`).
15. Begradigen-Wertanzeige mit Punkt wie im Web („2.5°“).
16. Begleitdatei: Format 1 unverändert; neue Leseregel „unbekannter Tag in
    getaggter Union = neuere Version“.
17. 7 neue Golden-Sets nur für die zwei Voll-Fixtures, `GEPRUEFT_N4 = 70`;
    bestehende PNGs müssen bytegleich bleiben.
18. `render_to_rgba8` rendert in `output_size` und wartet ohne `try_recv`-
    Wettlauf (`recv_timeout(10 s)`).
19. Overlay-Griffe als `Role::Group` mit Positions-Wertetext; Ansagen für
    Crop-Modus und Masken-Anlage/-Löschen.
20. `R` aus `RESERVED` in echte Belegung; Esc-Stufe 4 „Crop-Modus verlassen“;
    Overlay-Griffe sperren ←/→-Blättern, nicht die Einzeltasten.
21. `aspect` bleibt beim Bildwechsel erhalten, der Crop-Modus nicht (Web).
22. Keine neue Crate-Abhängigkeit.

Nachgetragen nach Builder-Check und Kritik (2026-12-01):

23. Profil-Automatik nur bei `SourceFormat::Raw(_)`; `format` wandert mit
    `StageEvent::Editable`/`LoaderEvent::Editable` in die App (nicht am
    Vorhandensein von `RawMeta`, das auch JPEG/TIFF per EXIF füllen).
24. Profil-Automatik in der Ereignisfolge: eine Funktion
    `default_state_for_open_image()` an genau den drei Stellen, die heute den
    Standard-Stand einsetzen (`try_become_editable` ohne passende Datei,
    `ForeignUnchanged`, „Verwerfen“); jeweils vor `autosave.loaded` bzw. mit
    `set_baseline`; alle Wege, die einen vorhandenen Stand übernehmen, bleiben
    ohne Automatik.
25. Crop rechnen und klemmen nur in Quell-UV (`display_delta_to_source`,
    `update_crop_on_drag` auf dem Quell-Crop, `clamp_crop_rect`); Rahmen immer
    aus dem gespeicherten Crop; Rahmen/Griffe dürfen bei Drehung über das
    Bildrechteck hinausragen.
26. WB-Pipette und Overlays wirken beide (Web); Klick ohne Ziehen setzt den
    WB-Punkt auch auf einem Griff, ein Griff-Zug nicht.
27. Griffe und Striche in konstanter Bildschirmgröße (Web skaliert mit dem
    Zoom); Crop-Knopf ohne bearbeitbares Bild deaktiviert (Web nie).
28. Undo nach Löschen der gewählten Maske stellt die Maske, nicht die Auswahl
    wieder her (Web-Semantik).
29. Lokal-Panel ohne Kopfzeile, Sichtbarkeit/Kopfzeilen-Art/Container-Test-ID
    als Host-Felder von `BuiltinPanel` (Plugin-API unverändert); 7 Panels in
    fester `after`-Kette, Lokal-Panel immer in `descs()`; Maskenliste als
    Einschub vor `builtin.masks.local`.
30. Masken mit nicht-endlichen Werten werden nicht gepackt (Beitrag 0).
31. Varianten je Ausgabeformat (App: 4 Pipelines); Goldens prüfen die
    spezifische Variante; Fallback auf Codegen-Konstanten, falls `override`
    in der `INTEL_DEBUG`-Prüfung Restkosten zeigt.
32. `pub type EditMask = PresetMask` schon in N4 für den Edit-State-Pfad.
33. Arbeitsziel der Leistungsleiter: schlechtester von 5 Läufen < 8 ms
    (Mittel ≤ 7,6 ms), wegen ±0,4 ms Streuung; neu geordnete Leiter mit
    Vertex-Varyings und Radial-Bounding-Box, Δ-Feld nur für `heavy_*`.
    Seit E2 = A: `edit_p95` schlechtester < 8,8 ms, Arbeitsziel Mittel
    ≤ 8,4 ms; Stufe 6 = Masken-Wirkungs-Textur für alle Masken-Frames.
34. Masken-Wirkungs-Textur (E2 = A): nur die Maskensumme ohne globale Werte,
    zwei Cache-Einträge (voller und Drag-Proxy), Linsen-Geometrie nur bei
    Rastermasken im Schlüssel (parametrische Masken liegen in `v_uv`),
    Bindung 8 für Develop, Variantenmenge unverändert; `heavy_drag` misst ab
    Task 10 den Maskenzug (Pass in jedem Frame) als schlimmsten Fall.

## Nachtrag N4-Plan (Task 20, 2026-12-03)

Was der Plan (`docs/superpowers/plans/2026-12-01-n4-geometry-masks.md`,
Builder-Rulings 1–13) gegenüber dieser Spec geändert hat, und wie es gebaut
wurde. Messwerte und alle Task-Rulings: N4-Ledger.

1. **Reihenfolge (Ruling 1).** Der Spec-Task 1 wurde geteilt: Task 1 =
   Frame-Sets, harte Gates `edit_p95`/`heavy_p95`/`heavy_drag_p95`,
   Messskripte (`bench5.sh`, `shader-stats.sh`), N3-Basis; Task 2 =
   GPU-Prototyp (UV im Vertex-Shader, Linsenstufen, gepackte Masken,
   Varianten) und erste Messung; Task 9 = Leiter Stufen 2–5; Task 10 =
   Masken-Wirkungs-Textur (E2 = A). Die Erledigt-Bedingung „schlechtester von
   5 unter der Grenze“ galt für alle vier Gates **vor Task 12**. Erfüllt nach
   E3 (a): `core_p95` 7,65 / 7,33, `edit_p95` 8,62 / 8,49, `heavy_p95`
   8,99 / 8,80, `heavy_drag_p95` 5,19 / 4,40 ms (schlechtester / Mittel). Das
   Arbeitsziel `edit_p95` Mittel ≤ 8,4 wurde knapp verfehlt (8,49); nach
   Ruling 1 nur Ledger und Bericht, kein Blocker.
2. **Heavy-Werte (Ruling 3)** fest im Plan, von keiner Leiterstufe geändert:
   Verlauf i = 0..3 `p1 (0,1 + 0,2·i, 0,05)`, `p2 (0,9 − 0,2·i, 0,95)`,
   Feather `0,3 + 0,1·i`, Belichtung `0,2·(i+1)·(−1)^i`, Kontrast 0,1,
   Sättigung −0,1, Temperatur `0,05·(i+1)`; Radial i: Mitte
   `(0,4 + 0,2·(i % 2), 0,4 + 0,2·(i / 2))`, rx 0,45, ry 0,4, Feather 0,5,
   Belichtung 0,3, Kontrast −0,1, Sättigung 0,2, Temperatur −0,1; Linse
   `nikon-d7100-dx-wide` + TCA Rot 0,6 / Blau −0,6; kein Crop, Winkel 0.
   Jede Radial-Box deckt ≥ 60 % des Bildes (Test, tatsächlich 76,5 %), damit
   ein Bounding-Box-Sprung das Set nicht billig macht.
3. **Zwei Prüfungen statt einer (Ruling 5).** (a) Kosten des
   `override`-Mechanismus: `STATS plain` gegen `codegen-plain` (gleiche Quelle
   mit `const … = false`); nach Stufe 5 gleich (381 Befehle), also kein
   Wechsel auf Codegen-Konstanten (Entscheidung 31 bleibt beim `override`).
   (b) Kosten der immer vorhandenen Linse/`v_uv` gegen den N3-Shader: nur mit
   Stufe 5 (`LENS_STAGE`) lösbar, deshalb wurde Stufe 5 Pflicht; das N3-Set
   läuft jetzt mit 381 statt 390 Befehlen (−2,3 %).
4. **f64-UV-Matrix (Ruling 11).** `lumen_core::transform` hat
   `uv_transform_matrix_f64`, `invert_uv_transform_f64`, `apply_uv_f64` und
   `UvMat3F64`; `crop_display_rect` und die ganze Overlay-Mathematik rechnen in
   f64 (Toleranz 1e-9), alles über `UvMat3` (f32) und GPU-Vergleiche 1e-6.
5. **Overlay-Daten wie gebaut** (`lumen_core::editor::overlay`):
   `OverlayCtx { image, crop, angle, aspect, crop_mode }` mit `forward()`/
   `inverse()`; `HandleId { Crop(CropHandle), CropMove, LinearP1, LinearP2,
   RadialCenter, RadialRx, RadialRy }`; `OverlayEdit { Crop(CropRect),
   LinearPoint { id, which, uv }, RadialCenter { id, uv }, RadialRadii { id,
   rx, ry } }` (Crop schon `clamp_crop_rect`-fest, Radien noch nicht geklemmt;
   die App wendet die Bearbeitung auf die Maske `id` an, Ruling 13);
   `DragStart { pointer, crop, mask: Option<MaskInstance> }` — jeder Zug rechnet
   absolut ab dem Zustand bei Zug-Beginn (Web `rectAtStart`). Funktionen
   `crop_frame`, `crop_handles`, `mask_handles`, `radial_outline`,
   `hit_test(ctx, pointer, selected)` (Maskengriffe vor Crop-Griffen vor
   Crop-Fläche, Crop nur im Modus), `drag`, `nudge`, `position_value`,
   `position_text`; Trefferfläche `HANDLE_HIT_PX` = 24 px.
6. **Bindung 6.** Stufe 3 (Varyings im Vertex-Shader) wurde gemessen und
   zurückgenommen (+0,18 ms edit); Bindung 6 bleibt `FRAGMENT`. Seit E3 (a)
   liest Develop sie nicht mehr (Schalter `Params.mask_effect_on`, früher
   `_pad1b`, Offset 60), nur der Masken-Pass. Stufe 4 (Radial-Box) ebenfalls
   gemessen und zurückgenommen.
7. **Bindung 8 und Masken-Pass wie gebaut (Task 10, E3).** `MASK_EFFECT_FORMAT`
   = `Rgba16Float`, `MASK_EFFECT_ENTRIES` = 2 (LRU, voll + Drag-Proxy);
   Schlüssel `MaskEffectKey { size, masks (gepackte Bytes), uv (12 × u32),
   raster }`; Pipeline `mask-effect` aus `shared.wgsl` + `mask_effect.wgsl`,
   aufgezeichnet vor `develop` im selben Encoder nur bei Fehlschlag (nie bei
   Bypass oder ohne gepackte Maske); Develop liest Bindung 8 nur bei
   `mask_effect_on` = 1, sonst 1×1-Nullplatzhalter. Cache leert sich bei
   Geräteverlust; `invalidate_mask_effects()` für die App nach OOM. E3 (d)
   (Vignette in den Masken-Pass) nur als Sonde gemessen und verworfen (ein
   fünfter Wert passt nicht verlustfrei in `Rgba16Float`, die R16-Sonde war
   langsamer).
8. **Pipeline-Zahl** statt „genau 4 Pipelines“ (Entscheidung 31): 8
   Develop-Varianten (`MASK_STAGE` × `TCA_STAGE` × `LENS_STAGE`, Labels
   `develop-m{0|1}-t{0|1}-l{0|1}`) + 1 Pipeline `mask-effect` je `Developer`.
   `Developer::new` baut nur `UBER`, der Thread `lumen-pipelines` die übrigen 7.
