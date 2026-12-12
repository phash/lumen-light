# Lumen Desktop · N8 Export (`lumen-export`): JPEG/PNG/TIFF 16, sRGB-ICC, Stapel

Stand: 2026-12-11 · Basis `main` nach N6 (#84) · Meilenstein N8 aus
`docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` („Desktop-Spec“,
Abschnitt „lumen-export“, Entscheidungen 11 und 12, Leistungsziel „Export Z6III (24 MP) als
JPEG < 3 s“). Grundlagen: N5-Spec `2026-12-04-n5-detail-design.md` („Offene Punkte fuer N8“),
N6-Spec `2026-12-05-n6-catalog-design.md` (Bibliothek, Auswahl, Jobleiste, GPU-Scheduler,
Anti-Ziel „nichts auf der Karte schreiben“), Web-Export `frontend/src/editor/export.ts` und
`ExportDialog.tsx` (Testids).

Entscheidung Manuel 2026-12-11: Ansatz **A** (Dialog mit festen Vorgaben, Stapel im Hintergrund).
Reihenfolge: N8 vor N7. Bewusste Entscheidungen des Spec-Autors stehen als **E1…** am Ende.

## Intent und Warum

Bis N6 kann Lumen Desktop sichten und bearbeiten, aber kein Bild herausgeben. Ohne Export ist
die App kein Ersatz fuer den Web-Editor; N8 ist der letzte fehlende Baustein des ersten
nutzbaren Produkts (Desktop-Spec: N0–N2, reduzierte N6, N8). Danach kann der Web-Editor
abgeschaltet werden.

Ueblicher Fall (Annahme des Spec-Autors, Manuel hat nicht widersprochen): ausgewaehlte Bilder
als JPEG fuers Netz oder zum Weitergeben; seltener volle Aufloesung oder TIFF 16 zum
Weiterbearbeiten in einem anderen Programm. Export soll sich anfuehlen wie Lightroom: Auswahl
markieren, Strg+E, Vorgabe waehlen, Enter, weiterarbeiten, waehrend der Stapel laeuft.

## Ziele

1. Export des aktuellen Bildes aus dem Editor und der Auswahl (Stapel) aus der Bibliothek.
2. Formate JPEG (8 bit, Qualitaet 1–100), PNG (8 bit), TIFF (16 bit, unkomprimiert oder Deflate).
3. Volle Aufloesung des Ergebnisses (nach Crop/Drehung) oder lange Kante N px (nur verkleinern).
4. Pixel = was der Editor in voller Aufloesung zeigen wuerde: dieselben GPU-Paesse, dieselben
   Parameter, keine eigene Export-Pipeline.
5. sRGB mit eingebettetem ICC-Profil in jeder Datei.
6. Metadaten: Standard „Kamera und Objektiv“ (Liste unten), wahlweise „keine“. Nie GPS.
7. Stapel im Hintergrund mit Fortschritt in der Jobleiste und Abbruch; Editor und Bibliothek
   bleiben bedienbar und fluessig (GPU hinter `GpuScheduler`).
8. Nie eine bestehende Datei ueberschreiben, nie eine halbe Datei unter Endnamen.

## Nicht-Ziele (v1)

- Andere Farbraeume (Adobe RGB, P3, ProPhoto), Monitor-Farbmanagement (Desktop-Spec 12, PV3).
- Benutzerdefinierte, gespeicherte Export-Vorgaben (nur drei feste Vorgaben + zuletzt benutzte
  Werte).
- Ausgabeschaerfung, Wasserzeichen, Umbenennungs-Muster mit Platzhaltern, Groessen in cm/dpi.
- Export nach WebP/AVIF/JPEG XL, DNG.
- Volle EXIF-Kopie (es gibt keine rohen EXIF-Bytes, siehe E7), XMP-/IPTC-Ausgabe, Bewertung
  oder Label in die Exportdatei.
- Kommandozeilen-Export als Funktion fuer Nutzer (intern als Testhaken erlaubt, E12).
- Hochskalieren.

## Anti-Ziele (waere ein Fehlschlag, auch wenn es „funktioniert“)

- Export sieht anders aus als der Editor (Kachelnaehte, Helligkeits- oder Rauschspruenge,
  andere Schaerfe als die 1:1-Ansicht spaeter in N7 zeigt).
- Export bringt das UI zum Ruckeln oder blockiert den UI-Thread.
- Export schreibt auf eine Speicherkarte (N6 A47) oder ueberschreibt/zerstoert eine Datei.
- Export liest den Edit-State anders als der Editor ihn beim Oeffnen bilden wuerde (z. B. ohne
  Objektivprofil-Automatik fuer RAWs ohne Bearbeitung).

## Ansaetze

| | Ansatz | Abwaegung |
|---|---|---|
| **A** (gewaehlt) | Dialog mit drei festen Vorgaben („Web“, „Voll“, „TIFF 16“), Felder aenderbar, letzte Werte gespeichert; Ziel `Export/` neben dem Original oder fester Ordner; Stapel im Hintergrund mit Jobleiste | deckt Einzelbild und Stapel ab, wenig UI, keine Vorgaben-Verwaltung |
| B | wie Web: Format/Qualitaet/Breite, Dateidialog je Export | schnell gebaut, fuer Stapel unbrauchbar (kein Ziel, keine Namensregel) |
| C | A plus `lumen --export` ohne Fenster | Skripting, aber Zusatzaufwand und weitere stabile Schnittstelle; nur als interner Testhaken (E12) |

Manuel hat am 2026-12-11 **A** gewaehlt.

## Verhalten

### Einstieg

- Befehl `builtin.file.export` („Exportieren …“), Taste **Strg+E** (heute in `RESERVED` als
  „N8 Export“, wird echte Bindung), Menue Datei, in der Bibliothek zusaetzlich Knopf in der
  Stapelleiste (`batch_bar.rs`).
- Editor: exportiert das offene Bild mit dem **aktuellen** Edit-State im Speicher (auch wenn der
  Autosave noch aussteht). Aktiv, sobald ein Bild bearbeitbar ist.
- Bibliothek: exportiert die Auswahl; ohne Auswahl das aktive Bild; ohne beides deaktiviert.
  Offline-Bilder werden im Dialog gezaehlt („2 Bilder offline, werden uebersprungen“) und nicht
  in den Stapel genommen.

### Dialog (Modal, Vorbild `library/card_dialog.rs`)

```
┌ Exportieren — 12 Bilder ────────────────────────────┐
│ Vorgabe   (•) Web   ( ) Voll   ( ) TIFF 16           │
│ Format    [JPEG ▾]     Qualität [ 85 ]               │
│ Größe     ( ) Original  (•) Lange Kante [ 2048 ] px  │
│ Metadaten (•) Kamera und Objektiv  ( ) Keine         │
│ Ziel      (•) Ordner „Export“ neben dem Original     │
│           ( ) Fester Ordner  [~/Bilder/Export] […]   │
│ 2 Bilder offline, werden übersprungen.               │
│                         [Abbrechen]  [Exportieren]   │
└──────────────────────────────────────────────────────┘
```

- Vorgaben: **Web** = JPEG 85, lange Kante 2048, Kamera und Objektiv; **Voll** = JPEG 92,
  Original; **TIFF 16** = TIFF 16 bit, Deflate, Original. Aendern eines Feldes laesst die
  Vorgabe-Auswahl auf keiner stehen; die Werte bleiben.
- Qualitaet nur bei JPEG; TIFF-Kompression (Keine/Deflate) nur bei TIFF; PNG ohne Optionen.
- Lange Kante 256–16384; groesser als das Ergebnis = Original (nie hochskalieren).
- Zuletzt benutzte Werte (inkl. Ziel und fester Ordner) in `settings.toml` `[export]`
  (Abschnitt wie `[library]`, `from_table`/`to_table`, unbekannte Schluessel bleiben).
- Enter = Exportieren, Esc = Abbrechen (`builtin.escape`), Fokus startet auf „Exportieren“.
- „Fester Ordner …“ oeffnet den Ordnerdialog (`rfd`, wie Datei oeffnen).

### Ziel und Dateinamen

- `<stamm>.<jpg|png|tif>`, `<stamm>` = Dateiname des Originals ohne letzte Endung
  (`DSC_0001.NEF` → `DSC_0001.jpg`).
- Existiert der Name (auch aus demselben Stapel, z. B. zwei `IMG_0001` in einen festen Ordner):
  `<stamm>-2`, `-3`, … Nie ueberschreiben.
- Schreiben atomar: Temp-Datei im Zielordner, `fsync`, `rename` ohne Ueberschreiben
  (Linux `renameat2(RENAME_NOREPLACE)` bzw. `link`+`unlink`, Windows `MoveFileExW` ohne
  `REPLACE_EXISTING`), Verzeichnis-`fsync` auf Linux. Kollision beim `rename` = naechster Name.
- Ziel „neben dem Original“: `<ordner des originals>/Export/`, wird bei Bedarf angelegt. Liegt das
  Original auf einer erkannten Karte (Kartenwurzel aus N6) oder ist der Ordner nicht beschreibbar,
  scheitert dieses Bild mit Meldung (kein stiller Ausweichordner, E9). Ein **fester Ordner** auf
  einer erkannten Karte wird schon im Dialog abgelehnt („Exportieren auf die Speicherkarte ist
  nicht möglich.“, Exportieren-Knopf aus), E15.

### Fortschritt, Abbruch, Fehler

- Der Stapel erscheint in der Jobleiste wie Katalog-Jobs: „Export 5 / 12“, Abbrechen-Knopf.
  Mehrere Exporte nacheinander starten = eigene Jobs, laufen nacheinander (FIFO).
- Abbruch: laufendes Bild wird verworfen (Temp-Datei geloescht), fertige Dateien bleiben.
- Fehler je Bild (offline geworden, Decode-Fehler, Ziel nicht beschreibbar, Platte voll) halten
  den Stapel nicht an. Am Ende Meldung in der Jobleiste: „12 exportiert, 1 Fehler“; Klick zeigt
  die Liste (Datei + deutscher Grund). Platte voll bricht den restlichen Stapel ab (alle weiteren
  wuerden auch scheitern).
- Ende ohne Fehler: kurze Meldung „12 Bilder exportiert“ mit Knopf „Ordner öffnen“ (bei einem
  gemeinsamen Zielordner; Systemaufruf wie `xdg-open`/`explorer`).
- Beenden der App mit laufendem Export: Rueckfrage „Export laeuft (5 / 12). Beenden bricht ihn ab.“

## Pixel-Pipeline

### Quelle und Edit-State

- **Quelle**: voller Decode (`DecodeMode::Full`, `Rgb16Image`, Orientierung angewandt). Editor:
  `Loader.full` wiederverwenden, sonst warten bis `Full` da ist. Stapel: eigener Decode je Bild auf
  einem Hintergrund-Worker (`CpuBudget`), hoechstens **2 Bilder gleichzeitig im Speicher** (Decode
  + GPU + Encode in einer Pipeline, ~150 MB je 24-MP-Quelle).
- **Edit-State im Stapel**: ueber den Katalog (`Catalog::load_edit`, Ereignis `CatalogEvent::Edit`).
  Kein State = derselbe Startzustand wie beim Oeffnen im Editor
  (`default_state_for_open_image()`, inkl. Objektivprofil-Automatik fuer `SourceFormat::Raw`).
  Startregel **genau wie der Editor** (`try_become_editable`): Katalog-Eintrag, sonst passende
  Begleitdatei, sonst Standard. Bei neuerer oder defekter Begleitdatei oeffnet der Editor mit
  Hinweis und dem Katalogstand; der Export nimmt denselben Stand und schreibt einen Hinweis in die
  Ergebnisliste („Begleitdatei neuer als Katalog, Katalogstand exportiert“), scheitert aber nicht
  (E14). Ist das Bild gerade im Editor offen, gilt dessen Stand im Speicher; vor dem Stapelstart
  wird ein ausstehender Autosave sofort ausgeloest.
- **Rauschmodell**: `estimate_noise(voll, 2)` aus dem vollen Decode, einmal je Bild, global, nie
  je Kachel (N5). Im Editor das vorhandene volle Modell wiederverwenden.

### Render in Kacheln (`lumen-gpu`)

- Neuer Render-Weg `ExportRenderer` (Name Builder) in `lumen-gpu`: rendert das Ergebnis in voller
  Ausgabegroesse `output_size(src, params)` als Folge von **Ausgabe-Kacheln**.
- Je Kachel: Quellbereich = Bild der Kachel unter der UV-Abbildung (Crop, Winkel, Linse inkl.
  Verzeichnung/TCA), umschliessendes Rechteck + **Rand ≥ 64 Texel** (Starlet 62 + Detail-Cache 2,
  N5), geklemmt an die Quelle. Dieser Ausschnitt wird hochgeladen; Entrauschen, Detail-Cache,
  Masken-Wirkung und Develop laufen auf dem Ausschnitt mit einer um den Ausschnitt korrigierten
  UV-Matrix; vom Ergebnis wird nur das Kachelinnere uebernommen.
- **Aufloesungsabhaengige Groessen** (Entrauschen-Sigma ueber `model.scaled(lange_kante)` und
  `level_uniforms(model, long_edge)`, Detail-/Schaerfe-Radien) beziehen sich immer auf die
  **ganze** Quelle bzw. die ganze Ausgabe, nie auf den Ausschnitt. Dafuer bekommt der Render-Weg
  explizite Bezugsgroessen statt sie aus der Texturgroesse abzuleiten.
- Masken-Wirkung wird in Ziel-Pixeln gelesen (`textureLoad(mask_effect, vin.pos.xy)`) und daher je
  Kachel mit derselben Kachel-Matrix gerendert. Masken-Koordinaten bleiben im Quell-UV der ganzen
  Quelle.
- Ausgabeformat der Kachel **Rgba16Float** (16-bit-Weg fuer TIFF und genauere Verkleinerung),
  Readback Rgba16Float → `u16`. Half hat im Bereich 0,5–1 Stufen von 1/2048, Quelle und
  Zwischenstufen (`denoised`) sind ebenfalls Half: TIFF 16 hat effektiv ~11 Bit Genauigkeit,
  deutlich mehr als 8 bit, aber nicht volle 16 Bit (E13). Der Test „nicht nur `<<8`“ prueft das (Shader schreibt sRGB-kodiert 0..1, geklemmt). JPEG/PNG werden aus
  den 16-bit-Werten gerundet. `ReadbackPass` kann heute nur Rgba8: Erweiterung oder eigener
  Readback im Export-Weg (Builder).
- **Kachelgroesse** so, dass jeder Pass unter `MAX_BG_SUBMIT_MS` (4 ms) vorhergesagt bleibt
  (`GpuScheduler`, `Admit::TooBig` = Kachel verkleinern). Kein Pass darf das Budget umgehen.
- Ein **Cache-Weg** wird nicht benutzt (`render_uncached`-Art): Export-Texturen sind einmalig und
  fallen nach der Kachel weg; die Editor-Caches (LRU) bleiben unberuehrt.
- Die Kachelung ist ein reines Speicher-/Budget-Mittel: **eine Kachel = ganzes Bild muss
  dasselbe Ergebnis liefern** (Test, siehe unten).

### Korreliertes Rauschen in voller Aufloesung (offener Punkt aus N5)

Auf dem Proxy ist das Rauschen fast weiss, in voller Aufloesung durch Demosaik korreliert; mit
`sigma · k_i` entrauscht der Export dann schwaecher als die Vorschau. Vorgehen:

1. **Messung zuerst** (Wegwerf-Spike, Teil des Plans): drei echte High-ISO-RAWs aus dem Korpus,
   Export voll vs. Proxy-Vorschau bei gleichen Reglern; Rauschmass je Stufe und Sichtvergleich als
   PNG-Ausschnitte.
2. Ist der Unterschied sichtbar: Variante (b) aus N5 („Stufen-Huelle“, `s_i/k_i` ab Stufe 3
   gedeckelt) nur fuer Renders mit langer Kante > Proxy-Kante; die Proxy-Paritaet bleibt.
3. **Manuel entscheidet** anhand der PNG-Ausschnitte, bevor der Plan weiterbaut (wie N5-Spike).
   Bis dahin exportiert N8 mit dem N5-Modell unveraendert.

**Entscheidung (Manuel 2026-12-12): N5-Modell bleibt (E11), keine Huelle.** Spike
(`desktop/spikes/n8-noise/`, Panasonic DC-G9 ISO 3200, Nikon 1 S2 ISO 720, Sony A7M3 ISO 400):
Restrauschen Export voll / Proxy-Vorschau in flachen Bereichen Y 0,89–0,99, Cb 0,99, Cr 0,95–0,99,
also nicht schwaecher; Sichtvergleich ohne Unterschied. Die Huelle (b) entrauscht 1,3–1,9× Luma und
6–20× Chroma staerker und bricht die Paritaet Vorschau/Export. Plan Task 5 Step 4 entfaellt.

### Verkleinern

- Auf der CPU aus dem 16-bit-Ergebnis in voller Aufloesung (wie das Web: erst voll rendern, dann
  verkleinern; Desktop-Spec 11, keine auflosungsunabhaengigen Effekte). Filter Lanczos3 in
  linearem Licht ist nicht noetig: in sRGB-Werten wie heute im Web/Canvas (E5). Vorfilter per
  `box_downscale` bis 2× Ziel, dann Lanczos3 (Zeitbudget, Builder misst).

### Kodieren und Metadaten (`lumen-export`)

- Encoder zuerst aus dem vorhandenen `image =0.25.10` (Features `jpeg`, `png`): JPEG und PNG
  koennen ICC (`set_icc_profile`) und EXIF (`set_exif_metadata`). TIFF direkt ueber das `tiff`-
  Crate (Deflate-Option, ICC-Tag 34675, Basis-Tags Make/Model/DateTime/Software). Der
  `image`-JPEG-Encoder hat kein SIMD und feste Unterabtastung; verfehlt `export_ms` deswegen die
  Grenze, ist `jpeg-encoder` (reines Rust, MIT OR Apache-2.0, SIMD, ICC/APP-Segmente) als
  exakt gepinnte Abhaengigkeit erlaubt (E3). Kein mozjpeg/libjpeg-turbo (C-Build).
- **ICC**: ein kompaktes sRGB-Profil (v2, < 4 KB) als eingebettete Datei im Crate, Lizenz frei
  (z. B. CC0 „Compact ICC Profiles“); Lizenz-Hinweis in `THIRD_PARTY`/Crate-README. Builder waehlt
  und prueft mit einem Farbmanagement-Leser (z. B. `exiftool`/`lcms`) im Test.
- **EXIF „Kamera und Objektiv“** (aus `RawMeta`, bei Nicht-RAW aus den kamadak-exif-Feldern):
  Make, Model, LensModel, DateTimeOriginal (Kamerazeit), ExposureTime, FNumber,
  ISOSpeedRatings, FocalLength, **Orientation = 1** (Pixel sind schon gedreht), Software
  „Lumen <version>“, ColorSpace = 1 (sRGB). Fehlende Werte fehlen in der Datei. Nie GPS,
  Seriennummern, MakerNotes, Besitzername. „Keine“ = gar kein EXIF-Block (ICC bleibt).
- Eigener kleiner EXIF-Schreiber (TIFF-IFD0 + Exif-IFD, little endian) in `lumen-export`,
  rein, mit Roundtrip-Test gegen kamadak-exif (Lesen) (E7).

## Architektur

- **`desktop/crates/lumen-export`** (neu, kein GPU, kein egui, kein Katalog): Optionen
  (`ExportOptions`, Vorgaben), Namensregel (`<stamm>` + Kollisionen gegen eine Menge belegter
  Namen), Verkleinern, Encoder, EXIF-Schreiber, ICC-Daten, atomares Schreiben ohne Ueberschreiben.
  Rein testbar ohne GPU.
- **`lumen-gpu`**: Kachel-Render-Weg (oben), Readback 16 bit, Testhaken fuer erzwungene
  Kachelgroesse (`__export_tile_size`).
- **App** (`desktop/app/lumen`): Dialog `library/export_dialog.rs` bzw. gemeinsam fuer beide
  Ansichten (`ui/export_dialog.rs`), Befehl, Thread **`lumen-export`** (Steuerung: Stapel-Queue,
  Edit-States holen, Decode auf Hintergrund-Workern, GPU-Kacheln ueber den Scheduler, Encode,
  Schreiben, Fortschritt per Kanal an `logic()`). Der Katalog bleibt GPU-frei (N6-Regel); Export
  ist ein **App-Job**, die Jobleiste zeigt Katalog-Jobs und App-Jobs gemeinsam (Erweiterung von
  `job_bar.rs` um eine zweite Quelle oder eine gemeinsame Darstellung, Builder).
- GPU-Zugang wie `ThumbRenderer`: geteiltes Geraet (`gpu.share()`), eigener `Developer`
  (`new_lazy`-Art) mit Rgba16Float-Ziel, Submits ueber denselben `GpuScheduler`.
- Alle Texte in `strings.rs`, Testids in `ui/ids.rs`. **Web-Testids** wo vorhanden:
  `export-dialog`, `export-format`, `export-quality`, `export-width` (= lange Kante),
  `export-confirm`; neu: `export-preset-web|full|tiff`, `export-size-original`,
  `export-meta-camera|none`, `export-target-beside|fixed`, `export-target-folder`,
  `export-tiff-compression`, `export-cancel`, `export-errors`, `export-open-folder`.
- Neue Befehle in die `commands.rs`-Tabelle und die Tastentabelle (`BINDINGS`); Hilfedialog zeigt
  Strg+E automatisch.

## Leistung und Gates

- `lumen-bench` misst neu (Z6III-NEF, Vorgabe „Voll“ JPEG 92, Frame-Set `detail`-Regler inkl.
  Entrauschen, Linse und 1+1 Masken):
  - `export_ms` = vom Start bis Datei umbenannt, ohne Decode-Cache, inkl. vollem Decode,
    gemessen ohne Fenster und ohne Eingaben (Scheduler-Tor offen, 4-ms-Regel je Submit gilt).
    **reference hart < 3 000 ms** (Desktop-Spec), testbox **BERICHT** (UHD 630; voller Decode
    allein ~1,7 s).
  - `export_web_ms` (Vorgabe „Web“) nur Bericht.
  - `export_bg_core_p95` = Frame-Set `core_p95` waehrend eines laufenden Stapel-Exports,
    **hart < 8 ms auf beiden Profilen** (wie G9: Export darf das UI nicht ausbremsen).
- Messregeln wie N5/N6 (ruhige testbox, Wiederholung bei Rot, `--retry-red-frames`-Lesart fuer
  das Frame-Gate). Grenzen nicht lockern.

## Tests

- `lumen-export` (rein): Namensregel inkl. Kollision im Stapel und mit vorhandenen Dateien,
  kein Ueberschreiben bei Rennen (`rename` scheitert → naechster Name), Temp-Datei weg nach
  Abbruch/Fehler, EXIF-Roundtrip (kamadak-exif liest Make/Model/Lens/Zeit/Orientation=1, kein
  GPS), ICC vorhanden in JPEG/PNG/TIFF (Parser je Format), JPEG-Qualitaet wirkt, TIFF 16 bit
  hat echte 16-bit-Werte (nicht nur `<<8`), Verkleinern nie hoch.
- `lumen-gpu`: **Kachel-Paritaet** – gleiches Bild mit erzwungener kleiner Kachel (z. B. 256)
  und einer Kachel = ganzes Bild, alle Stufen an (Entrauschen, Detail, Masken, Linse, Drehung):
  max. Abweichung ≤ 1/255 in 8 bit bzw. ≤ 2/65535·… (Builder legt 16-bit-Toleranz fest, Ziel
  bitgleich); **Export-Vorschau-Paritaet** – Export mit langer Kante = Proxy-Kante gegen
  `render_to_rgba8` auf dem Proxy mit der Golden-Regel (ΔE-Mittel als Gate, F1) nur fuer Sets
  ohne aufloesungsabhaengige Stufen (kein Entrauschen, Schaerfen, lokaler Kontrast, Klarheit):
  diese Stufen wirken in Quell-Texeln und sind im verkleinerten Export bewusst schwaecher als in
  der Proxy-Vorschau (Desktop-Spec 11, wie Web; bildgroessen-unabhaengige Radien = PV3); Goldens: Export der zwei Voll-Fixtures in Fixture-Groesse gegen die vorhandenen
  Golden-PNGs (gleiche Toleranz, gleiche ΔE-Regel).
- App (kittest gegen Fake-Katalog): Strg+E in Editor und Bibliothek, Dialog-Vorgaben, letzte
  Werte aus/in `settings.toml`, Offline-Hinweis, Jobleiste mit Fortschritt/Abbruch/Fehlerliste,
  Beenden-Rueckfrage. Echte Integration: Stapel von 3 Fixtures in einen Temp-Ordner, Dateien da,
  dekodierbar, Groessen richtig, nichts neben Kartendateien.
- Windows-VM: Export-Tests und ein Export im Selbsttest (`--selftest` schreibt eine JPEG und
  prueft sie); `rename` ohne Ueberschreiben auf NTFS.

## Reihenfolge (fuer den Plan)

1. Spike korreliertes Rauschen (Messung, PNG-Ausschnitte) → Manuel-Entscheidung (s. o.).
2. `lumen-export` rein: Optionen, Namen, Schreiben, EXIF, ICC, Encoder, Verkleinern.
3. `lumen-gpu` Kachel-Render + 16-bit-Readback + Paritaetstests.
4. App: Export-Thread, Job, Dialog, Befehl/Taste, Einstellungen, Fehlerliste.
5. Bench-Gates, Windows-Check, Abnahme.

## Was beim Builder bleibt

Namen von Typen/Modulen, Kachelgroesse und Rand-Berechnung im Detail, Wahl und Pruefung des
ICC-Profils, TIFF-EXIF-Weg, Readback-Erweiterung vs. eigener Readback, gemeinsame Jobleisten-
Darstellung, Verkleinerungs-Implementierung (Zeit messen), 16-bit-Toleranz der Kachel-Paritaet.

## Entscheidungen des Spec-Autors

- **E1** Drei feste Vorgaben + zuletzt benutzte Werte statt eigener Vorgaben-Verwaltung (A).
- **E2** Ziel standardmaessig `Export/` neben dem Original (Lightroom-aehnlich, kein Dialog je
  Export); fester Ordner waehlbar.
- **E3** Encoder zuerst aus `image` (JPEG/PNG) und `tiff` (beide schon im Lock), keine neue
  Abhaengigkeit; `jpeg-encoder` nur, wenn `export_ms` am `image`-JPEG-Encoder scheitert. Kein
  C-Encoder.
- **E4** Kacheln immer (eine Code-Strecke, begrenzter Speicher auch bei 61-MP-Sensoren), auch
  fuer die Vorpaesse auf Quell-Ausschnitten, statt ganze Quelle auf die GPU.
- **E5** Verkleinern in sRGB-Werten wie Web/Canvas, nicht linear (gleiches Aussehen wie bisher).
- **E6** Export ist App-Job, nicht Katalog-Job (Katalog bleibt GPU-frei).
- **E7** EXIF aus Einzelfeldern neu geschrieben (keine rohen Bytes vorhanden); Option
  „mitkopieren“ der Desktop-Spec wird zu „Kamera und Objektiv“ / „Keine“.
- **E8** Nie ueberschreiben, Kollision = `-2`, `-3` (kein Rueckfragedialog je Datei).
- **E9** Kein stiller Ausweichordner bei nicht beschreibbarem Ziel; Fehler je Bild.
- **E10** Hoechstens 2 Bilder gleichzeitig in der Export-Pipeline (Speicher).
- **E11** Entrauschen im Export unveraendert N5-Modell, bis Manuel nach dem Spike entscheidet.
- **E12** Kommandozeilen-Export nur als interner Testhaken fuer Bench und Windows-Selbsttest.
- **E13** TIFF 16 mit Half-Pipeline (~11 Bit effektiv) in v1; echte 16 Bit braeuchten
  Rgba32Float-Quelle und -Zwischenstufen im Export-Weg (spaeter, falls noetig).
- **E14** Stapel nimmt den Stand, den der Editor beim Oeffnen zeigen wuerde, und scheitert nicht an
  einer neueren/defekten Begleitdatei (Hinweis statt Fehler), wie der Editor.
- **E15** Fester Zielordner auf einer erkannten Karte wird im Dialog abgelehnt (N6 A47).
- **E16** Detail-Stufen (Schaerfen, Klarheit, lokaler Kontrast, Entrauschen) sind im verkleinerten
  Export schwaecher als in der Vorschau, wie heute im Web (Desktop-Spec 11); keine Korrektur in N8.

## Nachtrag Final-Review (2026-12-12)

- **E17** (Ruling Final-Review I1) Ordner namens `Export` (`lumen_export::EXPORT_DIR`) unterhalb einer
  Katalog-Wurzel betreten Import, Watcher und Abgleich nie: Exporte kommen nie von selbst in den
  Katalog. Eine Wurzel, die selbst so heisst, wird normal importiert.
- **E18** Ein bestaetigter Stapel, der noch auf Vollbild bzw. Katalogstand wartet, steht als
  „Export wartet 0/n“ (mit Abbrechen) in der Jobleiste und zaehlt fuer die Beenden-Rueckfrage.
- **E19** Ein fehlender fester Zielordner wird nie angelegt; das Bild scheitert mit „Zielordner
  nicht gefunden“. `Export/` neben dem Original wird weiter bei Bedarf angelegt.
- **E20** Letzter Schreib-Rueckfall (weder `RENAME_NOREPLACE` noch harter Link): Endname per
  `create_new` als leerer Platzhalter, dann `rename` der fertigen Temp-Datei darueber. Der Inhalt
  erscheint nie halb; stirbt der Prozess genau zwischen beiden Aufrufen, bleibt eine leere Datei
  unter dem Endnamen (ganz atomar geht es auf solchen Dateisystemen nicht).
- **E21** Eigene Temp-Dateien (`.<stamm>.<hex>.lumen-tmp`) aelter als 1 h raeumt der naechste Export
  in denselben Ordner (einmal je Prozess und Ordner).

## Nachtrag „Umsetzung“ (2026-12-12)

Umgesetzt auf Branch `feat/desktop-n8` nach Plan `docs/superpowers/plans/2026-12-12-n8-export.md`, Messungen und
Rulings im Ledger `docs/superpowers/plans/2026-12-12-n8-ledger.md`.

- **Crates/Module:** `lumen-export` (`options`, `naming`, `resize`, `encode`, `exif`, `icc`, `write`); `lumen-gpu::export`
  (`ExportRenderer`, `source_window`, `RenderRef` in `params.rs`); App `export_worker.rs`, `start_state.rs`,
  `ui/export_dialog.rs`; `lumen-catalog` hängt nur wegen `EXPORT_DIR` von `lumen-export` ab (E17).
- **Rauschen (E11):** Spike `desktop/spikes/n8-noise/`: Der volle Render entrauscht auf Proxy-Größe gleich bis leicht
  stärker als die Vorschau (Rest-Std Y 0,89–0,99 ×), das Stufenmodell mit Hülle bricht die Parität (Luma 1,3–1,9×, Chroma
  6–20× mehr entfernt). Manuel 2026-12-12: N5-Modell bleibt.
- **Kachel-Parität (Abweichung von „bitgleich“, Builder-Ruling):** 16 bit, nach 8-Bit-Rundung höchstens 0,01 % der Werte
  > 1/255, je Kachelkante höchstens 2 (Naht). Ist: anv 3/2/5 Werte, lavapipe 0. Auf Software-Adaptern (WARP,
  `DeviceType::Cpu`) 0,1 % (gemessen 0,024–0,038 %); Ursache Sampler-Rundung zwischen Texeln bei Crop/Winkel/Linse,
  Identitätsgeometrie bitgleich. **Offen bei Manuel: Bestätigung der 0,1 %-Software-Toleranz.**
- **Leistung (testbox UHD 630, Mesa 26.2.4):** Export Voll Z6III ~6,0–6,3 s (Decode 1,3 s, Rauschmodell 0,1 s, Rendern
  3,7–4,0 s, JPEG 92 0,86 s), `export_web_ms` ~6,1–6,3 s; JPEG allein < 1 500 ms, also kein `jpeg-encoder` (E3).
  `export_bg_core_p95` 7,74–7,87 ms (Grenze 8, hart, mit 4C-Wiederholung). **Reference `export_ms` (harte Grenze 3 000 ms)
  ungemessen**, Erwartung 3,0–4,2 s; Hebel wäre das Rendern (Kachelbudget je Submit, `EXPORT_TILE_START`), nicht der
  Encoder. Messung durch Manuel auf dem Referenz-PC (keine Release-Läufe auf CachyTop).
- **Kartenwurzeln (E15):** Die Prüfung „fester Zielordner auf einer Karte“ kennt nur die Wurzeln aus dem Katalog; vor einem
  geöffneten Katalog („Datei öffnen“) greift sie nicht. Entscheidung offen (Removable-Volumes ohne Kartenliste ablehnen?).
- **E17 Nebenwirkung:** Ein Nutzerordner namens `Export` unterhalb einer Wurzel wird ebenfalls nie importiert; Altzeilen
  dort frieren ein. Ein fester Zielordner direkt in der Katalogwurzel (nicht `Export`) wird vom Watcher importiert.
- **Zurückgestellt (Minor):** GPU-Test Vorschau-Parität ohne Proxy/Verkleinern (ΔE-Kette Box+Lanczos gegen Proxy); alle
  Bilder zwischen Bestätigen und Start verworfen ohne Hinweis (braucht Fake-Katalog mit verspäteten Zeilen); Jobleiste der
  Bibliothek nur bei offenem Katalog; leerer Mountpunkt zählt als vorhandenes Ziel; `CLEANED` ohne Grenze; Topologie im
  Bench (SMT-Rechner); Selbsttest-`export` nach gescheitertem `open`; Mesa-Ursache der 0,05–0,2 ms Frame-Gate-Verschlechterung.
- **Abnahme (Plan Task 11 Schritt 4, bei Manuel):** Export eines echten Fototags (Web + Voll + TIFF) ansehen, Editor 1:1
  gegen Export vergleichen.
