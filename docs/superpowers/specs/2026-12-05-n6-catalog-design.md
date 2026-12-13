# Lumen Desktop · N6 Katalog (`lumen-catalog`): Import, Kamera-Import, Watcher, Vorschaubild-Cache, Raster/Liste, Meta, Filter/Sortierung

Stand: 2026-12-05 · Branch `feat/desktop-n6` (gestapelt auf `feat/desktop-n5`,
Worktree `/home/manuel/claude/lumen-n6`, Basis `e7e3e5f`) · Meilenstein N6 aus
`docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` („Desktop-Spec“,
Meilensteintabelle: „`lumen-catalog`: Import (Referenz + Kamera-Import von der
Karte), Watcher, Thumbnail-Cache, Raster und Liste, Meta, Filter/Sortierung“,
Abschnitt „lumen-catalog“ und Entscheidung 4 mit Nachtrag N3). Grundlagen:
N3-Spec `2026-11-30-n3-editor-ui-design.md` (Begleitdatei `.lumen`, App-Aufbau,
`CommandBus`, `PanelDesc`, Test-IDs), N4-Spec `2026-12-01-n4-geometry-masks-design.md`
(Regel „Export, Vorschau“), N5-Spec `2026-12-04-n5-detail-design.md` (Detailstufen,
noch in Umsetzung), Plugin-Spec `2026-11-28-plugin-system-design.md` („Plugin-Spec“,
Nahtstellen-Tabelle Zeile N6, §10 Metadaten, §11 Ereignisse, GPU-Scheduler, CPU-Budget),
Web-Lighttable H2 (`2026-11-11-h2-lighttable-design.md`, Code unter
`frontend/src/library/`, `frontend/src/pages/Library.tsx`).

Diese Spec soll reichen, um N6 ohne Rückfrage bei Manuel zu planen und zu bauen.
Wo die Web-Bibliothek das Verhalten festlegt, ist sie das Orakel (Zeilenangaben
beziehen sich auf `e7e3e5f`). Pfade ohne Präfix unter `frontend/src/` sind
Web-Quellen, `desktop/…` die Rust-Seite. Bewusste Abweichungen vom Web stehen
ausdrücklich da und sind unter „Entscheidungen des Spec-Autors“ (kurz **A1…A74**,
A41–A73 aus der Builder- und Vollständigkeitsprüfung vom 2026-12-05, A74 nach Manuels Antwort auf O1, A36 entfallen)
aufgeführt. Die sechs Fragen, deren Antwort den Bau ändert (**O1…O6**), hat
Manuel am 2026-12-05 entschieden; die Antworten und ihre Folgen stehen unter
„Entscheidungen Manuel“ (Punkte 10–15) und sind in die betroffenen Abschnitte
eingearbeitet. N6 wird als **ein Block** gebaut und am Ende einmal abgenommen (O6 = a).

## Intent und Warum

Bis N5 ist Lumen Desktop ein Einzelbild-Editor: Datei öffnen, mit ←/→ im selben
Ordner blättern, Bearbeitung landet in `<datei>.lumen`. Das reicht zum Ausprobieren,
nicht zum Arbeiten. Wer von einem Fototag 600 Bilder mitbringt, will zuerst
**sichten**: Karte rein, kopieren, durch ein Raster scrollen, die Guten mit Sternen
und „Ausgewählt“ markieren, die Schlechten ablehnen, nach Bewertung filtern und
erst dann ein paar Bilder bearbeiten. Im Web gab es das als Lighttable (H2); die
Desktop-App hat es nicht, und ohne diesen Schritt kann der Web-Editor nicht
abgeschaltet werden (Desktop-Spec, Meilensteine: „reduzierte N6“ gehört zum ersten
nutzbaren Produkt).

N6 baut deshalb drei Dinge:

1. **Einen zentralen Katalog** (`lumen-catalog`, SQLite) als Gedächtnis der App:
   welche Bilder es gibt, wo sie liegen, wie sie bewertet sind, welche Bearbeitung
   sie haben und welches Vorschaubild gilt. Originale werden nie verändert; der
   Katalog referenziert nur (Lightroom-Classic-Modell, Desktop-Spec Entscheidung 3).
2. **Den Weg der Bilder in den Katalog**: Referenz-Import ganzer Ordnerbäume,
   Kamera-Import von der Speicherkarte (kopieren nach `Fotos/JJJJ/JJJJ-MM-TT/`,
   Duplikate überspringen, Karte nie anfassen), und danach einen Watcher, der
   Änderungen auf der Platte nachführt (neu, fehlt, verschoben).
3. **Die Bibliothek als zweite Hauptansicht** mit **Gleichstand zur Web-Lighttable**:
   virtualisiertes Raster und Liste für 10 000+ Bilder, Sterne, Farblabel,
   Markierung, Filter und Sortierung, Auswahl und Stapel-Bewertung, gleiche
   Test-IDs, gleiche Texte, gleiche Tastatur.

Das Produktversprechen „Geschwindigkeit vor Funktionsumfang“ gilt auch hier:
Ein Raster, das beim Scrollen ruckelt, oder ein Import, der die App einfriert, ist
ein Fehlschlag, auch wenn er korrekt rechnet. Hintergrundarbeit (Vorschaubilder,
Hashes, Metadaten) darf die Editor-Regler nie unter 60 Hz drücken (Plugin-Spec,
Entscheidung Manuel 7). Deshalb kommen mit N6 der **GPU-Scheduler** und das
**`CpuBudget`**, die die Plugin-Spec für N6 vorsieht: Vorschaubilder sind die erste
echte Hintergrundlast.

## Ziele

1. **Katalog** `catalog.sqlite` im Datenordner (`app_dirs::data_dir()`), rusqlite
   mit gebündeltem SQLite, WAL, versionierte Migrationen mit Sicherung vor jeder
   Migration, ein Schreib-Thread, Sperrdatei gegen zweite Instanz.
2. **Referenz-Import**: Ordner wählen, rekursiv aufnehmen, nichts kopieren oder
   verändern; Platzhalter im Raster nach < 2 s für 10 000 Dateien (testbox),
   Metadaten und Vorschaubilder im Hintergrund, Hash als niedrigste Priorität.
3. **Kamera-Import** vom Kartenleser: Karte mit `DCIM/` erkennen (Linux
   `/run/media/<user>/` und `/media/<user>/`, Windows Laufwerk mit `X:\DCIM\`),
   Dialog mit Datumsgruppen, Kopie nach `<Fotos-Wurzel>/JJJJ/JJJJ-MM-TT/` über
   Temp-Datei + Umbenennen, im selben Lesedurchgang gehasht, Duplikate
   (Name + Größe + Inhalts-Hash) übersprungen, nur vollständige Kopien im Katalog,
   Karte nie verändert.
4. **Watcher + Abgleich**: `notify` auf lokalen Ordnern, Abgleich beim Fokus und
   „Neu einlesen“; neue Dateien erscheinen, gelöschte werden „fehlt“, verschobene
   über Umbenennungs-Ereignis oder Inhalts-Hash wiedergefunden; ausgehängte
   Laufwerke sind „offline“, nicht „fehlt“.
5. **Begleitdatei `.lumen`**: vorhandene Dateien beim Import übernehmen, beim
   Bearbeiten weiter schreiben, Konfliktregeln zwischen Katalog und Datei fest.
6. **XMP für Bewertung und Label** lesen (`xmp:Rating`, `xmp:Label`, −1 = abgelehnt),
   immer; Schreiben nach `<base>.xmp` als Einstellung „Bewertungen in XMP
   schreiben“, **Standard an** (O1 = b). Das lockert die N3-Regel „nie
   `DSC_0001.xmp` schreiben“ für genau `xmp:Rating` und `xmp:Label`; aller andere
   XMP-Inhalt bleibt unberührt, auf Karten nie (A47). Edits nie in XMP.
7. **Vorschaubild-Cache**: 400 px aus der eingebetteten Vorschau beim Import;
   nach einer Bearbeitung aus der GPU-Pipeline neu gerendert; Schlüssel aus
   Quellsignatur + Edit-Hash; 1600 px als Datei, nur bei Bedarf.
8. **Bibliothek** als zweite Hauptansicht neben dem Editor: Quellenleiste
   (Alle Fotos, Letzter Import, Fehlende, Ordnerbaum, Karte), Filterleiste,
   Raster und Liste, Meta-Steuerung je Kachel/Zeile, Auswahl + Stapelleiste,
   Leer-, Lade- und Fehlerzustände, Jobleiste mit Fortschritt und Abbruch.
9. **Filter und Sortierung als SQL** mit genau der Web-Semantik (`minRating`,
   `colorLabel` inkl. „ohne Label“ mit ODER, `flag`, vier Sortierungen mit
   eindeutigem Tiebreak), persistiert in `settings.toml`.
10. **Tastatur** wie Web H2b–H2d für alles, was N6 hat (Raster-Navigation,
    Leertaste, `0–5`, `6–9`, `P/X/U`, `E`, `?`), über den `CommandBus` mit
    Kontext `Library`, eine Tastentabelle für Editor und Bibliothek.
11. **Test-IDs** = Web-`data-testid`-Namen als AccessKit-`author_id`, deutsche
    UI mit echten Umlauten, Ansagen über `library-announce`.
12. **Leistung** mit Zahlen und Gates in `lumen-bench` (Abschnitt „Leistung“),
    alle N2–N5-Gates bleiben unverändert grün, auch während Hintergrundarbeit.
13. **Plugin-Nahtstellen** der Zeile N6: `MetadataReader`-Trait + Registry,
    interne Import-/Metadaten-/Aktions-Registries, Job-System, Spalte
    Kompression, GPU-Scheduler, `CpuBudget`, Ereignisse mit Bild-IDs.
14. `make -C desktop ci` und `ci.sh` grün, Windows-Check über `tb-win` grün.

## Nicht-Ziele (N6)

- **Lupe, Vergleich, 1:1-Zoom, Auto-Weiter** (N7). In N6 öffnen `Enter` und
  Doppelklick den Editor (A21); `C` und `Z` sind in N6 nicht belegt.
- **Presets, YAML, Batch-Apply** (N7). Der Knopf `batch-apply-open` kommt erst
  mit N7; die Stapelleiste in N6 hat nur Bewertung/Label/Markierung.
- **Export** (N8), Teilen/Marketplace (N9).
- **PTP/MTP** über USB-Kabel (später, Manuel). Nur eingehängte Volumes mit `DCIM/`.
- Stichwörter, Alben, Sammlungen, Stapel (RAW+JPEG-Paare), virtuelle Kopien,
  EXIF-Suche, Karten/GPS, Gesichter (Desktop-Spec Nicht-Ziele v1).
- Import eines Lightroom-Katalogs; Edits aus XMP (`crs:`) übernehmen.
- Dateien verschieben, umbenennen oder löschen aus Lumen heraus, Ordner anlegen
  außer beim Kamera-Import. „Entfernen“ nimmt nur aus dem Katalog (O2 = a);
  „In den Papierkorb verschieben“ ist ein eigener kleiner Schritt nach N7.
- Karte auswerfen, Karte formatieren, Dateien auf der Karte löschen.
- Mehrere Kataloge, Katalog-Wechsel, Katalog auf Netzlaufwerk.
- Ein von Lumen gerendertes Vorschaubild für **unbearbeitete** RAWs (O5 = a:
  eingebettete Kamera-Vorschau; ein Menü „Vorschaubilder entwickeln“ für
  Auswahl/Ordner (Option c) kommt später).
- Plugin-Code ausführen. N6 baut nur die internen Registries (Plugin-Spec).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es läuft)

- Lumen schreibt, verschiebt, löscht oder öffnet zum Schreiben irgendetwas auf
  der Speicherkarte oder an einem Original (Inhalt, Name, mtime, Attribute; auch
  keine `.lumen`/`.xmp` neben Kartendateien, A47). Die Zugriffszeit, die das
  Betriebssystem beim Lesen selbst nachführt, zählt nicht; Lumen vermeidet sie,
  wo es geht (A63).
- Eine unvollständige Kopie (Abbruch, Karte gezogen, Absturz) erscheint unter dem
  endgültigen Namen im Zielordner oder im Katalog.
- Ein ausgehängtes NAS oder eine gezogene externe Platte markiert Tausende Bilder
  als „fehlt“ oder verliert ihre Bewertungen.
- Eine Begleitdatei `.lumen` aus einer neueren Version oder eine fremde
  darktable-`.NEF.xmp` wird überschrieben.
- Ein Bild verliert beim Verschieben oder Umbenennen außerhalb von Lumen seine
  Bewertung oder Bearbeitung, obwohl sein Inhalt gleich ist und der Hash bekannt war.
- Das Raster ruckelt beim Scrollen durch 10 000 Bilder, oder ein Import friert die
  Oberfläche ein, oder Arbeit (SQL, JPEG-Decode, Dateisystem) hängt an `ui()`.
- Ein Editor-Gate (`core_p95`, `edit_p95`, `heavy_p95`, `heavy_drag_p95`,
  `detail_p95`) reißt, weil im Hintergrund Vorschaubilder entstehen, oder eine
  Grenze wird gelockert.
- Eine Bewertung, die im Web per Taste `3` gesetzt würde, verhält sich in der App
  anders (Toggle statt Setzen, anderes Bild, andere Ansage).
- Ein Bild, das nach einer eigenen Bewertung nicht mehr zum Filter passt,
  springt unter dem Zeiger weg, oder das Raster springt beim Scrollen, weil ein
  laufender Import neu abfragt (Scroll-Anker, A60).
- Der Katalog wird von einer älteren Lumen-Version migriert oder beschädigt
  zurückgelassen, oder eine Migration läuft ohne Sicherung.

## Rahmenbedingungen

- Alles aus N3–N5 gilt weiter: Versionen exakt gepinnt (`=x.y.z`, nach
  `cargo search` auf testbox), Lizenzen über `cargo deny`, Rust 1.100.0,
  egui/eframe 0.37.0, wgpu 30.0.2, TDD, Sprache (UI deutsch mit echten
  Umlauten, Kommentare und Testnamen deutsch ohne Umlaute), alle UI-Texte in
  `strings.rs`, alle Aktionen über den `CommandBus`, keine Arbeit an `ui()`
  (KWin/DPMS-Gotcha), Builds und Tests auf testbox über `tb-run`, keine Cloud.
- **Neue Abhängigkeiten** (A1, Versionen Stand crates.io 2026-12-05, beim
  Hinzufügen auf testbox bestätigen):
  | Crate | Pin | Lizenz | Zweck |
  |---|---|---|---|
  | `rusqlite` | `=0.43.0`, Feature `bundled` (zieht `libsqlite3-sys =0.40.0`); kein `collation` nötig (A49) | MIT | Katalog, Vorschaubild-Cache |
  | `notify` | `=9.0.0` | CC0-1.0 | Watcher (O4 = a) |
  | `notify-debouncer-full` | `=0.8.0` | MIT OR Apache-2.0 | Entprellung, Umbenennungen |
  | `quick-xml` | `=0.42.0` | MIT | XMP lesen/schreiben |
  | `walkdir` | `=2.5.1` (schon im Lock) | Unlicense/MIT | rekursives Durchlaufen |
  Keine Migrations-Crate (A3), kein `egui_extras` (A30), kein `lru` (A31),
  keine `udisks2`-Crate (LGPL-2.0+, nicht erlaubt), kein `xmp_toolkit` (A17).
  `notify-debouncer-full` zieht `file-id 0.2.3` → `windows-sys 0.60` als vierte
  `windows-sys`-Version nach (`multiple-versions = "warn"`, geht durch; in der
  Duplikat-Liste von `deny.toml` vermerken).
- **`sha2 =0.11.2` ist auf crates.io zurückgezogen.** Mit der ersten
  Dep-Änderung in N6 auf `=0.11.3` heben (A2); der Fingerabdruck bleibt
  bytegleich (Test gegen die vorhandenen Begleitdatei-Fixtures).
- **`deny.toml`**: `notify` steht unter CC0-1.0 und zieht `xxhash-rust`
  (BSL-1.0) nach; beides fehlt in der Allow-Liste. Nach O4 = a (Manuel
  2026-12-05) zwei enge `[[licenses.exceptions]]`-Einträge (`notify` → CC0-1.0,
  `xxhash-rust` → BSL-1.0), keine globale Freigabe.
- **Leistung**: alle bestehenden Gates unverändert hart (`core_p95` < 8 ms,
  `edit_p95` < 8,8 ms, `heavy_p95` < 9,6 ms, `heavy_drag_p95` < 8 ms,
  `detail_p95` < 9,6 ms, Bench-Grenzen bearbeitbar/voll). Neue Gates siehe
  „Leistung“; sie werden nie gelockert.
- **Originale und Karte sind unantastbar.** Lesen nur über `RawSource`
  bzw. `File::open` (lesend); auf Wechseldatenträgern **und Netzlaufwerken** keine
  mmap (SIGBUS bei gezogener Karte bzw. getrennter Verbindung, N2-Regel F7), kein
  offener Handle zwischen Jobs. `RawSource` bekommt dafür einen Lesemodus ohne
  mmap (A43).
- **Begleitdatei** Format Version 1 unverändert (`lumen-sidecar`), alle
  N3-Lese-/Schreibregeln gelten.
- **Ein Nutzer, ein Rechner.** Kein Mehrbenutzerbetrieb, kein Katalog-Sync.
- **Plattformen**: Linux x86_64 (Wayland/X11) und Windows 10/11 x86_64; Windows
  per cargo-xwin auf testbox gebaut, Funktion in der `tb-win`-VM (WARP).

## Ansätze

### Katalog-Speicher

| Ansatz | Für | Gegen |
|---|---|---|
| **a) Ein zentrales SQLite (rusqlite bundled, WAL)** | Desktop-Spec-Entscheidung, Transaktionen, Indizes, Abfragen 10k in Millisekunden, ein Backup-Ziel | eine Datei je Rechner, Pfade müssen Laufwerkswechsel überleben |
| b) Katalog je Ordner (`.lumen-catalog` im Ordner) | portabel mit dem Ordner | schreibt in Fotoordner und auf Karten, keine ordnerübergreifenden Filter, Konflikt mit „Originale unantastbar“ |
| c) Nur Begleitdateien, Index im Speicher | keine Datenbank | jeder Start liest 10k Dateien, kein Filter ohne Vollscan |

**Gewählt: a)** (Desktop-Spec). Die Begleitdatei bleibt die portable Kopie der
Bearbeitung (Nachtrag N3); der Katalog ist Index, Bewertungsspeicher und Cache.

### Migrationen

Eigene ~40 Zeilen mit `PRAGMA user_version` (A3) statt `rusqlite_migration` oder
`refinery`: Lumen braucht zwei Regeln, die keine Crate abbildet: (1) `user_version`
größer als bekannt = neuere Lumen-Version → nicht öffnen, nie migrieren (gleiche
Regel wie `.lumen`); (2) vor jeder Migration `VACUUM INTO` als Sicherung.
Migrationen liegen als `crates/lumen-catalog/migrations/NNN_name.sql` und werden per
`include_str!` eingebettet.

### Identität eines Bildes und Inhalts-Hash

| Ansatz | Für | Gegen |
|---|---|---|
| **a) Identität = Volume + relativer Pfad; SHA-256 über die ganze Datei als Hintergrundjob, beim Kamera-Import im Kopier-Durchgang** | Import sofort bedienbar; derselbe Hash wie der `.lumen`-Fingerabdruck (N3: „weil N6 ohnehin einen Inhalts-Hash je Bild braucht“) | Verschieben wird erst nach fertigem Hash erkannt |
| b) Hash im Import-Pfad | Verschieben sofort erkennbar | testbox ohne SHA-NI ~300 MB/s → 500 GB = ~28 min auf einem Kern, Import blockiert |
| c) BLAKE3 als Katalog-Hash | 4–20 GB/s | zweiter Fingerabdruck neben dem `.lumen`-SHA-256, Begleitdateien nicht mehr zuordenbar |

**Gewählt: a).** Gemessen (CachyTop, 50-MB-Puffer): SHA-256 mit SHA-NI 1,7–2,0 GB/s,
ohne 360 MB/s; testbox (i5-9400, kein SHA-NI) geschätzt ~300 MB/s. Öffnet der Editor
ein Bild, übernimmt der Katalog den ohnehin entstehenden Fingerabdruck aus
`lumen-hash` (kein zweites Lesen).

### Duplikat-Prüfung beim Kamera-Import

Manuels Vorgabe ist „Name + Größe + Inhalts-Hash“. Umgesetzt **gestuft ohne die
Semantik zu ändern** (A12): Unterscheiden sich Name oder Größe von jedem
Katalog-Eintrag und jeder Datei im Zielordner, ist die Datei neu (kein Lesen nötig).
Nur Kandidaten mit gleichem Namen und gleicher Größe werden gehasht und verglichen.
„Name“ ist dabei der **Name auf der Karte**: der Katalog merkt ihn in
`images.source_name`, damit eine früher als `DSC_0001-2.NEF` abgelegte Kopie beim
nächsten Einlesen derselben Karte wiedergefunden wird (A46).
Verworfen: ein Teil-Hash („Kopf + Ende + Größe“) als Duplikat-Kriterium; er wäre
beim erneuten Einlesen einer vollen Karte schneller (SD UHS-I ~9 min statt
Sekunden für 50 GB), weicht aber von der Vorgabe ab. Erneutes Einlesen derselben
Karte kostet damit einen Lesedurchgang der schon importierten Dateien (CFexpress B
~35 s für 50 GB). Das ist der seltene Fall; der normale (neue Karte, neue Namen)
liest jede Datei genau einmal.

### Watcher

| Ansatz | Für | Gegen |
|---|---|---|
| **a) `notify` 9 + `notify-debouncer-full`, nur lokale feste Laufwerke, plus Abgleich beim Fokus** | erprobt, Umbenennungen zusammengeführt, Überlauf → Rescan | Lizenzausnahmen CC0/BSL nötig (O4 = a: angenommen) |
| b) eigener Watcher auf `inotify` (ISC) + `ReadDirectoryChangesW` | keine Ausnahme | ~600+ Zeilen voller Randfälle (Umbenennen über Verzeichnisse, Überlauf) |
| c) nur Abgleich beim Fokus/Knopf | trivial | neue Dateien erscheinen erst nach Fokuswechsel; Spec verlangt Watcher |

**Gewählt: a)** (O4 = a, Manuel). Unter Windows baut `notify-debouncer-full` beim Start einer
Überwachung einen Datei-ID-Cache über den ganzen Baum auf; das läuft auf
`lumen-watch` (nie an der UI) und wird im Windows-Selbsttest gemessen; dauert es
für 10 000 Dateien > 5 s, nimmt der Builder `NoCache` und verlässt sich für
Umbenennungen auf die nativen Paare von `ReadDirectoryChangesW` plus Abgleich (A72).
Wechseldatenträger und Netzlaufwerke werden nicht
überwacht (Windows: offener Verzeichnis-Handle blockiert „Hardware sicher
entfernen“; Linux: inotify sieht keine Änderungen anderer NFS/SMB-Clients); für sie
gilt nur der Abgleich beim Fokus und „Neu einlesen“.

### Kartenerkennung

Linux: Thread blockiert in `poll()` auf `/proc/self/mountinfo` (`POLLPRI|POLLERR`,
Kernel weckt bei jedem Ein-/Aushängen, 2 s Timeout als Rückfall), parst mountinfo
neu und prüft Einhängepunkte unter `/run/media/$USER/` und `/media/$USER/` auf
`DCIM/`. Keine neue Crate (`libc` ist gepinnt). Windows: Abfrage alle 1,5 s über
`GetLogicalDrives` + `GetDriveTypeW` + `GetVolumeInformationW` (Seriennummer je
Schacht, weil leere Kartenleser-Schächte ihren Buchstaben behalten), mit
`SetThreadErrorMode(SEM_FAILCRITICALERRORS)`. **Nicht** nach `DRIVE_REMOVABLE`
filtern: CFexpress-Leser melden oft `DRIVE_FIXED`; Kriterium ist `X:\DCIM\`.
Ausgeschlossen wird nur das Systemlaufwerk, verglichen **per Laufwerksbuchstabe**
(Wurzel von `GetSystemWindowsDirectoryW`), nicht per Volume (sonst fiele ein
`subst`-Laufwerk auf C: heraus, A48).
Verworfen: udisks2 über D-Bus (bringt nur Einhängen, das der Desktop-Automounter
schon macht), `WM_DEVICECHANGE` über einen winit-Hook (mehr Kopplung an eframe,
kein Gewinn).

### Vorschaubild-Cache

| Ansatz | Für | Gegen |
|---|---|---|
| **a) 400 px als BLOB in eigener `thumbs.sqlite` im Cache-Ordner, 1600 px als Dateien bei Bedarf** | BLOBs < 100 KB sind in SQLite schneller als Einzeldateien; unter Windows kostet jede neue Datei mit Defender 0,3–1 ms; Katalog bleibt klein und sicherbar; Cache löschbar | zweite Datenbank |
| b) alles als Dateien `thumbs/ab/cd/<key>.jpg` (Desktop-Spec-Entwurf) | einfach | 20k Dateien bei 10k Bildern, langsam unter Windows |
| c) BLOBs im Katalog | eine Datei | Katalog wächst um ~350 MB je 10k Bilder, Sicherung vor Migration wird teuer |

**Gewählt: a)** (A14). Abweichung von der Desktop-Spec („Thumbnail-Cache auf Platte
`thumbs/`“): Ort bleibt der Cache-Ordner, nur das Format der 400er ändert sich.
Die 1600er entstehen wie in der Desktop-Spec auch aus der eingebetteten Vorschau,
aber **bei Bedarf** statt beim Import (HiDPI-Kacheln, N7-Lupe; A50).

### Entwickelte Vorschaubilder (nach Bearbeitung)

| Weg | Wann | Kosten |
|---|---|---|
| **Editor rendert beim Verlassen bzw. nach 2 s Ruhe aus dem geladenen Proxy** (wie Web `Canvas.renderThumbnail`) | jedes im Editor bearbeitete Bild | ein Render + Readback in `logic()`, kein Decode |
| **Hintergrund-Renderer** (`ThumbRenderer`, eigener `Developer` auf eigenem Thread, **auf demselben `wgpu::Device`/`Queue` wie eframe** (A42), über den GPU-Scheduler) | Bilder mit Edits ohne Editor-Sitzung: aus `.lumen` importiert, extern geändert, später Batch-Apply (N7) | voller Decode mit 1 OpenMP-Thread im Hintergrund (Sekunden je Bild) + Render ≤ 4 ms je Submit |

**Gewählt: beide** (A15, A16). Die N3-Regel „genau ein `Developer` auf dem
UI-Thread“ bleibt: der zweite lebt auf `lumen-thumb-gpu` und reicht seine Arbeit
nur über den Scheduler ein.

### GPU-Scheduler (minimal für N6)

Die Plugin-Spec beschreibt einen Submitter-Thread für alle Submits. eframe reicht
seine eigenen Command-Buffer auf dem UI-Thread ein; den Editor-Frame umzuhängen
wäre ein Umbau ohne Nutzen für N6. **Gewählt (A18):** Der interaktive Pfad bleibt,
wie er ist; `lumen_gpu::sched::GpuScheduler` ist ein **Tor für Hintergrund-Submits**
mit genau den Regeln der Plugin-Spec (≤ 4 ms vorhergesagt je Submit, höchstens einer
in Arbeit, Pause 250 ms nach jeder interaktiven Edit-Änderung, Budget
`min(4 ms, 16,7 ms − interaktiv_p95 − 2 ms)`). N8 (Export-Kacheln) und N11
(Plugins) hängen sich daran. Weil `ThumbRenderer` das Gerät und die Queue von
eframe teilt (`wgpu::Device`/`Queue` sind `Clone + Send + Sync`), sind „einer in
Arbeit“ und das Budget wirklich durchsetzbar; `on_submitted_work_done` wartet nur
auf `lumen-gpu-bg`, nie auf dem UI-Thread. `interaktiv_p95` liefert in der App der
Frame-Timer des Editors (GPU-Zeitstempel der letzten 120 Editor-Frames, ohne
Editor-Sitzung 0), im Bench die gemessenen Frames desselben Laufs (A42).

### Abfragen

Die gefilterte, sortierte ID-Liste über 10k Zeilen kostet mit Index 1–5 ms
(Schätzung, Gate G7; Namenssortierung über den vorberechneten, indizierten
Schlüssel `name_key`, A49). **Gewählt (A6):** Abfragen laufen auf einem eigenen
Lese-Thread `lumen-catalog-read` mit eigener Verbindung (WAL erlaubt parallele
Leser), nie in `logic()`; das Ergebnis kommt mit Generationszähler zurück (wie
`loadSeq` im Web, `Library.tsx:110-147`): nur die neueste Abfrage gewinnt.

### XMP-Werkzeug

Eigener kleiner Leser/Schreiber auf `quick-xml` (~300 Zeilen + Tests, A17):
Ereignisstrom 1:1 kopieren, nur `xmp:Rating`/`xmp:Label` am ersten
`rdf:Description` ersetzen oder ergänzen. Verworfen: `xmp_toolkit` (bündelt das
Adobe-C++-SDK; der cargo-xwin/clang-cl-Build würde deutlich schwerer, für zwei
Felder).

### Raster

Virtualisiert über `ScrollArea::vertical().show_rows` (nur sichtbare Zeilen werden
gebaut), IDs als `Vec<ImageId>` im Speicher (10k × 8 B), Zeilendaten seitenweise vom
Lese-Thread, Textur-LRU in Anzeigegröße mit Byte-Budget (A50). Verworfen: alle Kacheln
als Widgets (10k Widgets je Frame), `egui_extras::TableBuilder` für die Liste
(A30: die Liste ist eine Kachelreihe mit fester Höhe, gleiche Mechanik wie das
Raster, eine Abhängigkeit weniger).

## Architektur

### Übersicht

```
desktop/
  crates/
    lumen-core/        + library/query.rs (Referenz-Filter/Sortierung, rein)
                       + library/selection.rs (Auswahl, Bereich, Beschneiden, rein)
                       + library/shortcut_gate.rs (isShortcutBlocked-Port, rein)
                       + library/view_prefs.rs (Raster/Liste, Kachelgröße)
                         (die drei Module kommen bewusst schon in N6 nach lumen-core,
                         Kommentar in library/mod.rs:1-6 wird angepasst, A69)
                       + sched.rs (CpuBudget, Kernzahlen injiziert, kein I/O, A68)
                       + editor/keys.rs: Bibliotheks-Bindungen in BINDINGS (Scope);
                         EdKey um G/X/U/I/K/A/1–9/F5/Enter/Space erweitert
                       + util/natural.rs (natural_cmp aus app/lumen/src/folder.rs verschoben,
                         dazu natural_key → sortierbarer Byte-Schlüssel, A49)
    lumen-raw/         ~ meta.rs (RawMeta gibt es): read_meta(&RawSource,&TaskCx) ohne
                         Pixel-Decode, + iso/f_number/exposure_time/width/height
                       + head.rs: Kopf-Leser DateTimeOriginal/Orientierung/Größe aus
                         begrenztem Präfix (TIFF/EXIF, JPEG-APP1, CR3-ISOBMFF, RAF), A43
                       ~ source.rs: RawSource-Lesemodus ohne mmap (open_read, begrenzter
                         Präfix + read_all), A43
                       + hash.rs: sha256_reader / sha256_file (streamend, abbrechbar);
                         nutzt dieselbe Funktion wie der lumen-hash-Thread in staged.rs
                         (dorthin herausgezogen, kein zweiter SHA-Code)
                       + registry.rs: MetadataReader-Trait, MetaKey/MetaValue, Registry
                       ~ thumb.rs (gibt es, embedded_preview ohne Größe):
                         DecoderRegistry::embedded_preview(src, min_long_edge) (decoder.rs:315)
                         + thumb_rgba8(src, min_edge) für JPEG/PNG/TIFF/RAW
    lumen-gpu/         + sched.rs (GpuScheduler, Hintergrund-Tor)
                       + thumb.rs (ThumbRenderer: Developer + Readback auf eigenem Thread,
                         gemeinsames Device/Queue, A42)
                       ~ pipeline.rs: Developer::new_lazy (nur UBER, Varianten erst bei
                         Bedarf, kein lumen-pipelines-Thread, A52); MaskEffectCache::
                         render_uncached für Thumb-Renders (A51)
    lumen-sidecar/     + app_dirs::cache_dir(), LUMEN_CACHE_DIR
                       ~ store: Signatur gibt es als DiskState (store.rs:51-56), wird
                         öffentlich exportiert und weiterverwendet
                       ~ store::cleanup_temp erkennt auch XMP-Temp-Namen (A62)
    lumen-catalog/     NEU (AGPL + Ausnahme wie die übrigen Crates)
      migrations/001_init.sql
      src/lib.rs          Catalog (Handle), Fehler, ImageId/FolderId/VolumeId
      src/db.rs           Öffnen, Pragmas, Sperre, Migrationen, Sicherung
      src/schema.rs       Zeilen-Typen, Abbildung ColorLabel/ImageFlag/ImageSort
      src/query.rs        LibraryFilter + Quelle → SQL, Seitenabruf
      src/writer.rs       Schreib-Thread, CatalogCmd, Transaktionen, Bündelung
      src/volumes.rs      Volume-Identität, Einhängepfade, offline (Linux/Windows)
      src/import.rs       Referenz-Import (Phasen 1–3)
      src/card.rs         Kartenerkennung + Kamera-Import
      src/watch.rs        notify-Watcher, Abgleich (reconcile), Verschiebe-Erkennung
      src/sidecar_sync.rs .lumen-Abgleich Katalog ↔ Datei, pending_writes
      src/xmp.rs          XMP lesen/schreiben
      src/thumbs.rs       Cache-DB, Schlüssel, Erzeugung (eingebettet), Räumung
      src/jobs.rs         Job-System (Fortschritt, Abbruch, Prioritäten)
      src/hooks.rs        interne Registries: Import-, Metadaten-, Aktions-Hooks
    app/lumen/         + library/ (Ansicht, Raster, Liste, Filterleiste, Quellen,
                         Meta-Steuerung, Stapelleiste, Jobleiste, Kamera-Dialog)
                       + view.rs (Hauptansicht Bibliothek | Editor)
                       + catalog_bridge.rs (Kanäle zum Katalog, Zeilen-Cache, Textur-LRU)
```

`lumen-catalog` hängt ab von `lumen-core`, `lumen-raw`, `lumen-sidecar`; **nicht**
von `lumen-gpu` oder egui. Entwickelte Vorschaubilder gibt die App in Auftrag
(sie kennt `lumen-gpu`), der Katalog speichert nur das Ergebnis (A15).

### Threads

| Thread | Besitzer | Aufgabe | Weckt UI |
|---|---|---|---|
| UI (eframe) | App | `logic()`: Kanäle leeren, Texturen hochladen (sichtbare zuerst und alle, Vorlauf ≤ 8 je Frame, A31), Zustand; `ui()`: nur zeichnen | – |
| `lumen-catalog-w` | lumen-catalog | einzige Schreib-Verbindung; `CatalogCmd` der Reihe nach, Bündel je 256 Zeilen bzw. 50 ms | über Weckruf-Callback (`ctx.request_repaint`) |
| `lumen-catalog-read` | lumen-catalog | Lese-Verbindung: ID-Listen, Seiten, Zähler, Ordnerbaum | ja |
| `lumen-job-N` (Pool) | lumen-catalog | Hintergrund-Jobs: Metadaten, eingebettete Vorschaubilder, Hash, XMP, Abgleich; Größe aus `CpuBudget` | ja |
| `lumen-card-copy` | lumen-catalog | Kamera-Import (lesen → schreiben), daneben `lumen-card-hash` (SHA-256 über dieselben Puffer) | ja |
| `lumen-watch` | lumen-catalog | notify-Debouncer, Ereignisse → Abgleichsaufträge | über Writer |
| `lumen-volumes` | lumen-catalog | mountinfo-`poll` (Linux) bzw. Laufwerksabfrage (Windows): Volumes online/offline, Karten | ja |
| `lumen-thumb-io` (4, A31) | App | JPEG aus Cache-DB lesen + dekodieren + auf Kachelgröße verkleinern (RGBA8) | ja |
| `lumen-thumb-gpu` | lumen-gpu | `ThumbRenderer`: Decode (1 OpenMP-Thread) + Render über `GpuScheduler`, ein Submit je Pass (A52) | ja |
| `lumen-gpu-bg` | lumen-gpu | Scheduler-Tor: Hintergrund-Submits, `on_submitted_work_done` | – |
| bestehend: `lumen-open`, `lumen-prepare`, `lumen-io`, `lumen-hash`, `lumen-pipelines` | App/lumen-raw | wie N3–N5 | wie bisher |

Alle Hintergrund-Threads laufen mit niedriger OS-Priorität (Linux `nice 10` per
`libc::setpriority` auf die eigene TID, Windows `THREAD_PRIORITY_BELOW_NORMAL`).

### Datenfluss

```
Referenz-Import:  Ordnerdialog → Job Import
   Phase 1  walkdir → stat → Writer: folders/images (meta_state=pending)  → UI: Platzhalter
   Phase 2  Pool: read_meta + eingebettete Vorschau 400 + .lumen/.xmp lesen
            → Writer (Bündel 256): Metadaten, sort_time, edits, rating/label/flag
            → Cache-DB: thumbs(400, embedded)                              → UI: Kacheln
   Phase 3  Pool (niedrigste Priorität, ≤ 2 Threads): sha256_file → Writer: content_sha256
            → Verschiebe-Kandidaten auflösen, .lumen-Fingerabdruck prüfen

Kamera-Import:   lumen-volumes meldet Karte → Banner → Dialog (Aufnahmedaten per Kopf-Leser)
   je Datei: Duplikat-Kandidaten (source_name/file_name + size)? → ggf. Hash vergleichen
             → Kopie in .lumen-tmp-* (lesen → schreiben + hashen) → fsync → rename
             → Writer: images (hash done, Metadaten aus dem Dialog-Durchgang)
             → Pool: eingebettete Vorschau 400

Bibliothek:      Filter/Quelle/Sortierung → Read: ID-Liste + Gesamtzahl (Generation)
                 sichtbare Zeilen → Read: Seite (≤ 256 Zeilen) → Zeilen-Cache (LRU 2 000)
                 sichtbare Kacheln → thumb-io: BLOB → RGBA8 → logic(): Textur-LRU (Byte-Budget)
Meta ändern:     Taste/Klick → Zeilen-Cache sofort (optimistisch) → Writer: UPDATE
                 → OK: bestätigt / Fehler: Feld-Rollback + library-error
                 → XMP-Job, wenn `xmp_write` (Standard an, O1 = b)
Editor:          Bild öffnen per ImageId → Pfad aus Katalog → open_with (N3)
                 Autosave → Writer: edits (zuerst) → erwartete Signatur anmelden
                 → lumen-io: .lumen (danach, A61)
                 Verlassen/2 s Ruhe → Thumb-Render aus Proxy → Cache (developed)
```

### Katalog-API (Auszug, Builder darf Namen glätten)

```rust
pub struct Catalog { /* Sender an Writer und Reader, Job-Registry */ }
impl Catalog {
    pub fn open(paths: &CatalogPaths, notify: Notify) -> Result<Catalog, OpenError>;
    pub fn query(&self, q: LibraryQuery, gen: u64);            // Ergebnis per poll()
    pub fn fetch_rows(&self, ids: Vec<ImageId>, gen: u64);
    pub fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64);
    pub fn upsert_edit(&self, id: ImageId, state: &ImageEditState, at: Millis, req: u64);
    pub fn import_folder(&self, root: PathBuf) -> JobId;
    pub fn card_scan(&self, card: CardId) -> JobId;            // Dialog-Daten
    pub fn card_import(&self, plan: CardImportPlan) -> JobId;
    pub fn rescan_folder(&self, id: FolderId) -> JobId;
    pub fn remove_folder(&self, id: FolderId, req: u64);
    pub fn remove_images(&self, ids: Vec<ImageId>, req: u64);
    pub fn reconcile(&self, reason: ReconcileReason);          // Fokus, Volume online
    pub fn prioritize(&self, visible: Vec<ImageId>);           // Vorrang Phase 2 + Thumbs
    pub fn store_thumb(&self, id: ImageId, t: RenderedThumb);  // entwickelt (Editor/ThumbRenderer)
    pub fn rebuild_thumbs(&self, scope: ThumbScope) -> JobId;  // Auswahl bzw. Quelle
    pub fn dismiss_card(&self, card: CardId);                  // bis zum Aushaengen
    pub fn set_photo_root(&self, root: PathBuf, req: u64);     // Kamera-Import-Wurzel
    pub fn cancel(&self, job: JobId);
    pub fn poll(&self) -> Vec<CatalogEvent>;                   // nur aus logic()
}
pub struct LibraryQuery { pub source: Source, pub filter: LibraryFilter, pub sticky: Vec<ImageId> }
pub enum Source { All, LastImport, Missing, Folder { id: FolderId, recursive: bool } }
```

`LibraryFilter`, `ImageMetaPatch`, `ImageMeta`, `ColorLabel`, `ImageFlag`,
`ImageSort` kommen unverändert aus `lumen_core::library` (N1, vektorgeprüft).

## Datenmodell

### Ablage

| Datei | Ort (Linux) | Ort (Windows) |
|---|---|---|
| Katalog `catalog.sqlite` (+ `-wal`, `-shm`) | `data_dir()` = `$XDG_DATA_HOME/lumen` bzw. `~/.local/share/lumen` | `%LOCALAPPDATA%\Lumen` (A4, Abweichung von `%APPDATA%` der Desktop-Spec) |
| Sperre `catalog.lock` | neben dem Katalog | dto. |
| Sicherungen `backups/catalog-v{alt}-{JJJJMMTT-hhmmss}.sqlite` | `data_dir()/backups/`, die letzten 3 bleiben | dto. |
| Vorschaubild-Cache `thumbs.sqlite`, `thumbs/ab/cd/<id>-<sig>-1600.jpg` | `cache_dir()` = `$XDG_CACHE_HOME/lumen` bzw. `~/.cache/lumen` | `%LOCALAPPDATA%\Lumen\cache` |
| Einstellungen `settings.toml` | `config_dir()` wie N3 | wie N3 |

`LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR` wie bisher, neu `LUMEN_CACHE_DIR`
(`app_dirs::cache_dir()`, gleiche XDG-Regeln als reine Funktion, A5).

### Pragmas beim Öffnen

`journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5000`,
`temp_store=MEMORY`, `cache_size=-16000`; neue Datei: `application_id=0x4C554D4E`
(„LUMN“). Eine fremde `application_id` ≠ 0 → nicht öffnen („keine Lumen-Datei“).
`PRAGMA optimize` beim Schließen. Keine eigene Kollation: die natürliche
Namensreihenfolge (Groß/Klein gefaltet, gleich `lumen_core::util::natural::natural_cmp`,
A9) steht als vorberechneter Byte-Schlüssel `images.name_key` in der Zeile und ist
indiziert (A49); SQLite vergleicht ihn binär.

### Schema `001_init.sql`

```sql
CREATE TABLE catalog_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- Schluessel: catalog_uuid (zufaellig, 32 hex), created_at, created_by (writer), clean_shutdown
-- Name catalog_meta wie in der N7-Spec (A71)

-- Alle Ids mit AUTOINCREMENT: nie wiederverwendet (folder:<id> in settings, Ereignisse,
-- Plugins; A66)
CREATE TABLE volumes (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  kind            TEXT NOT NULL CHECK (kind IN ('fixed','removable','network')),
  identity        TEXT NOT NULL UNIQUE,  -- 'uuid:<fs-uuid>:<mount-root>' | 'win:<volume-guid>' | 'net:<quelle>' | 'path:<einhaengepunkt>' (A41)
  is_card         INTEGER NOT NULL DEFAULT 0, -- DCIM/ in der Wurzel: nie schreiben (A47)
  case_insensitive INTEGER NOT NULL DEFAULT 0, -- Windows, vfat/exfat/ntfs-Mounts unter Linux (A58)
  label           TEXT,
  last_mount_path TEXT NOT NULL,          -- zuletzt gesehener Einhaengepunkt bzw. Laufwerkswurzel
  last_seen_at    INTEGER NOT NULL        -- ms UTC
);

CREATE TABLE folders (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  volume_id    INTEGER NOT NULL REFERENCES volumes(id),
  rel_path     TEXT NOT NULL,             -- '/'-getrennt relativ zur Volume-Wurzel, '' = Wurzel
  parent_id    INTEGER REFERENCES folders(id) ON DELETE CASCADE,
  is_root      INTEGER NOT NULL DEFAULT 0,-- vom Nutzer hinzugefuegt (Import-Wurzel)
  last_scan_at INTEGER,
  UNIQUE (volume_id, rel_path)
);

CREATE TABLE imports (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  kind        TEXT NOT NULL CHECK (kind IN ('reference','card')),
  source      TEXT NOT NULL,              -- Ordnerpfad bzw. Kartenlabel + Wurzel
  started_at  INTEGER NOT NULL,
  finished_at INTEGER,
  added       INTEGER NOT NULL DEFAULT 0,
  skipped     INTEGER NOT NULL DEFAULT 0,
  failed      INTEGER NOT NULL DEFAULT 0,
  cancelled   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE images (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  folder_id      INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  file_name      TEXT NOT NULL,
  name_key       BLOB NOT NULL,           -- natural_key(file_name), A49
  source_name    TEXT,                    -- Name auf der Karte (nur Kamera-Import), A46
  size           INTEGER NOT NULL,
  mtime_ns       INTEGER NOT NULL,
  content_sha256 BLOB CHECK (content_sha256 IS NULL OR length(content_sha256) = 32),
  hash_state     TEXT NOT NULL DEFAULT 'pending' CHECK (hash_state IN ('pending','done','failed')),
  format         TEXT,                    -- 'raw:nef' … | 'jpeg' | 'png' | 'tiff' | 'unknown'
  compression    TEXT,                    -- RawCompression-Wire-Name oder NULL (Plugin-Spec Anhang)
  width          INTEGER, height INTEGER, -- nach Orientierung
  orientation    INTEGER,
  captured_at    INTEGER,                 -- Kamerazeit ohne Zone, Sekunden (wie RawMeta.captured_at)
  sort_time      INTEGER NOT NULL,        -- captured_at, sonst mtime in Ortszeit (A8)
  make TEXT, model TEXT, lens TEXT,
  focal_len      REAL, iso INTEGER, f_number REAL,
  exposure_time  TEXT,                    -- '1/250', '2.5'
  meta_state     TEXT NOT NULL DEFAULT 'pending' CHECK (meta_state IN ('pending','done','failed')),
  rating         INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
  color_label    TEXT CHECK (color_label IN ('red','yellow','green','blue','purple')),
  flag           TEXT NOT NULL DEFAULT 'none' CHECK (flag IN ('none','pick','reject')),
  missing        INTEGER NOT NULL DEFAULT 0,
  imported_at    INTEGER NOT NULL,
  import_id      INTEGER REFERENCES imports(id) ON DELETE SET NULL,
  meta_changed_at INTEGER,                -- letzte Bewertungs-/Label-/Markierungsaenderung, ms UTC
  xmp_name       TEXT,                    -- gefundene XMP-Datei ('DSC_0001.xmp' bzw. '.NEF.xmp')
  xmp_mtime_ns   INTEGER,
  sidecar_state  TEXT NOT NULL DEFAULT 'none'
                 CHECK (sidecar_state IN ('none','ok','newer','corrupt','unreadable','mismatch')),
  UNIQUE (folder_id, file_name)
);
CREATE INDEX ix_images_sort        ON images (sort_time, id);
CREATE INDEX ix_images_rating      ON images (rating, sort_time);
CREATE INDEX ix_images_folder_rat  ON images (folder_id, rating);
CREATE INDEX ix_images_label       ON images (color_label);
CREATE INDEX ix_images_flag        ON images (flag);
CREATE INDEX ix_images_hash        ON images (content_sha256);
CREATE INDEX ix_images_name       ON images (name_key, id);
CREATE INDEX ix_images_size        ON images (size);   -- Duplikat-Kandidaten, Namensvergleich in Rust (A46, A58)
CREATE INDEX ix_images_import      ON images (import_id);

CREATE TABLE edits (
  image_id         INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  state_json       TEXT NOT NULL,         -- ImageEditState, camelCase, = .lumen editState
  edit_hash        BLOB NOT NULL,         -- SHA-256 des kanonischen JSON (A13)
  revision         INTEGER NOT NULL,      -- ohne Default; erste Zeile = 1, „0“ = keine Zeile (Web-Semantik, A71)
  updated_at       INTEGER NOT NULL,      -- ms UTC
  provisional      INTEGER NOT NULL DEFAULT 0, -- aus .lumen, Fingerabdruck noch nicht geprueft
  sidecar_saved_at TEXT,                  -- savedAt der zuletzt gelesenen/geschriebenen .lumen
  sidecar_len      INTEGER,
  sidecar_mtime_ns INTEGER,
  sidecar_sha256   BLOB
);

CREATE TABLE pending_writes (
  image_id   INTEGER NOT NULL REFERENCES images(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('sidecar','xmp')),
  created_at INTEGER NOT NULL,
  attempts   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (image_id, kind)
);

CREATE TABLE plugin_meta (               -- Plugin-Spec §10; N6 legt nur an
  image_id  INTEGER NOT NULL REFERENCES images(id) ON DELETE CASCADE,
  plugin_id TEXT NOT NULL,
  key       TEXT NOT NULL,
  value     TEXT NOT NULL CHECK (length(value) <= 4096),
  PRIMARY KEY (image_id, plugin_id, key)
);
```

- **`presets`** kommt mit N7 als Migration 002 (Desktop-Spec-Entwurf), nicht in N6.
- **`thumbs`** liegt nicht im Katalog, sondern in `thumbs.sqlite` (A14).
- Pfade sind UTF-8-Text. Dateinamen, die nicht als UTF-8 darstellbar sind (Linux
  Bytes, Windows ungepaarte Surrogate), werden übersprungen und gezählt
  („n Dateien mit nicht unterstütztem Namen übersprungen“, A10).
- Absoluter Pfad = aktueller Einhängepunkt des Volumes + `rel_path` + `file_name`.
  `rel_path` ist relativ zum Einhängepunkt, also relativ zur Mount-Wurzel, die in der
  Identität steht (A41).
- `UNIQUE (folder_id, file_name)` und `UNIQUE (volume_id, rel_path)` vergleichen
  binär. Auf Volumes mit `case_insensitive = 1` entstehen Zeilen nur aus
  Verzeichnislisten (die dort keine zwei Schreibweisen liefern); Abgleich und
  Duplikat-Suche vergleichen Namen dort in Rust gefaltet (`str::to_lowercase`), eine
  reine Groß/Klein-Umbenennung ist ein Umbenennen der Zeile (A58).

### Vorschaubild-Cache `thumbs.sqlite`

```sql
CREATE TABLE cache_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL); -- catalog_uuid, gen_version
CREATE TABLE thumbs (
  image_id     INTEGER NOT NULL,
  size_px      INTEGER NOT NULL CHECK (size_px IN (400, 1600)),
  kind         TEXT NOT NULL CHECK (kind IN ('embedded','developed','decoded')),
  src_sig      BLOB NOT NULL,     -- SHA-256(size ‖ mtime_ns), ab bekanntem Inhalts-Hash dieser (A70)
  edit_hash    BLOB,              -- NULL = ohne Bearbeitung
  gen_version  INTEGER NOT NULL,  -- Erzeuger-Version (Konstante, bei Aenderung alles veraltet)
  w INTEGER NOT NULL, h INTEGER NOT NULL,
  jpeg         BLOB,              -- nur 400
  file_rel     TEXT,              -- nur 1600
  bytes        INTEGER NOT NULL,
  created_at   INTEGER NOT NULL,
  last_used_at INTEGER NOT NULL,
  PRIMARY KEY (image_id, size_px)
);
```

Passt `catalog_uuid` nicht zum Katalog (Katalog neu angelegt), wird der Cache
geleert. Eine beschädigte Cache-DB wird still gelöscht und neu angelegt.

### Einstellungen (`settings.toml`, Ergänzung zu N3)

```toml
[library]
view = "grid"            # "grid" | "list"  (Web lumen.library.view)
tile_size = 200          # Kachelbreite in logischen Pixeln, 140..320, Schritt 20
source = "all"           # "all" | "last-import" | "missing" | "folder:<id>"
[library.filter]         # filter_to_pairs, Standardwerte werden nicht geschrieben
minRating = "3"
colorLabel = ["red", "none"]
flag = "pick"
sort = "rating_desc"

[import]
photo_root = "/home/manuel/Bilder/Fotos"   # Kamera-Import-Wurzel
card_prompt = true       # Banner bei erkannter Karte
xmp_write = true         # O1 = b: Standard an, „Bewertungen in XMP schreiben“
xmp_label_names = "de"   # "de" | "en", nur fuer neue Labels (A62)

[cache]
thumbs_1600_max_mb = 2048
```

Unbekannte Schlüssel bleiben erhalten (N3-Regel). Standard `photo_root`: Linux
`XDG_PICTURES_DIR` aus `~/.config/user-dirs.dirs`, sonst `~/Pictures`, jeweils
`/Fotos`; Windows `FOLDERID_Pictures` (`SHGetKnownFolderPath`) + `\Fotos` (A11).

## Funktionen im Detail

### Start, Katalog öffnen, Migration

1. App startet, `Catalog::open` auf `lumen-catalog-w` (Start blockiert die UI
   nicht; bis zur Antwort zeigt die Bibliothek `library-loading` „Lädt …“).
2. `catalog.lock` per `File::try_lock` (stabil seit Rust 1.89). Belegt →
   Fehlerseite „Lumen läuft bereits mit diesem Katalog. Bitte das andere Fenster
   verwenden.“ (`catalog-locked`), Knopf „Beenden“. Keine Übergabe an die laufende
   Instanz in N6 (A7).
3. Datei fehlt → neu anlegen, Migration 1, `catalog_meta.catalog_uuid`.
4. `user_version` > bekannt → Fehlerseite „Der Katalog stammt aus einer neueren
   Lumen-Version und kann nicht geöffnet werden.“ (`catalog-newer`); nichts wird
   geschrieben, kein Nur-Lese-Modus in N6.
5. `user_version` < bekannt → Sicherung per `VACUUM INTO`, dann jede Stufe in
   eigener Transaktion (`execute_batch` + `PRAGMA user_version = n`). Scheitert eine
   Stufe → Rollback, Fehlerseite mit Pfad der Sicherung.
6. `PRAGMA quick_check` beim Start nur, wenn der letzte Lauf nicht sauber beendet
   wurde (`catalog_meta.clean_shutdown = 0`). Schlägt er fehl → Dialog
   `catalog-corrupt` „Der Katalog ist beschädigt.“ mit „Letzte Sicherung
   wiederherstellen“ (falls vorhanden) und „Neuen Katalog anlegen“ (alter wird nach
   `catalog.sqlite.corrupt-<ts>` umbenannt; Bearbeitungen kommen beim erneuten
   Import aus den `.lumen`-Dateien zurück).
7. Danach: Volumes auflösen (offline/online), `pending_writes` abarbeiten,
   Watcher starten, liegengebliebene `.lumen-tmp-*` (älter als 1 h, nur in
   Ordnern des Katalogs und unter `photo_root`) löschen.
8. **Startansicht**: Bibliothek; mit Pfad auf der Kommandozeile oder per
   Drag & Drop der Editor (N3-Verhalten, A22).

### Volumes, offline und fehlt

- **Identität**
  - Linux: Einhängepunkt über `/proc/self/mountinfo` (längster passender
    Präfix). Blockgerät → UUID über `/dev/disk/by-uuid/*` **plus Mount-Wurzel**
    (mountinfo Feld 4, z. B. `/@home` bei btrfs-Subvolumes, Unterpfad bei
    Bind-Mounts): `uuid:<uuid>:<mount-root>` (A41). Grund: auf CachyTop liegen `/`
    (`/@`), `/home` (`/@home`) und `/srv` (`/@srv`) auf derselben UUID; ohne
    Mount-Wurzel landeten sie in einer `volumes`-Zeile mit wechselndem
    Einhängepunkt. Ist dieselbe Identität mehrfach eingehängt (Bind-Mount desselben
    Teilbaums), gilt der kürzeste Einhängepunkt, die übrigen werden ignoriert.
    Netz-Dateisysteme (`nfs`, `nfs4`, `cifs`, `smb3`, `fuse.sshfs`, `9p`):
    `net:<quelle>`. Sonst `path:<einhängepunkt>`. Art `removable`, wenn
    `/sys/dev/block/<maj:min>/removable` bzw. das Elterngerät 1 meldet, der Bus USB/
    MMC ist (`/sys/dev/block/<maj:min>/device` → Pfad enthält `/usb` bzw. `mmc`) oder
    der Einhängepunkt unter `/run/media/` oder `/media/` liegt. `case_insensitive`
    für `vfat`, `exfat`, `ntfs`, `ntfs3`, `fuseblk` (A58).
  - Windows: `GetVolumePathNameW` → Wurzel, `GetVolumeNameForVolumeMountPointW` →
    `win:<GUID>`, Label/Seriennummer aus `GetVolumeInformationW`; `DRIVE_REMOTE` →
    `net:<UNC>` (`WNetGetUniversalNameW` für zugeordnete Laufwerke).
    Scheitert `GetVolumeNameForVolumeMountPointW` (z. B. `subst`-Laufwerk) →
    `path:<Laufwerkswurzel>`, Art wie das Ziellaufwerk laut `QueryDosDeviceW` (A48).
    Art: `GetDriveTypeW` **plus Bus-Typ** über `IOCTL_STORAGE_QUERY_PROPERTY`
    (`StorageDeviceProperty`, nur Abfragerecht, kein Schreibzugriff):
    `BusTypeUsb`, `BusTypeSd`, `BusTypeMmc`, `BusType1394` → `removable`, auch bei
    `DRIVE_FIXED` (USB-SSDs/-Platten). So werden sie nicht überwacht („Hardware
    sicher entfernen“) und nicht automatisch gehasht (A24, A48).
    `case_insensitive = 1` immer.
  - **Karten-Volume** (`is_card = 1`): `DCIM/` in der Wurzel, gleich welche Art.
    Auf Karten-Volumes schreibt Lumen nie: `.lumen` geht immer in den
    Ausweichordner, XMP wird nie geschrieben, `pending_writes` entstehen dort nicht
    (A47). Gilt auch für lose Dateien, die direkt von der Karte geöffnet werden.
- **Online/offline**: `lumen-volumes` prüft beim Start und bei jedem
  Ein-/Aushängen (Linux mountinfo-Ereignis, Windows Abfrage 1,5 s), ob die
  Identität unter einem Einhängepunkt erreichbar ist; ein geänderter
  Einhängepfad (`/run/media/manuel/T7` → `/mnt/t7`, `E:` → `F:`) wird in
  `last_mount_path` übernommen.
- **Offline-Volume**: seine Ordner erscheinen grau mit „(offline)“, Kacheln
  zeigen das Cache-Vorschaubild mit Abzeichen `image-offline-{id}` „Offline“.
  Bewertung, Label, Markierung bleiben änderbar (Katalog); Schreibvorgänge für
  `.lumen`/XMP landen in `pending_writes` und laufen, sobald das Volume zurück ist.
  Öffnen im Editor geht nicht: Banner „Das Laufwerk „T7“ ist nicht verbunden.“
- **Fehlt** (`missing = 1`) nur, wenn das Volume online ist und die Datei nicht
  existiert. Kachel abgedunkelt (wie abgelehnt, ohne Graustufe) mit Abzeichen
  `image-missing-{id}` „Fehlt“. Quelle „Fehlende Dateien (n)“ erscheint, sobald n > 0.
  Taucht die Datei wieder auf (gleicher Pfad), wird `missing = 0`.

### Referenz-Import

**Auslöser**: Menü „Datei → Ordner hinzufügen…“ (`builtin.import.add_folder`,
Strg+Umschalt+I), Knopf `import-folder-open` in der Quellenleiste,
`library-empty-add-folder` im Leerzustand, Drag & Drop eines Ordners auf die
Bibliothek. Ordnerdialog über `rfd` (wie N3 `file_dialog`). Werden **Bilddateien**
auf die Bibliothek gezogen (Web: Ablegen = Hochladen), nimmt Lumen ihre
Elternordner auf (doppelte zusammengefasst, je Ordner wie ein Ordner-Ablegen),
Ansage „2 Ordner werden in den Katalog aufgenommen.“; auf der Editor-Ansicht bleibt
das N3-Verhalten (A57).

**Regeln**
- Rekursiv; versteckte Einträge (Name beginnt mit `.`; unter Windows zusätzlich
  Attribut `FILE_ATTRIBUTE_HIDDEN` oder `FILE_ATTRIBUTE_SYSTEM`, also auch
  `$RECYCLE.BIN` und `System Volume Information`, wie N3 `list_folder`) und
  `.lumen-tmp-*` werden übersprungen; symbolische Links werden nicht verfolgt
  (Schleifen), auf Windows auch keine Junctions.
- Aufgenommen werden Dateien mit Endung aus `SUPPORTED_EXT` (`folder.rs:21`,
  11 RAW + jpg/jpeg/png/tif/tiff, Groß/Klein egal). Das Format wird in Phase 2 per
  Magic Bytes bestätigt (`detect_format`/`refine_format`); passt der Inhalt nicht →
  `format='unknown'`, Kachel mit Abzeichen `image-error-{id}` „Format nicht erkannt“.
- Ordner liegt schon im Katalog (gleich oder Unterordner einer Wurzel) → Meldung
  „Dieser Ordner ist schon im Katalog. Er wird neu eingelesen.“ und Neu-Einlesen.
  Ordner ist **Elternordner** vorhandener Wurzeln → wird neue Wurzel, die alten
  Wurzeln werden Unterordner (`is_root = 0`), Bilder behalten ihre IDs.
- Ordner liegt auf einem Karten-Volume (`DCIM/` in der Wurzel) → Hinweis
  „Dateien auf der Karte werden nur verknüpft, nicht kopiert. Zum Kopieren „Von
  Karte importieren“ verwenden.“ mit „Trotzdem verknüpfen“ / „Von Karte
  importieren“ (A23). Verknüpfte Kartenbilder sind bewertbar, aber Lumen schreibt
  dort nichts (`.lumen` in den Ausweichordner, kein XMP, A47).
- Ordner liegt unter einer überwachten Wurzel oder `photo_root`: Importer und
  Watcher können dieselbe Datei melden. Der Writer fügt Watcher-Zeilen mit
  `INSERT … ON CONFLICT(folder_id, file_name) DO NOTHING` ein, Importer-Zeilen mit
  `ON CONFLICT DO UPDATE` (Importer gewinnt: `import_id` nur gesetzt, wenn bisher
  NULL bzw. beim Kamera-Import immer, `content_sha256`/`hash_state`/Metadaten aus
  dem Importer); der Zähler `added` zählt der Importer selbst, unabhängig davon,
  wer die Zeile zuerst angelegt hat (A44).

**Phasen** (ein Job, Fortschritt je Phase in der Jobleiste)
1. **Durchlaufen**: walkdir, `stat`, Ordner- und Bildzeilen gebündelt einfügen
   (`meta_state='pending'`, `sort_time` = mtime). Im selben Durchlauf werden
   `<name>.lumen`, `<base>.xmp` und `<name>.xmp` im Verzeichnisinhalt erkannt (kein
   zusätzliches `stat`). Das Raster zeigt Platzhalter, sobald das erste Bündel
   geschrieben ist (Ereignis `ImagesAdded` → Neuabfrage, höchstens alle 500 ms).
2. **Metadaten + Vorschaubild**, Pool (`CpuBudget::background_workers()`,
   höchstens 4): je Bild `RawSource` (lokal mmap, Wechseldatenträger und
   Netzlaufwerke `RawSource::open_read`, A43),
   `read_meta`, eingebettete Vorschau ≥ 400 px (`DecoderRegistry::embedded_preview`),
   `.lumen` lesen (siehe „Begleitdatei“), XMP lesen (siehe „XMP“), 400-px-JPEG
   erzeugen (siehe „Vorschaubild-Cache“). Ergebnisse gebündelt je 256 Bilder oder
   50 ms an den Writer. **Vorrang** für sichtbare Kacheln: die App meldet die
   sichtbaren IDs (`Catalog::prioritize(ids)`), die Warteschlange nimmt sie zuerst.
3. **Hash** (siehe „Hash-Job“).

Abbruch: Phase 1 hört auf (schon eingefügte Zeilen bleiben, Ordner bleibt im
Katalog, `imports.cancelled = 1`); Phasen 2/3 laufen beim nächsten Start für alle
`pending`-Zeilen weiter. Ende: Ansage „Import fertig: 1 000 Bilder, 3 übersprungen,
1 Fehler.“ in `library-announce`; mit Fehlern zusätzlich Dialog `import-result`
mit Liste (Pfad + Grund, höchstens 200 Einträge, Rest gezählt).

### Hash-Job

- Läuft dauerhaft im Hintergrund für alle `hash_state='pending'`, niedrigste
  Priorität, höchstens 2 Threads, pausiert während Phase 1/2 eines Imports und
  während eines Kamera-Imports, schrumpft auf 1 Thread bei Interaktion
  (`CpuBudget`). Wechseldatenträger (inkl. USB-Platten nach Bus-Typ) und
  Netzlaufwerke werden nur gehasht, wenn das Bild geöffnet wird, die
  Verschiebe-Erkennung oder die Duplikat-Prüfung des Kamera-Imports es braucht (A24).
- `lumen_raw::hash::sha256_file(path, &TaskCx)`: streamend, Puffer 1 MiB,
  abbrechbar, liefert `[u8; 32]`; dieselbe Funktion, die der `lumen-hash`-Thread
  in `staged.rs` schon nutzt (herausgezogen); Test: gleich dem
  `StageEvent::Fingerprint` und dem `.lumen`-Fingerabdruck derselben Datei.
- Ändern sich Größe oder mtime während des Hashens → verwerfen, später neu.
- Öffnet der Editor ein Bild, übernimmt der Katalog den Fingerabdruck aus dem
  Ereignis `Fingerprint` (falls Größe/mtime unverändert).
- Nach jedem Hash: `.lumen`-Abgleich (`provisional`), Verschiebe-Kandidaten.

### Kamera-Import

**Erkennung**: `lumen-volumes` meldet ein Volume mit `DCIM/` in der Wurzel
(Linux unter `/run/media/$USER/` oder `/media/$USER/`, Windows jedes Laufwerk außer
Systemlaufwerk, `DRIVE_REMOTE`, `DRIVE_CDROM`, `DRIVE_NO_ROOT_DIR`). Testhaken:
`LUMEN_CARD_ROOTS` (Pfadliste) ersetzt die Erkennung in Tests.

**Banner** (wenn `card_prompt`): in der Bibliothek `card-detected` „Speicherkarte
„NIKON Z6_3“ erkannt.“ mit `card-detected-import` „Importieren …“ (Plan-Ruling 14) und
`card-dismiss` „Ignorieren“ (für diese Karte bis zum Aushängen). Zusätzlich
Quellenzeile `source-card-{n}` (n = 0-basierte Reihenfolge der Erkennung, Plan-Ruling 14) „Karte (E:)“ bzw. „Karte (NIKON Z6_3)“, die den Dialog
öffnet. Nie automatischer Import (A25). Menü „Datei → Von Karte importieren…“
(`builtin.import.card`), aktiv nur mit erkannter Karte.

**Dialog** `card-import-dialog` (modal):
```
┌ Von Karte importieren ─────────────────────────────────────────┐
│ Karte: NIKON Z6_3 (E:)  ·  1 234 Fotos · 41,2 GB                │
│ Ziel: /home/manuel/Bilder/Fotos              [Ändern …]         │
│ Ordner: JJJJ/JJJJ-MM-TT (nach Aufnahmedatum)                    │
│ ┌─────────────────────────────────────────────────────────────┐ │
│ │ [x] 2026-12-04   612 Fotos  20,1 GB                         │ │
│ │ [x] 2026-12-05   598 Fotos  19,8 GB                         │ │
│ │ [ ] 2026-11-29    24 Fotos   1,3 GB  · vermutlich schon da  │ │
│ └─────────────────────────────────────────────────────────────┘ │
│ Ausgewählt: 1 210 Fotos · 39,9 GB · frei am Ziel: 412 GB        │
│                               [Abbrechen]  [Importieren]        │
└─────────────────────────────────────────────────────────────────┘
```
- Beim Öffnen liest ein Job alle unterstützten Dateien unter `DCIM/` (rekursiv,
  nur `read`, kein mmap): Größe, mtime, Aufnahmedatum über den **Kopf-Leser**
  `lumen_raw::head` (A43): je Datei ein begrenzter Präfix von 256 KiB, bei Bedarf
  einmal auf 4 MiB erweitert; Formate: TIFF-basierte RAWs (NEF, NRW, CR2, ARW,
  DNG, ORF, RW2, PEF, SRW) und TIFF über IFD0/EXIF-IFD, JPEG über APP1-EXIF, CR3
  über ISOBMFF (`moov` → `uuid` → `CMT1/CMT2`), RAF über den Kopf-Verweis auf das
  eingebettete JPEG (dessen APP1). Nicht im Präfix gefunden oder unbekannter Aufbau
  → mtime (Ortszeit, exFAT 2 s) und die Datei zählt in der Gruppe als „Datum aus
  Dateizeit“ (kleiner Hinweis in der Gruppenzeile). LibRaw liest auf der Karte nie
  (`libraw_open_buffer` bräuchte die ganze Datei: 41 GB ≈ 7–9 min auf SD). Lesen
  unter Linux mit `O_NOATIME`, wenn erlaubt (sonst still ohne, A63). Bis dahin
  „Aufnahmedaten werden gelesen … 312 von 1 234“ (`card-scan-progress`). Andere Dateien (MOV, MP4, NKSC, THM …) werden gezählt:
  „27 andere Dateien werden nicht importiert.“
- Gruppen je Aufnahmedatum (Kamerazeit, keine Zonenumrechnung, A8), absteigend.
  „vermutlich schon da“ = alle Dateien der Gruppe haben einen Name+Größe-Treffer im
  Katalog (`source_name` oder `file_name`) oder Zielordner; solche Gruppen sind abgewählt, alle anderen gewählt.
  Checkbox je Gruppe `card-group-{JJJJ-MM-TT}`, „Alle“ `card-group-all`.
- Ziel `card-target` mit „Ändern …“ (Ordnerdialog), geänderte Wurzel wird in
  `import.photo_root` gespeichert. Freier Platz < Auswahl + 1 GB → Text rot,
  „Importieren“ aus, Hinweis „Am Ziel ist nicht genug Platz frei.“
- `card-import-start` „Importieren“, `card-import-cancel` „Abbrechen“.

**Kopieren je Datei** (Job `lumen-card-copy`, eine Datei nach der anderen,
sortiert nach Aufnahmezeit):
1. Zielordner `<photo_root>/<JJJJ>/<JJJJ-MM-TT>/` aus `captured_at`, sonst mtime
   (Ortszeit); `create_dir_all`; neuer Ordner wird Katalog-Ordner unter der Wurzel
   `photo_root` (die beim ersten Kamera-Import als Wurzel angelegt wird).
2. **Duplikat**: Kandidaten = Katalog-Bilder mit gleicher `size` (Index
   `ix_images_size`) und gleichem Kartennamen in `source_name` **oder** `file_name`
   (Namensvergleich in Rust, gefaltet auf `case_insensitive`-Volumes, A58), plus
   Dateien im Zielordner mit gleicher Größe und dem Namen oder einer Suffix-Form
   (`DSC_0001-2.NEF`, `-3`, …). Keine Kandidaten → neu. Sonst SHA-256 der
   Kartendatei (ein Lesedurchgang) gegen den Hash der Kandidaten → gleich:
   überspringen („schon vorhanden“), Zähler `skipped` (A46).
   Fehlt der Hash eines Kandidaten, wird er gerechnet, sofern die Datei lesbar ist
   (fest, Wechseldatenträger, Netz: nur lesen). Ist der Kandidat **offline oder
   fehlt** und hat keinen Hash, gilt er nicht als Treffer: die Kartendatei wird
   kopiert (eine Kopie zu viel verliert nichts) und im Ergebnis gezählt als
   „n Fotos kopiert, Duplikatprüfung nicht möglich (Laufwerk nicht verbunden)“ (A59).
3. **Namenskonflikt** (gleicher Name im Zielordner, anderer Inhalt, z. B.
   Zähler-Überlauf oder zweite Kamera): Ziel `DSC_0001-2.NEF`, `-3`, …; vor jeder
   Suffix-Stufe wird eine vorhandene Datei gleicher Größe gehasht und verglichen
   (gleich → überspringen statt `-3` anzulegen).
4. **Kopie**: `<ziel>/.lumen-tmp-<16 hex>-<name>` mit `create_new`, Puffer 4 MiB,
   jeder Puffer geht an das Schreiben und über einen Kanal an `lumen-card-hash`
   (Hash im selben Lesedurchgang, parallel); danach `sync_all`, mtime der Quelle
   setzen (`File::set_modified`), Existenzprüfung des Endnamens, `rename`, unter
   Linux `fsync` des Verzeichnisses. Unter Windows ersetzt `std::fs::rename`
   vorhandene Ziele; deshalb die Existenzprüfung direkt davor (Zielordner gehört
   Lumen, Wettlauf vernachlässigt, A26).
5. **Katalog**: erst jetzt Zeile mit `content_sha256` (`hash_state='done'`),
   `source_name` (Name auf der Karte), Metadaten aus dem Dialog-Durchgang,
   `import_id` als Importer-Upsert (A44: eine Watcher-Zeile für denselben Pfad, die
   durch das `rename` entstanden sein kann, wird überschrieben, nicht verdoppelt);
   danach Vorschaubild im Pool.
6. Fehler je Datei (Lesefehler, Zielplatte voll, Rechte): Temp-Datei löschen,
   Zähler `failed`, Liste für `import-result`. Platte voll → Job bricht ab.
   Karte gezogen (Quelle verschwindet / E/A-Fehler auf allen folgenden Dateien)
   → Abbruch, Meldung „Die Karte wurde entfernt. 312 von 1 210 Fotos sind
   importiert.“
7. Abbruch durch den Nutzer: aktuelle Temp-Datei löschen, fertige Kopien bleiben
   im Katalog.

Auf der Karte wird nichts geschrieben, umbenannt oder gelöscht; zwischen zwei
Dateien bleibt kein Handle offen. Keine Prüf-Rücklesung der Kopie (A27: Rücklesen
käme aus dem Seiten-Cache und prüfte nichts). Nach dem Import wechselt die
Bibliothek auf die Quelle „Letzter Import“.

### Watcher und Abgleich

- **Überwacht** werden alle Katalog-Ordner auf `fixed`-Volumes, die online sind
  (rekursiv je Wurzel). Entprellung 750 ms (`notify-debouncer-full`).
- **Ereignisse → Aufträge** (nie direkt Zeilen ändern, immer über den
  Abgleich der betroffenen Ordner, gebündelt):
  - Erzeugt/geändert (unterstützte Endung): Zeile anlegen bzw. Größe/mtime prüfen;
    geänderter Inhalt eines vorhandenen Bildes → `hash_state='pending'`,
    Metadaten und eingebettetes Vorschaubild neu, Bearbeitung bleibt (A28).
  - Gelöscht: `missing = 1`.
  - Umbenannt/verschoben innerhalb überwachter Ordner (Debouncer liefert alten und
    neuen Pfad): Zeile umhängen (`folder_id`, `file_name`), ID, Bewertung, Edit
    bleiben; Ordner-Umbenennung → `rel_path` des Teilbaums aktualisieren.
  - `.lumen`/`.xmp` erzeugt/geändert → Begleitdatei- bzw. XMP-Abgleich für das Bild;
    vorher Abgleich gegen die Liste **angemeldeter eigener Schreibvorgänge**
    (Pfad → erwartete Länge + SHA-256, 10 s gültig): passt die Datei, ist es Lumens
    eigenes Schreiben, kein Abgleich (A61).
  - Endname, den gerade ein Importer anlegt (`rename` des Kamera-Imports): der
    Watcher legt höchstens eine Zeile per `DO NOTHING` an, der Importer-Upsert gewinnt
    (A44).
  - Neuer Unterordner in einer Wurzel → aufnehmen (wie Phase 1).
  - `.lumen-tmp-*` → ignorieren.
  - Überlauf/Rescan-Ereignis → Abgleich des ganzen betroffenen Wurzelbaums.
- **Abgleich** (`reconcile`, reine Funktion `diff(listing, catalog_rows) ->
  Vec<Change>` + Anwenden): Verzeichnis lesen, Namen/Größe/mtime gegen den Katalog.
  Auslöser: Fenster bekommt den Fokus (höchstens alle 60 s, nur Wurzeln ohne
  gesunden Watcher: Wechseldatenträger, Netz, Watcher-Fehler, A29), Volume kommt
  online, „Neu einlesen“ (`folder-rescan-{id}`, `builtin.library.rescan`), Start.
- **Verschiebe-Erkennung ohne Umbenennungs-Ereignis**: nach einem Abgleich mit
  neuen und fehlenden Bildern werden neue Dateien, deren Größe einem fehlenden
  Bild **mit bekanntem Hash** gleicht, sofort gehasht; gleicher Hash → das fehlende
  Bild wird auf den neuen Pfad umgehängt (ID, Meta, Edit bleiben), die neue Zeile
  entfällt, Ansage „1 verschobenes Bild wiedergefunden.“. Fehlende Bilder ohne Hash
  bleiben „fehlt“; die neue Datei ist ein neues Bild (A24).
- **inotify-Grenze** (`ENOSPC` beim Hinzufügen einer Überwachung): Banner
  `watch-limit` „Lumen kann nicht alle Ordner überwachen (Systemgrenze erreicht).
  Änderungen werden beim Zurückkehren ins Fenster abgeglichen.“; betroffene
  Wurzeln fallen auf den Fokus-Abgleich zurück.

### Begleitdatei `.lumen` und Katalog

Grundsatz: **Der Katalog ist zur Laufzeit die Quelle der Bearbeitung, die
Begleitdatei die portable Kopie.** Beide werden bei jedem Speichern geschrieben.

- **Schreibreihenfolge** (Editor-Autosave, entprellt 1 200 ms wie N3): zuerst
  `edits` im Katalog (Writer, `revision + 1`, `updated_at`), danach `.lumen` über
  `lumen-io` wie N3 (Ausweichordner, `.bak`, „neuere Version“ unverändert). Nach
  erfolgreichem Schreiben merkt der Katalog `sidecar_saved_at`, `sidecar_len`,
  `sidecar_mtime_ns`, `sidecar_sha256`. **Vor** dem Schreiben meldet `lumen-io` die
  erwartete Signatur (Pfad, Länge, SHA-256 des Inhalts) als eigenen Schreibvorgang
  an, damit ein Watcher-Ereignis in der Lücke zwischen Datei und Katalog-Eintrag
  nicht als Fremdänderung zählt (A61, wie bei XMP). Auf Karten-Volumes geht die
  Datei immer in den Ausweichordner (A47). Scheitert die Datei (außer den N3-Fällen
  „neuere Version“/„nicht lesbar“, die nie schreiben) → `pending_writes('sidecar')`,
  Neuversuch bei Start, Fokus und Volume-online. Eine Bearbeitung wird erst als
  Zeile angelegt, wenn der Nutzer etwas ändert (nie beim bloßen Öffnen, N3/N4).
- **Import** (Phase 2): `lumen_sidecar::load(photo, data_dir)` für das Bild.
  | Ergebnis | Verhalten |
  |---|---|
  | keine Datei | nichts |
  | Ok, `image.size` = Dateigröße | `edits` mit `state_json`, `provisional = 1`, Signatur merken; `sidecar_state='ok'`; entwickeltes Vorschaubild einplanen |
  | Ok, Größe verschieden | nicht übernehmen, `sidecar_state='mismatch'` (N3: „anderes Bild“) |
  | neuere Version | nicht übernehmen, `sidecar_state='newer'`; Kachel-Abzeichen `image-sidecar-{id}` „Bearbeitung aus neuerer Version“; Datei wird nie geschrieben |
  | defekt | nicht übernehmen, `sidecar_state='corrupt'`; beim ersten Speichern im Editor greift die N3-Regel (`.bak`, dann neu) |
  | nicht lesbar | wie „neuere Version“, Text „Bearbeitung nicht lesbar“ |
  Nach dem Hash: Fingerabdruck gleich → `provisional = 0`; verschieden →
  Bearbeitung aus dem Katalog entfernen, `sidecar_state='mismatch'`, Vorschaubild
  zurück auf eingebettet (Datei bleibt unberührt).
- **Ausweichordner**: Beim Import werden `<data_dir>/sidecars/*.lumen` einmal
  indiziert (`image.path` → Datei); passt ein Pfad, gilt sie wie eine Datei neben
  dem Foto (Regel „neuerer `savedAt` gewinnt, Gleichstand → neben dem Foto“, N3).
- **Waisen**: Eine `.lumen` ohne Foto (Foto umbenannt) wird beim Import/Abgleich
  über ihren Fingerabdruck einem Katalog-Bild ohne Bearbeitung zugeordnet (wenn
  dessen Hash bekannt ist) und übernommen; die Waise selbst wird nie gelöscht,
  Lumen schreibt beim nächsten Speichern `<neuer name>.lumen` (A19).
- **Externe Änderung** (Watcher, Fokus-Abgleich, Öffnen im Editor): Signatur der
  Datei ≠ gemerkte Signatur →
  - Bild ist im Editor offen → N3-Regeln „Konflikt: Datei ändert sich auf der
    Platte“ unverändert (aktive Sitzung gewinnt, Banner, „Fremde Version übernehmen“).
  - sonst: Datei-`savedAt` > `edits.updated_at` → Datei gewinnt (`edits` ersetzt,
    `provisional` nach Fingerabdruck wie oben, entwickeltes Vorschaubild neu);
    `savedAt` ≤ `updated_at` → Katalog gewinnt, Datei wird beim nächsten
    `pending_writes`-Lauf neu geschrieben (nur wenn sie lesbar und Version 1 ist).
  - Datei gelöscht → kein Konflikt; Katalog behält die Bearbeitung und schreibt die
    Datei beim nächsten Speichern neu (N3-Regel), nicht sofort.
- **Öffnen im Editor**: Startzustand = `edits.state_json` (falls vorhanden), dann
  der N3-Ablauf zum Lesen der Begleitdatei mit obiger Signaturprüfung; die N3-
  Banner bleiben gleich.
- **Lose Dateien** (per Dateidialog/Kommandozeile geöffnet, nicht im Katalog):
  N3-Verhalten unverändert (nur `.lumen`, Blättern im Ordner), dazu Banner
  `catalog-add-folder-banner` „Dieses Bild ist nicht im Katalog.“ mit Knopf
  `catalog-add-folder` „Ordner in den Katalog aufnehmen“ (A22). Nach dem Import
  übernimmt der Katalog die `.lumen` wie oben.

### XMP (Bewertung und Label)

- **Dateiname**: Lesen `<base>.xmp` (Lightroom, Bridge, Capture One; Endung
  ersetzt) bevorzugt, sonst `<name>.xmp` (darktable, angehängt). Schreiben nur
  `<base>.xmp` (O1 = b); eine darktable-Datei `<name>.xmp` wird nie geschrieben.
  **RAW+JPEG gleichen Basisnamens**: `<base>.xmp` gehört dem RAW (Lightroom
  behandelt das JPEG als Beiwerk); nur das RAW liest und schreibt sie, das JPEG
  liest höchstens sein eigenes `<name>.xmp` (`DSC_0001.JPG.xmp`) und schreibt nie
  XMP. Gibt es zum Basisnamen kein RAW, gehört `<base>.xmp` dem einzigen anderen
  Bild; bei mehreren Nicht-RAWs (JPG + TIF) niemandem (A45).
  Auf Karten-Volumes wird nie XMP geschrieben (A47).
  Fotos selbst (JPEG/TIFF/DNG) bekommen nie eingebettetes XMP.
- **Lockerung der N3-Regel** (O1 = b, Manuel 2026-12-05): N3 verbietet, je
  `DSC_0001.xmp` oder `DSC_0001.NEF.xmp` zu schreiben. Weil XMP ein offenes Format
  ist (ISO 16684-1, Adobe-XMP-Spezifikation, BSD-lizenziertes Toolkit
  veröffentlicht), schreibt Lumen ab N6 **genau zwei Felder** in `<base>.xmp`:
  `xmp:Rating` und `xmp:Label`. Alles andere bleibt: nie `<name>.xmp`
  (darktable), nie andere Felder oder Namensräume ändern (`crs:`, `darktable:`,
  `dc:` … bleiben byte-nah erhalten), nie Edits, nie in Fotos einbetten, nie auf
  Karten-Volumes (A47), nie bei unerwarteter Struktur (A20). Die N3-Spec gilt sonst
  unverändert; der Plan ergänzt dort einen Verweis auf diesen Abschnitt.
- **Einstellung** `import.xmp_write` = „Bewertungen in XMP schreiben“, **Standard
  an**. Umschaltbar über Menü „Bibliothek → Bewertungen in XMP schreiben“
  (Häkchen, `builtin.library.toggle_xmp_write`, Test-ID `settings-xmp-write`).
  Lesen geschieht immer, unabhängig von der Einstellung. Ausschalten verwirft
  offene `pending_writes('xmp')`; Einschalten schreibt nichts rückwirkend, erst die
  nächste Meta-Änderung eines Bildes erzeugt bzw. ändert dessen `<base>.xmp`
  (kein Massen-Schreiben über den ganzen Katalog, A74). Folge des Standards: neben
  jedem RAW, dessen Bewertung oder Label sich in Lumen ändert, entsteht eine
  `<base>.xmp`, falls sie fehlt.
- **Lesen** (Import Phase 2, Abgleich bei geänderter `xmp_mtime_ns`):
  - `xmp:Rating` (Attribut oder Element) 0..5 → `rating`; −1 → `flag='reject'`,
    `rating = 0`; andere Werte → ignorieren.
  - `xmp:Label` Text, ohne Groß/Klein und getrimmt: `Red|Rot` → red,
    `Yellow|Gelb` → yellow, `Green|Grün|Gruen` → green, `Blue|Blau` → blue,
    `Purple|Lila|Violett` → purple; leer → kein Label; unbekannt → ignorieren.
  - Beim Import gilt XMP nur, wenn der Katalog für dieses Feld noch den
    Standardwert hat. Später gilt „letzte Änderung gewinnt“: XMP-Werte werden
    übernommen, wenn die Datei-mtime (vom Betriebssystem nach UTC umgerechnet, in
    ms) größer ist als `meta_changed_at` + 2 000 ms (Toleranz für die 2-s-Auflösung
    und Ortszeit von FAT/exFAT); `xmp_mtime_ns` dient nur zur Erkennung „Datei hat
    sich geändert“ (Ansage nicht nötig, Kachel aktualisiert sich). Schreibt Lumen
    selbst, meldet es den Schreibvorgang vorher an und merkt die neue mtime, damit
    das eigene Schreiben nicht als Fremdänderung zählt (A61, A62).
  - `flag='pick'` hat kein XMP-Gegenstück und wird nie gelesen.
- **Schreiben** (bei `import.xmp_write = true`, Standard an, O1 = b): je Bild entprellt 2 s nach
  der letzten Meta-Änderung, als `pending_writes('xmp')`, ausgeführt vom Pool.
  - Datei fehlt → minimales Paket (`<?xpacket … ?>`, `x:xmpmeta`, `rdf:RDF`,
    ein `rdf:Description` mit `xmlns:xmp`, `xmp:Rating`, ggf. `xmp:Label`).
  - Datei vorhanden → Ereignisstrom 1:1 kopieren, am ersten `rdf:Description`
    `xmp:Rating`/`xmp:Label` ersetzen bzw. ergänzen (Attribut- oder Elementform
    beibehalten), Namensraum ergänzen falls nötig; alles andere (`crs:`,
    `darktable:`, `dc:` …) bleibt byte-nah erhalten.
  - Schreibt `xmp:Rating` = Sterne, bei `reject` **nicht** −1 (würde Sterne
    zerstören; Lightroom schreibt Pick/Reject ebenfalls nicht). Ausnahme: steht in
    der Datei schon −1 und ist das Bild in Lumen abgelehnt mit 0 Sternen, bleibt
    `xmp:Rating` unberührt (die Ablehnung aus Bridge/darktable geht nicht verloren);
    ist es in Lumen nicht mehr abgelehnt oder hat Sterne, werden die Sterne
    geschrieben (A62).
  - Label-Sprache: hat die Datei schon ein erkanntes Label, wird in derselben
    Schreibweise geschrieben (deutsch bleibt deutsch, englisch englisch); sonst
    nach Einstellung `import.xmp_label_names` = `"de"` (Standard: Rot, Gelb, Grün,
    Blau, Lila wie das deutsche Lightroom-Standardset) bzw. `"en"`. Label `None` →
    Attribut/Element entfernen (A62).
  - Nicht lesbar, kein XML, kein `rdf:Description` oder mehrere `x:xmpmeta` →
    nie schreiben, Zähler + Eintrag im Job-Protokoll (A20).
  - Atomar über `lumen_sidecar::atomic::write_atomic`; Ordner nicht beschreibbar →
    kein Ausweichordner (XMP gehört neben das Foto), nur Zähler. Liegengebliebene
    Temp-Dateien (`.<name>.xmp.<pid>.<n>.tmp`) räumt `store::cleanup_temp` beim
    Start mit auf (bisher nur `.lumen`-Namen, `store.rs:144-180`), nur in
    Katalog-Ordnern (A62).
- **Edits** stehen nie im XMP.

### Vorschaubild-Cache

- **Größen**: 400 px lange Kante (Raster, Liste, wie Web `THUMB_EDGE`), JPEG
  Qualität 85, ohne Metadaten, Orientierung angewandt; 1600 px (`THUMB_PREVIEW_EDGE`)
  nur als Datei. Die 1600er entsteht (A50): beim entwickelten Rendern (fällt dort
  ab); **bei Bedarf aus der eingebetteten Vorschau** (wie Desktop-Spec „400 und
  1600 aus dem eingebetteten JPEG“), sobald eine Kachel mehr als 480 Gerätepixel
  braucht (Kachel × dpr ≥ 480, z. B. 320 px × 1,5) oder die N7-Lupe sie anfordert;
  nicht beim Import (Ziel „Erstimport ≤ 3 min“). Ist die größte eingebettete
  Vorschau < 1600, wird sie ohne Hochskalieren gespeichert. Bis die 1600er da ist,
  zeigt die Kachel die 400er hochskaliert.
- **Quelle 400, unbearbeitet** (`kind='embedded'`):
  - RAW: kleinste eingebettete JPEG-Vorschau mit langer Kante ≥ 400
    (`embedded_preview(src, 400)`), dekodiert (`decode_preview_rgba8`, Orientierung),
    per Box-Filter auf 400 verkleinert, kodiert. Ist die größte Vorschau < 400 px,
    wird sie ohne Hochskalieren verwendet und ein `decoded`-Auftrag niedriger
    Priorität eingeplant. Gar keine Vorschau → `decoded` (voller Decode mit 1
    OpenMP-Thread, `box_downscale`, PV2-Standard über den Hintergrund-Renderer).
  - JPEG/PNG/TIFF: `image`-Crate dekodiert (`image =0.25.10` nutzt `zune-jpeg`,
    **ohne** skaliertes Dekodieren: voller Decode, dann Box-Verkleinerung),
    EXIF-Orientierung, verkleinern, kodieren. Gleiches gilt für eingebettete
    RAW-Vorschauen: bei CR2/CR3/RAF liefert LibRaw `unpack_thumb` nur die größte
    (oft volle Auflösung, 20–60 ms Decode); das ist in den Schätzungen unter
    „Leistung“ eingerechnet.
  - HE/HE★-NEF: eingebettete Vorschau über den eigenen TIFF-Leser (N2), Abzeichen
    nach Plugin-Spec-Anhang (Kompression in Liste und Info).
- **Quelle 400, bearbeitet** (`kind='developed'`): volles Crop auf die lange Kante
  eingepasst (N4-Regel „Export, Vorschau“), alle Stufen inklusive N5-Detail; aus
  dem Editor (Proxy) oder vom Hintergrund-Renderer, beide rendern bei 1600 px
  langer Kante und verkleinern auf der CPU auf 400 (A16). Beide Wege sind sich
  nahe, aber nicht pixelgleich (Editor rendert aus dem Proxy, z. B. 2560 px, der
  Hintergrund aus einer 1600er-Box-Verkleinerung; N5-Detail- und
  Entrauschen-Stufen sind auflösungsabhängig), Prüfung siehe Teststrategie (A54).
- **Schlüssel/Gültigkeit**: Eintrag gültig, wenn `src_sig` = aktuelle Quellsignatur
  (SHA-256 von Größe ‖ mtime_ns; nach fertigem Inhalts-Hash wird die Signatur
  auf den Inhalts-Hash umgestellt, vorhandene Einträge werden umgeschlüsselt,
  nicht neu erzeugt), `edit_hash` = aktueller `edits.edit_hash` (bzw. beide NULL)
  und `gen_version` = Konstante. Sonst veraltet: **der alte Eintrag bleibt
  angezeigt**, bis der neue fertig ist; bei abweichendem `edit_hash` mit
  Abzeichen `image-stale-{id}` „Vorschau veraltet“ (Web-Text, Web-Test-ID).
- **Editor-Rendern**: nach dem Verlassen eines bearbeiteten Bildes und nach 2 s ohne
  Edit-Änderung, wenn `edit_hash` ≠ Hash des gecachten Vorschaubilds. Der Editor
  rendert `Target::Thumb` (lange Kante min(1600, Proxy-Kante)) über seinen
  `Developer`, Readback in `logic()` wie Auto-Begradigen, JPEG-Kodierung auf
  `lumen-io`, Schreiben in den Cache. Nie während eines Ziehens oder solange der
  Drag-Proxy aktiv ist. Der Thumb-Render nutzt den Masken-Wirkungs-Pass **ohne**
  Eintrag in den N4-Cache (`MaskEffectCache::render_uncached`): die LRU mit zwei
  Einträgen (voll + Drag-Proxy) bleibt unangetastet, der nächste Editor-Frame zahlt
  keinen Masken-Pass (A51).
- **Hintergrund-Renderer** (`lumen_gpu::thumb::ThumbRenderer`, Thread
  `lumen-thumb-gpu`, eigener `Developer` über den neuen Konstruktor
  `Developer::new_lazy` auf dem **gemeinsamen** eframe-Gerät (A42): nur
  `Variant::UBER`, weitere Varianten erst bei Bedarf und auf demselben Thread, kein
  zusätzlicher `lumen-pipelines`-Thread (heute startet `Developer::new` ihn immer,
  `pipeline.rs:539`, `:720`; A52). Warteschlange `developed`/`decoded`-Aufträge,
  Vorrang sichtbare Bilder. Je Auftrag `RawSource` → voller Decode mit
  `TaskCx::max_threads = 1` → `box_downscale` auf 1600 → Upload → Render über
  `GpuScheduler::submit_background`, **ein Submit je Pass** (Masken-Pass,
  N5-Entrauschen je Stufe, Develop, Verkleinern), jeder vorhergesagt aus gemessenen
  ns/px gegen das Budget ≤ 4 ms. Nur wenn ein einzelner Pass bei 1600 vorhergesagt
  über dem Budget liegt, sinkt die Zielkante in Stufen 1280 → 1024 → 800 (dann
  entfällt die 1600er-Datei, und das Vorschaubild weicht bei Schärfen/Entrauschen
  etwas mehr vom Editor ab, A52) → Readback → CPU-Verkleinerung → JPEG.
  Pausiert, solange der Editor ein Bild dekodiert (Vordergrund-Decode hat Vorrang,
  OpenMP-Gate der Plugin-Spec).
- **Räumung**: 400er bleiben (≈ 30 KB je Bild, 10k ≈ 300 MB). 1600er-Dateien
  über `last_used_at` (LRU), sobald Summe > `thumbs_1600_max_mb`. Bilder, die
  aus dem Katalog entfernt werden, verlieren ihre Einträge sofort.
  Menü „Bibliothek → Vorschaubilder neu erzeugen“ (`builtin.library.rebuild_thumbs`)
  für die aktuelle Auswahl bzw., ohne Auswahl, die aktuelle Quelle.
- **Anzeige**: Textur-LRU in Kachelgröße × Pixeldichte (Kachel 200 logische
  px bei dpr 1,25 → 250 px), begrenzt über **Bytes** statt Anzahl: Budget 192 MiB,
  mindestens 3 × sichtbare Kacheln (sichtbar ± die vorausgeholten Bildschirme;
  140-px-Kacheln auf 4K ≈ 300 sichtbar, also ≥ 900 Einträge à ~60 KB). Reicht das
  Budget nicht für 3 × sichtbar, wird es bis 384 MiB angehoben (A50).
  `lumen-thumb-io` liest den BLOB (bzw. die 1600er-Datei, wenn Kachel × dpr ≥ 480),
  dekodiert, verkleinert (Box) und schickt RGBA8; `logic()` lädt die wartenden
  Texturen der sichtbaren Kacheln zuerst und alle hoch, Vorlauf höchstens bis 8
  Uploads je Frame (A31, geändert 2026-12-10). Springt das Raster (Scroll-Anforderung:
  Taste, Sprung, Scroll-Anker), fordert `logic()` die Vorschaubilder des Ziels schon in
  dem Frame an, in dem `ui()` es zum ersten Mal zeichnet — die sichtbaren Kacheln des
  Ziels werden aus der letzten Geometrie mit der Zeilenrechnung von `show_rows`
  vorausberechnet (A31, geändert 2026-12-11).
  Fehlt ein Eintrag: Platzhalter `image-thumb-placeholder-{id}` mit Formatkürzel
  `RAW|JPG|PNG|TIFF|BILD` (Web `ImageThumb.tsx:4-11`), sonst `image-thumb-{id}`.

### Bibliothek: Aufbau

```
┌ Menü: Datei · Bearbeiten · Ansicht · Bibliothek · Hilfe ────────────────────────────┐
│ [Bibliothek] [Editor]                                    (view-library/view-editor) │
├────────────────────┬─────────────────────────────────────────────────────────────────┤
│ Quellen            │ ▸ Banner (Karte erkannt / Watcher-Grenze / Fehler)              │
│  ● Alle Fotos 10 412│ Filterleiste: Bewertung [Alle ▾] · Label ●●●●● [Ohne Label] ·   │
│  ○ Letzter Import 612│   Markierung [Alle ▾] · Sortierung [Neueste zuerst ▾] ·         │
│  ○ Fehlende Dateien 3│   [Filter zurücksetzen] · Ansicht [Raster|Liste] · Größe ──●── │
│ Ordner             │ Stapelleiste (nur mit Auswahl): Auswahl (12) bewerten           │
│  ▾ Fotos     10 300│   ☆☆☆☆☆ ✖ · ⚑ ✖ ○ · Farblabel ▾ · Auswahl aufheben              │
│     ▸ 2026     9 800│ ┌──────┐┌──────┐┌──────┐┌──────┐┌──────┐                        │
│  ▸ Archiv (offline) │ │ Bild ││ Bild ││ Bild ││ Bild ││ Bild │  Kachel: Checkbox o.l., │
│ Karte (E:)         │ │☐   ⚑ ││      ││      ││      ││      │  ⚑ o.r., Name, Sterne,  │
│                    │ │name… ││      ││      ││      ││      │  Markierung, Label,     │
│ [Ordner hinzufügen…]│ │★★★☆☆ ││      ││      ││      ││      │  Aktionen, Labelbalken  │
│ [Von Karte import…]│ └──────┘└──────┘└──────┘└──────┘└──────┘                        │
├────────────────────┴─────────────────────────────────────────────────────────────────┤
│ Jobleiste: Import „Fotos“ 312/1 000 ▓▓▓░░ [Abbrechen] · Vorschaubilder 40 % · Hashes … │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

- **Hauptansicht** `view.rs`: `View::Library | View::Editor`. Umschalter oben
  (`view-library` „Bibliothek“, `view-editor` „Editor“, Rolle Tab, aria-selected);
  `view-editor` ist ohne geöffnetes Bild aus. Der Editor bleibt geladen, wenn man
  zur Bibliothek wechselt (Sitzung bleibt, Autosave flusht beim Wechsel).
- **Überschrift** `library-heading` „Bibliothek“ (Fokusziel wie im Web), daneben
  Zähler „10 412 Bilder“ bzw. gefiltert „37 von 10 412“ und wie im Web der Knopf
  `library-shortcuts-open` „Tastenkürzel“ (`pages/Library.tsx:394-407`), der die
  Tastenhilfe mit den Bibliotheks-Zeilen öffnet (`builtin.help.shortcuts`).
- **Quellenleiste** links (240 px, einklappbar über `library-sources-toggle`),
  `library-sources`: `source-all` „Alle Fotos“, `source-last-import` „Letzter
  Import“ (nur wenn ein Import existiert), `source-missing` „Fehlende Dateien“
  (nur wenn n > 0), Überschrift „Ordner“ mit Baum `source-folder-{id}` (Zähler
  inkl. Unterordner, aufklappbar, offline grau „(offline)“), Karten `source-card-{n}`.
  Ein Ordner zeigt seine Bilder **inklusive Unterordner** (A32). Je Ordner ein
  Menü-Knopf `folder-menu-{id}` mit „Neu einlesen“ (`folder-rescan-{id}`), „Im
  Dateimanager zeigen“ (`folder-reveal-{id}`, `xdg-open` bzw. `explorer`), „Aus
  Katalog entfernen …“ (`folder-remove-{id}`, nur Wurzeln; Bestätigung
  „Ordner „Fotos“ mit 10 300 Bildern aus dem Katalog entfernen? Dateien und
  Bearbeitungsdateien bleiben auf der Platte. Bewertungen gehen verloren, wenn
  sie nicht in XMP stehen.“ mit `folder-remove-confirm-{id}` /
  `folder-remove-cancel-{id}`).
- Unten in der Leiste `import-folder-open` „Ordner hinzufügen …“ und
  `card-import-open` „Von Karte importieren …“ (aus ohne Karte; nur dieser Knopf
  trägt die ID, der Banner-Knopf heißt `card-detected-import`, Plan-Ruling 14).
- **Jobleiste** unten `job-bar` (nur sichtbar mit laufenden Jobs): je Job
  `job-{id}` mit Text und Fortschritt (Rolle ProgressBar, Wert/Max), Knopf
  `job-cancel-{id}` „Abbrechen“. Vorschaubilder und Hashes als zusammengefasste
  Dauerjobs ohne Abbrechen-Knopf, mit Pause bei Interaktion.

### Filterleiste

Exakt Web `FilterBar.tsx` (Texte, Reihenfolge, Test-IDs), Logik aus
`lumen_core::library::filter`:
- `library-filter-bar` erscheint nur, wenn geladen und (Bilder vorhanden oder ein
  Filter aktiv) (`Library.tsx:384-385`).
- `filter-min-rating` Auswahl: „Alle“, „ab 1 Stern“, „ab 2 Sternen“, „ab 3
  Sternen“, „ab 4 Sternen“, „5 Sterne“ (Mindestbewertung).
- `filter-label-{red|yellow|green|blue|purple}` Umschalter (aria-pressed),
  `filter-label-none` „Ohne Label“; Reihenfolge `COLOR_LABEL_FILTER_ORDER`, beim
  Umschalten normalisiert.
- `filter-flag`: „Alle“ / „Ausgewählt“ / „Ohne Markierung“ / „Abgelehnt“.
- `filter-sort`: „Neueste zuerst“ / „Älteste zuerst“ / „Beste Bewertung“ /
  „Dateiname A–Z“.
- `filter-reset` „Filter zurücksetzen“ nur bei `is_active()`; setzt Filter zurück,
  **behält die Sortierung**.
- Ansicht `library-view-grid` / `library-view-list` (aria-pressed, Gruppe
  „Ansicht“), Desktop-neu: `library-tile-size` Regler „Kachelgröße“ 140..320 px
  (nur Raster, A33).
- Jede Änderung → neue Abfrage mit neuer Generation, Sticky-Menge geleert,
  `settings.toml` entprellt geschrieben (`filter_to_pairs`).

### Abfrage-Semantik (SQL, gleich der Web-API)

- **Quelle**: Alle; Letzter Import (`import_id = (SELECT max(id) FROM imports
  WHERE added > 0)`); Fehlende (`missing = 1`); Ordner (Teilbaum über
  `folder_id IN (SELECT id FROM folders WHERE volume_id = ? AND (rel_path = ?p OR
  (rel_path >= ?p || '/' AND rel_path < ?p || '0')))`: Bereichsvergleich, binär,
  also Groß/Klein-genau und ohne `LIKE`-Escaping; `'0'` ist das Zeichen nach `'/'`.
  Sonderfall Volume-Wurzel (`rel_path = ''`): alle Ordner des Volumes,
  `volume_id = ?` allein (A41).
- **minRating** nur wenn > 0: `rating >= ?`.
- **colorLabel**: Farben per `IN (…)`, `none` per `IS NULL`, beides mit `OR`
  verknüpft (`[red, none]` → rot ODER ohne Label).
- **flag** ≠ Alle: `flag = ?`.
- Filter untereinander `AND`. Fehlende und Offline-Bilder sind in jeder Quelle
  enthalten (mit Abzeichen).
- **Sortierung**, immer mit `id ASC` als letztem Tiebreak (Web `images.py:460`):
  | `ImageSort` | ORDER BY |
  |---|---|
  | `CreatedDesc` | `sort_time DESC, id` |
  | `CreatedAsc` | `sort_time ASC, id` |
  | `RatingDesc` | `rating DESC, sort_time DESC, id` |
  | `NameAsc` | `name_key ASC, id` (A49) |
  „Created“ ist auf dem Desktop das **Aufnahmedatum** (`sort_time`), nicht der
  Importzeitpunkt (A8).
- **Sticky**: IDs, die der Nutzer seit der letzten Filter-/Quellen-/Sortier-
  Änderung selbst geändert hat, bleiben in jeder Neuabfrage an ihrer bisherigen
  Stelle enthalten, auch wenn sie nicht mehr passen (Web: „bleiben bis zum nächsten
  Laden“, `Library.tsx:176-180`; auf dem Desktop lösen auch Import/Watcher
  Neuabfragen aus, deshalb explizit, A34). Umsetzung: Abfrage ohne Sticky, dann
  Sticky-IDs an ihrer alten Position einsortieren (reine Funktion in
  `lumen_core::library::query::merge_sticky`).
- **Ergebnis**: `Vec<ImageId>` + Gesamtzahl über den gefilterten Satz + Gesamtzahl
  der Quelle. Referenz-Implementierung `lumen_core::library::query::{matches,
  compare}` (rein, ohne SQL); ein Test vergleicht SQL und Referenz auf
  erzeugten Daten (Abschnitt Tests).

### Raster

Wie Web `LibraryGrid.tsx`, mit egui-Mitteln:
- Container `image-grid` (AccessKit Rolle List, Name „Bilder“). Spalten =
  `floor((Breite + Abstand) / (tile_size + Abstand))`, mindestens 1; Abstand 12 px;
  Kachelhöhe = Bildfläche (4:3 zu `tile_size`) + 64 px Steuerzeilen.
- `ScrollArea::vertical().show_rows(row_h, rows)`; Zeilendaten für sichtbare
  Zeilen ± 2 Bildschirmhöhen werden vorausgeholt (Seiten zu 256 IDs).
- **Kachel** `image-tile-{id}` (Rolle Group, Name = `image_aria_label`
  „Datei, n Sterne, Label X, Ausgewählt|Abgelehnt“, „Keine Sterne“ bei 0,
  „1 Stern“; Zustand selected, wenn ausgewählt):
  - Passepartout 4:3, Bild unbeschnitten eingepasst; abgelehnt: Deckkraft 35 % +
    Graustufen (im Shader-freien Weg: Textur einmal als Graustufen-Variante
    erzeugen); fehlend: Deckkraft 35 %, Abzeichen „Fehlt“.
  - Checkbox `image-select-{id}` oben links, Name „„name“ auswählen“.
  - ⚑ oben rechts bei `pick`.
  - Labelbalken `tile-{id}-label-bar` am unteren Bildrand in Labelfarbe.
  - Dateiname gekürzt (Tooltip voller Name), darunter `StarRating`
    (`tile-{id}-star-1..5`), `FlagButtons` (`tile-{id}-pick`, `tile-{id}-reject`),
    `ColorLabelPicker` (`tile-{id}-label`, Menü `tile-{id}-label-menu`).
  - Aktionen kompakt: `image-edit-{id}` „Bearbeiten“, `image-delete-{id}`
    „Entfernen“ (O2 = a, nur aus dem Katalog). `image-loupe-{id}` erst mit N7.
  - Abzeichen: `image-stale-{id}`, `image-missing-{id}`, `image-offline-{id}`,
    `image-sidecar-{id}`, `image-error-{id}`, `image-meta-pending-{id}`
    („Metadaten folgen“, Plugin-Spec §10).
- **Roving Fokus**: Nur die aktive Kachel ist per Tab erreichbar; ihre
  Steuerelemente sind nur auf der aktiven Kachel in der Tab-Reihenfolge
  (`tabbable = active`). Aktiv wird eine Kachel bei Fokus oder Klick. Verschwindet
  die aktive Kachel (entfernt, weggefiltert), wird Index 0 aktiv
  (`LibraryGrid.tsx:66-69`).
  **egui-Umsetzung** (A64): Standard-`Button`/`Checkbox` sind in egui immer in der
  Tab-Reihenfolge; die Steuerelemente der Kacheln sind deshalb eigene kleine
  Widgets, die nur auf der aktiven Kachel `Sense::FOCUSABLE` tragen (sonst
  `Sense::CLICK`). Die eingebaute Pfeiltasten-Fokusnavigation von egui wird für die
  fokussierte Kachel/Zeile per `Memory::set_focus_lock_filter` (Pfeile, Pos1, Ende,
  Tab bleibt frei) gesperrt; die Navigation macht allein `next_grid_index`.
- **Tasten auf der Kachel** (nur wenn die Kachel selbst fokussiert ist, nicht ein
  Knopf darin; Alt/Strg/Meta → ignoriert):
  Pfeile/Pos1/Ende → `next_grid_index(current, key, count, cols)` (Links/Rechts ±1
  ohne Umbruch, Hoch/Runter ±cols nur wenn das Ziel existiert, Pos1 → 0, Ende →
  count−1); **Ziel außerhalb des sichtbaren Bereichs** → erst `scroll_to_rect`,
  Fokus im nächsten Frame (Kachel existiert erst dann). Leertaste → Auswahl
  umschalten. Alles andere → Bibliotheks-Tastenbefehle (Abschnitt Tastatur).
- **Scroll-Anker bei Neuabfrage** (A60): Kommt eine neue ID-Liste (Import,
  Watcher, Metadaten mit geänderter `sort_time`), bleibt das Ankerbild an derselben
  Bildschirmposition: Anker = aktive Kachel, wenn sie sichtbar ist, sonst die erste
  sichtbare Kachel; die Scroll-Position wird um den Zeilenversatz des Ankers
  korrigiert. Fällt der Anker heraus, gilt die nächste noch vorhandene Kachel der
  alten Liste. Während der Nutzer scrollt (Scroll-Eingabe in den letzten 300 ms),
  werden Neuabfragen aus Import/Watcher zurückgehalten (höchstens 2 s).
- Doppelklick auf die Bildfläche → Editor (A21).
- Klick auf die Bildfläche: aktiv + fokussiert, Auswahl unverändert (Web).
  Strg+Klick schaltet die Auswahl dieses Bildes um, Umschalt+Klick wählt den
  Bereich von der aktiven Kachel bis zu diesem Bild (ersetzt die Auswahl); beide
  machen die Kachel aktiv (O3 = b).

### Liste

Wie Web `LibraryList.tsx`:
- `image-list`, Zeile `image-row-{id}` (Rolle Group, fokussierbar, Roving Fokus),
  Zeilenhöhe 64 px, virtualisiert wie das Raster.
- Inhalt: Checkbox `image-select-{id}`, Vorschaubild 48 px (beschnitten gefüllt),
  Dateiname, darunter Größe (`format_size`: B/KB/MB/GB zur Basis 1024, eine
  Nachkommastelle unter 10, „—“ ohne Wert) und Format; Desktop-neu: Aufnahmedatum
  („04.12.2026 14:31“), Kamera, Objektiv, ISO/Blende/Zeit, Kompression (A35);
  Meta-Steuerung mit Präfix `row-{id}`; Abzeichen wie im Raster, darunter
  `image-stale-{id}` „Vorschau veraltet“ (Web `LibraryList.tsx:135`); Aktionen voll:
  `image-edit-{id}` „Im Editor öffnen“, `image-delete-{id}`.
- Tasten: nur Hoch/Runter/Pos1/Ende bewegen (`next_grid_index` mit cols = 1),
  Leertaste Auswahl, sonst Bibliotheks-Tasten. Steuerelemente bleiben immer in der
  Tab-Reihenfolge (anders als im Raster, wie Web).

### Meta-Steuerung

Exakt Web `MetaControls.tsx`:
- **StarRating**: `{prefix}-star-{1..5}`, Name „n Sterne“ („1 Stern“),
  pressed nur bei value == n; Klick auf den aktuellen Stern setzt 0; gemischter
  Stapelwert (`None`) → nichts gedrückt, Klick setzt immer. `showClear` →
  `{prefix}-star-0` „Keine Sterne“ (Stapelleiste).
- **ColorLabelPicker**: Auslöser `{prefix}-label`, Name „Farblabel: Rot“ /
  „Farblabel: keins“, expanded; Menü `{prefix}-label-menu` mit
  `{prefix}-label-{color}` (Rot, Gelb, Grün, Blau, Lila) und `{prefix}-label-none`
  „Keins“. Wahl schließt das Menü und gibt den Fokus an den Auslöser zurück; Esc
  schließt (verbraucht die Taste), Klick außerhalb schließt. Offenes Menü setzt
  `popup_open` im `KeyContext` (sperrt Einzeltasten).
- **FlagButtons**: `{prefix}-pick` „Ausgewählt“ / `{prefix}-reject` „Abgelehnt“;
  Klick auf die aktive Markierung setzt `none`; `showNone` →
  `{prefix}-unflag` „Markierung entfernen“.
- Glyphen ★ ☆ ⚑ ✖: N3 bettet Noto Sans Symbols und Noto Sans Symbols 2 schon ein
  (`desktop/app/lumen/src/fonts.rs:1-25`, N3-Ledger); ⚑ kommt aus Noto Sans
  Symbols. Keine neue Schrift (A36 entfällt); der vorhandene Glyphen-Test prüft ⚑
  schon und wird um ⚐ ergänzt, falls N6 es nutzt.

### Meta ändern (optimistisch)

- Eingabe (Klick, Taste, Stapelleiste) → `ImageMeta::apply(patch)` sofort im
  Zeilen-Cache, Ansage über `announce_patch(patch, count)` in `library-announce`
  (Stapel mit Präfix „n Bilder: “), ID in die Sticky-Menge.
- `Catalog::set_meta(ids, patch, req)` → Writer: eine Transaktion für alle IDs
  (Statements zu je 500 Parametern), setzt `meta_changed_at`. Alles oder nichts.
- Je Bild und Feld gilt nur die neueste Eingabe (Web `metaSync.ts:75-113`): der
  Zeilen-Cache führt je (Bild, Feld) die Sequenznummer der letzten Eingabe; eine
  Bestätigung übernimmt nur Felder ohne neuere Eingabe; ein Fehler rollt nur die
  Felder des gescheiterten Patches auf den letzten bestätigten Stand zurück. Eine
  frisch geladene Seite überschreibt keine noch ausstehenden Werte (`reconcile`,
  `:148-161`).
- Fehler (SQLite-Fehler, Platte voll): `library-error` (Rolle Alert) „Änderung
  nicht gespeichert: <Grund>“ plus Ansage; kein `library-retry` (nur bei
  Ladefehlern, wie Web).
- Danach, wenn `xmp_write`: XMP-Auftrag (entprellt 2 s).

### Auswahl und Stapelleiste

- Auswahl = Menge von `ImageId` (`lumen_core::library::selection`), Umschalten per
  Checkbox oder Leertaste. Nach jeder Neuabfrage auf die sichtbare ID-Liste
  beschnitten (`Library.tsx:131-135`; Sticky-IDs zählen als sichtbar).
  **Erweiterungen über die Web-Parität hinaus** (O3 = b, Manuel 2026-12-05), alle
  als reine Funktionen in `lumen_core::library::selection`:
  - Strg+A → alle sichtbaren Bilder der aktuellen Abfrage (inkl. Sticky-IDs).
  - Umschalt+Klick → Bereich vom Bereichsanker (zuletzt aktiv gesetzte Kachel)
    bis zum geklickten Bild in Abfrage-Reihenfolge; ersetzt die Auswahl.
  - Umschalt+Pfeil/Pos1/Ende → Fokus bewegt sich wie `next_grid_index`, die
    Auswahl wird auf den Bereich Anker…neues Ziel gesetzt.
  - Strg+Klick → Auswahl dieses Bildes umschalten (wie Checkbox).
  - Esc → schließt zuerst offenes Menü/Popup, sonst hebt es die Auswahl auf.
  Meta-Tasten (`0–5`, `6–9`, `P/X/U`) wirken weiter auf das **fokussierte** Bild
  (Web), nur die Stapelleiste wirkt auf die Auswahl. Ansage nach Bereichs- und
  Alles-Auswahl: „n Bilder ausgewählt“.
- **Stapelleiste** (nur mit Auswahl ≥ 1): Gruppe `batch-meta` „Auswahl (n)
  bewerten“ mit `batch-star-1..5`, `batch-star-0`, `batch-pick`, `batch-reject`,
  `batch-unflag`, `batch-label` („Farblabel für Auswahl“, Menü wie oben),
  `batch-clear-selection` „Auswahl aufheben“. Gemischte Werte zeigen nichts
  gedrückt. `batch-apply-open` und `compare-open` kommen mit N7.
- `selection-changed` auf dem EventBus, 100 ms entprellt (Plugin-Spec §11).

### Entfernen

Nach O2 = a (Manuel 2026-12-05): `image-delete-{id}` „Entfernen“ (Name „„name“ aus dem
Katalog entfernen“; Web: „Löschen“ bzw. „„name“ löschen“, `ImageActions.tsx:37-89`)
→ zweistufig wie Web: `image-delete-confirm-{id}` „Aus Katalog entfernen?“ (Web:
„Endgültig löschen?“, Autofokus) / `image-delete-cancel-{id}` „Abbrechen“. Die
Test-IDs bleiben die Web-IDs, nur die Texte sagen, was wirklich passiert (A55). Entfernt Zeile, Bearbeitung und Cache-Einträge aus
dem Katalog; **Datei, `.lumen` und `.xmp` bleiben** auf der Platte. Ein erneuter
Import bringt das Bild mit Bearbeitung (aus `.lumen`) zurück. Fokus danach wie
Web (`Library.tsx:279-293`, Abbrechen `:299-302`): Entfernen-Knopf des nächsten,
sonst des vorigen Bildes,
sonst `library-heading`. Stapel: Menü „Bibliothek → Auswahl aus Katalog
entfernen …“ (`builtin.library.remove_selected`, Bestätigungsdialog mit Anzahl).
„In den Papierkorb verschieben“ (Datei + `.lumen`) ist **nicht** Teil von N6; es
kommt als eigener kleiner Schritt nach N7, weil es die erste Funktion wäre, die
Originale anfasst.

### Leer-, Lade- und Fehlerzustände

- `library-loading` „Lädt …“ bis zur ersten Antwort.
- Katalog leer: `library-empty` „Noch keine Bilder im Katalog.“ mit
  `library-empty-add-folder` „Ordner hinzufügen …“ und, mit Karte,
  `library-empty-card` „Von Karte importieren …“ (Webtext „Noch keine Bilder
  hochgeladen.“ angepasst, A37).
- Filter aktiv, 0 Treffer: `library-filter-empty` „Keine Bilder passen zu diesem
  Filter.“ + `library-filter-empty-reset` (behält Sortierung).
- Quelle leer ohne Filter (z. B. leerer Ordner): „In diesem Ordner sind keine
  Bilder.“ (`library-source-empty`).
- Ladefehler (Lese-Verbindung): `library-error` + `library-retry` „Erneut
  versuchen“.
- `import-hidden-notice` „n importierte Bilder sind durch den Filter
  ausgeblendet.“, Einzahl „1 importiertes Bild ist durch den Filter
  ausgeblendet.“ (Web `upload-hidden-notice`, `Library.tsx:265-266`, A37), nach
  Importende, wenn hinzugefügte Bilder nicht zum Filter passen.

### Bibliothek ↔ Editor

- Öffnen: Taste `E` oder `Enter` auf Kachel/Zeile, Doppelklick, `image-edit-{id}`
  → `builtin.library.open_editor` → Pfad aus dem Katalog → `open_with` (N3) →
  `View::Editor`. Offline/fehlt → Banner in der Bibliothek, kein Wechsel.
- **Blättern im Editor** (←/→, `builtin.nav.prev/next`) folgt der aktuellen
  Ergebnisliste der Bibliothek (Quelle, Filter, Sortierung, Sticky), nicht mehr dem
  Ordner (die N3-Ordnerliste `FolderList`, `folder.rs:108`, nur noch für lose
  Dateien). Am Ende: kein Umbruch (N3-Regel). Fehlende und Offline-Bilder werden
  beim Blättern übersprungen; die Ansage nennt es („2 nicht verfügbare Bilder
  übersprungen.“); gibt es in der Richtung kein öffnbares Bild mehr, bleibt das
  aktuelle stehen wie am Listenende (A65).
- Zurück: Taste `G` (Einzeltaste, Lightroom „Raster“), `view-library`, Menü
  „Ansicht → Bibliothek“ (`builtin.view.library`). Die aktive Kachel wird das
  zuletzt im Editor gezeigte Bild und bekommt den Fokus (sichtbar gescrollt).
- Editor-Änderungen erscheinen in der Bibliothek: `EditChanged(ImageRef)` (bei
  losen Dateien `id = None`, dann ohne Wirkung in der Bibliothek) → Zeile neu
  laden, `image-stale-{id}` bis das neue Vorschaubild da ist.
- `AppEvent::ImageOpened` trägt künftig `ImageRef { id: Option<ImageId>, path }`
  (A38).

## Tastenbelegung

Eine Tabelle für alles: `lumen_core::editor::keys::BINDINGS` bekommt ein Feld
`scope: Scope { Global, Editor, Library }`; `editor_key_action` wird zu
`key_action(e, ctx)` mit `KeyContext.view`, der Hilfedialog zeigt je Ansicht die
passenden Zeilen (A39). Bibliotheks-Befehle liefern Befehls-IDs (Plugin-Spec
„`library_keys` liefert Befehls-IDs“); `library_key_action` bleibt als
vektorgeprüfte Zuordnung darunter.

| Taste | Bibliothek (N6) | Befehls-ID | Bedingung |
|---|---|---|---|
| Pfeile, Pos1, Ende | Raster-/Listen-Navigation | – (Widget) | Kachel/Zeile fokussiert |
| Leertaste | Auswahl umschalten | `builtin.library.toggle_select` | Kachel/Zeile fokussiert |
| `0`–`5` | Bewertung setzen (kein Umschalten) | `builtin.library.rate_0` … `rate_5` | Einzeltaste, fokussiertes Bild |
| `6` `7` `8` `9` | Label Rot/Gelb/Grün/Blau setzen (Lila ohne Taste) | `builtin.library.label_red` … | Einzeltaste |
| `P` `X` `U` | Ausgewählt / Abgelehnt / Markierung entfernen setzen | `builtin.library.flag_pick` … | Einzeltaste |
| `E`, `Enter` | Im Editor öffnen | `builtin.library.open_editor` | Einzeltaste; `Enter` läuft wie im Web durch dieselbe Sperre (`onImageKey`, A56) |
| `?`, F1 | Tastenhilfe (Bibliothek) | `builtin.help.shortcuts` | `?` Einzeltaste |
| Strg+Umschalt+I | Ordner hinzufügen | `builtin.import.add_folder` | außer Texteingabe/Dialog |
| Strg+Umschalt+K | Von Karte importieren | `builtin.import.card` | Karte erkannt |
| F5 | aktuelle Quelle neu einlesen | `builtin.library.rescan` | Bibliothek |
| Esc | Menü/Popup schließen, sonst Auswahl aufheben (O3 = b) | `builtin.escape` | – |
| – (Knopf) | Tastenhilfe | `builtin.help.shortcuts` | `library-shortcuts-open` |
| Strg+A | alle sichtbaren auswählen (O3 = b) | `builtin.library.select_all` | Bibliothek, außer Texteingabe |
| Umschalt+Pfeile/Pos1/Ende | Fokus bewegen und Bereich auswählen (O3 = b) | – (Widget, `selection::range`) | Kachel/Zeile fokussiert |
| Umschalt+Klick / Strg+Klick | Bereich auswählen / Auswahl umschalten (O3 = b) | – (Maus) | Bildfläche |
| `G` (Editor) | zur Bibliothek | `builtin.view.library` | Einzeltaste |

- Meta-Tasten wirken auf das **fokussierte Bild**, nicht auf die Auswahl (Web
  `onImageKey`, `Library.tsx:335-359`).
- **Sperren** (`lumen_core::library::shortcut_gate`, Port von `isShortcutBlocked`):
  Einzeltasten aus bei `single_key_shortcuts = false` (WCAG 2.1.4, N3-Einstellung),
  bei fokussierter Texteingabe (Checkbox, Knopf, Regler zählen nicht) und bei
  offenem Popup/Menü/Dialog.
- `0` bedeutet in der Bibliothek „Bewertung 0“, im Editor „alles zurücksetzen“;
  über den Scope eindeutig. `C`, `Z` und das Lupen-`Enter` belegt N7. `P` ist im
  Editor für „N7 Presets“ reserviert und in der Bibliothek „Ausgewählt“; der
  Konflikttest wertet Reservierungen je Scope.
- Dafür nötig: `EdKey` bekommt G/X/U/I/K/A/1–9/F5/Enter/Space, `CommandContext`
  bekommt `Library` (`commands.rs:31-36`).
- Belegungskonflikte prüft der vorhandene Keymap-Konflikttest über beide Scopes.

## Barrierefreiheit und Test-IDs

- **Test-IDs = Web-`data-testid`** als AccessKit-`author_id` (`ui/ids.rs`),
  `tests/ui_ids.rs` um alle Bibliotheks-IDs erweitert (Vollständigkeit gegen die
  Liste in `ids.rs`, Web-IDs zusätzlich gegen eine eingecheckte Liste aus
  `frontend/src/library` + `pages/Library.tsx`, erzeugt per Skript
  `desktop/scripts/web-testids.sh`, damit Drift auffällt).
- Übernommen aus dem Web: `library-heading`, `library-filter-bar`,
  `filter-min-rating`, `filter-label-*`, `filter-label-none`, `filter-flag`,
  `filter-sort`, `filter-reset`, `library-view-grid`, `library-view-list`,
  `library-shortcuts-open`,
  `image-grid`, `image-tile-{id}`, `tile-{id}-label-bar`, `tile-{id}-*`,
  `image-list`, `image-row-{id}`, `row-{id}-*`, `image-select-{id}`,
  `image-edit-{id}`, `image-delete-{id}`, `image-delete-confirm-{id}`,
  `image-delete-cancel-{id}`, `image-thumb-{id}`, `image-thumb-placeholder-{id}`,
  `image-stale-{id}`, `batch-meta`, `batch-star-*`, `batch-pick`,
  `batch-reject`, `batch-unflag`, `batch-label`, `batch-clear-selection`,
  `library-announce`, `library-loading`, `library-error`, `library-retry`,
  `library-filter-empty`, `library-filter-empty-reset`.
- Desktop-neu (Präfixe frei von Web-Kollisionen): `view-library`, `view-editor`,
  `library-sources`, `library-sources-toggle`, `source-all`, `source-last-import`,
  `source-missing`, `source-folder-{id}`, `source-folder-{id}-toggle`, `source-card-{n}`,
  `folder-menu-{id}`,
  `folder-rescan-{id}`, `folder-reveal-{id}`, `folder-remove-{id}`,
  `folder-remove-confirm-{id}`, `folder-remove-cancel-{id}`, `import-folder-open`,
  `card-detected`, `card-detected-import`, `card-import-open` (nur Quellenleiste),
  `card-dismiss`, `card-import-dialog`,
  `card-scan-progress`, `card-group-{datum}`, `card-group-all`, `card-target`,
  `card-import-start`, `card-import-cancel`, `import-result`, `import-result-close`,
  `import-card-hint`, `import-card-hint-link`, `import-card-hint-copy`,
  `remove-selected-dialog`, `remove-selected-confirm`, `remove-selected-cancel`,
  `editor-menu-bibliothek` (Task 15), `import-hidden-notice`,
  `job-bar`, `job-{id}`, `job-cancel-{id}`, `library-tile-size`, `library-empty`,
  `library-empty-add-folder`, `library-empty-card`, `library-source-empty`,
  `image-missing-{id}`, `image-offline-{id}`, `image-sidecar-{id}`,
  `image-error-{id}`, `image-meta-pending-{id}`, `watch-limit`, `catalog-locked`,
  `catalog-newer`, `catalog-corrupt`, `catalog-add-folder-banner`,
  `catalog-add-folder`, `settings-xmp-write` (Menü-Häkchen, O1 = b).
- **`library-announce`**: unsichtbare Live-Region (polite, atomar), genau einmal;
  Ansagen: Meta-Änderungen (`announce_patch`), Import-Ende, Kamera-Import-Ende,
  „1 verschobenes Bild wiedergefunden.“, Fehler. Positionsansage bei
  Fokuswechsel per Tastatur: „Bild 312 von 10 412“ (nur wenn der Fokus durch
  Navigation über eine Zeile hinaus springt oder Pos1/Ende, nicht bei jedem Schritt;
  der Kachelname trägt den Rest, A40).
- Nur sichtbare Kacheln stehen im AccessKit-Baum; das Raster meldet
  `row_count`/`column_count` über die AccessKit-Eigenschaften der Liste, soweit
  egui 0.37 sie durchreicht (Quellen prüfen; sonst nur die Positionsansage).
- Kontrast: Abzeichen-Texte ≥ 4,5:1 auf Kachelhintergrund; Labelbalken nie die
  einzige Information (Name der Kachel nennt das Label).
- Kittest-Harness immer mit `lumen::setup_context` (Schriften).

## Fehlerbehandlung

| Fall | Erkennung | Verhalten |
|---|---|---|
| Katalog gesperrt | `try_lock` scheitert | Seite `catalog-locked`, Beenden |
| Katalog neuer | `user_version` > bekannt | Seite `catalog-newer`, nichts schreiben |
| Katalog fremd | `application_id` ≠ LUMN und ≠ 0 | Seite „Die Datei ist kein Lumen-Katalog.“ |
| Katalog beschädigt | `quick_check` nach unsauberem Ende, `SQLITE_CORRUPT` im Betrieb | Dialog `catalog-corrupt` (Sicherung / neu) |
| Migration scheitert | Fehler in Stufe n | Rollback, Seite mit Sicherungspfad |
| Platte voll beim Schreiben | `SQLITE_FULL` / `ENOSPC` | `library-error` „Änderung nicht gespeichert: Kein Platz auf dem Datenträger.“, Feld-Rollback; Import/Kamera-Import brechen ab |
| Cache-DB defekt | Öffnen/Lesen scheitert | still löschen, neu anlegen, Vorschaubilder neu |
| Datei nicht lesbar beim Import | E/A-Fehler, Rechte | Zeile bleibt mit `meta_state='failed'`, Abzeichen `image-error-{id}` „Datei nicht lesbar“, im Ergebnisdialog |
| Format falsch | Magic Bytes | `format='unknown'`, Abzeichen „Format nicht erkannt“ |
| HE/HE★ | `UnsupportedCompression` | eingebettete Vorschau, Abzeichen + N2-Text beim Öffnen |
| Volume weg | mountinfo/Abfrage | offline, nicht fehlt |
| Datei weg (Volume da) | Watcher/Abgleich | `missing = 1` |
| Karte gezogen beim Kopieren | E/A-Fehler, Quelle weg | Abbruch, Temp löschen, Meldung mit Zahl |
| Ziel voll | `ENOSPC` / Vorabprüfung | Vorabprüfung im Dialog; im Lauf Abbruch, Temp löschen |
| Namenskonflikt Ziel | Datei existiert, anderer Inhalt | Suffix `-2`, `-3` … |
| inotify-Grenze | `ENOSPC` beim Watch | Banner `watch-limit`, Fokus-Abgleich |
| Watcher-Überlauf | Rescan-Ereignis | Abgleich des Wurzelbaums |
| `.lumen` neuer/defekt/fremd | N3-Stufen | Tabelle „Begleitdatei“, nie überschreiben bzw. `.bak` |
| XMP unlesbar | Parser | nie schreiben, Zähler |
| GPU-Gerät verloren | wgpu | Hintergrund-Renderer stoppt, wird mit dem N3-Neustart neu gebaut; Aufträge bleiben in der Warteschlange |
| Hintergrund-Render > 1,5 s vorhergesagt | Scheduler-Probelauf | Auftrag mit Zielkante 800, sonst `embedded` behalten, Zähler |

## Leistung

### Ziele und Gates

Referenz CachyTop (680M, NVMe), Gates auf testbox (UHD 630, i5-9400, SSD).
„Hart“ = Exit 1 in `lumen-bench`, gilt in `ci.sh`; „Warnung“ = berichtet.

| # | Messpunkt | testbox | reference | Art |
|---|---|---|---|---|
| G1 `catalog_open_ms` | Aufruf `Catalog::open` bis zum ersten Frame, in dem alle sichtbaren Kacheln ihr Vorschaubild aus warmem Cache zeigen, 5 000 Bilder (Desktop-Spec); Fenster 1600 × 1000 logische px, dpr 1, Kachel 200 px (≈ 28 sichtbare Kacheln, also ≥ 4 Frames bei 8 Uploads je Frame); wgpu-Start und Pipeline-Bau zählen nicht (A73) | < 500 ms | < 200 ms | hart |
| G1b | dasselbe mit 10 000 Bildern | < 800 ms | < 300 ms | Warnung |
| G1c `app_start_ms` | Prozessstart bis zum selben Frame (inkl. wgpu-Start, UBER-Pipeline), 5 000 Bilder | < 1 500 ms | < 800 ms | Warnung |
| G2 `grid_frame_p95` | UI-CPU-Zeit je Frame (`logic` + `ui`) beim skriptgesteuerten Scrollen durch 10 000 Bilder mit 3 000 px/s, Kachel 200 px | < 8 ms | < 4 ms | hart |
| G2b `grid_frame_max` | schlechtester Frame dabei | < 16 ms | < 10 ms | Warnung |
| G3 `thumb_visible_p95` | sichtbare Kachel ohne Cache-Eintrag (RAW) bis eingebettetes Vorschaubild angezeigt, Pool leer | < 400 ms | < 150 ms | hart |
| G3b `thumb_cached_p95` | Cache-Treffer bis Textur sichtbar | < 50 ms | < 33 ms | hart |
| G4 `import_placeholders_ms` | Referenz-Import 10 000 Dateien bis alle Platzhalter im Katalog | < 2 000 ms | < 1 000 ms | hart |
| G5 `import_thumbs_s` | Referenz-Import 5 000 RAWs bis alle 400er (eingebettet) fertig | < 360 s | < 180 s (Desktop-Spec ≤ 3 min) | hart |
| G6 `card_copy_pct_of_baseline` | Kamera-Import Kopie + Hash (lokale SSD → SSD), 2 GB (A67), in Prozent der Vergleichskopie desselben Laufs (dieselben Dateien auf dieselbe Platte, je Datei seriell wie Lumen: schreiben + derselbe SHA-256 auf eigenem Thread + `fsync` + Warten auf den Hash + `rename` + Verzeichnis-`fsync`; Manuel 2026-12-07/08, G6 = A, zweite und dritte Runde; misst Lumens Mehraufwand über Hash + dauerhaftes Schreiben hinaus) | ≥ 90 % nur Bericht (`BERICHT G6 …` mit Lumen-MB/s, Vergleichskopie und Verhältnis, nie Exit 1; Manuel 2026-12-08, G6 Runde 4 = A) | ≥ 90 % | Bericht (testbox), hart (reference) |
| G6 `card_copy_mb_s` | dasselbe absolut | — (nur Bericht; Manuel 2026-12-07: auf testbox entfallen) | ≥ 600 MB/s | hart (reference) |
| G7 `query_p95_ms` | Filter + Sortierung über 10 000 Bilder (alle 4 Sortierungen, 6 Filterkombinationen) | < 10 ms | < 5 ms | hart |
| G8 `meta_batch_ms` | Stapel-Bewertung 500 Bilder bis Bestätigung, im Lauf vor der Importlast von G4/G5 gemessen (Manuel 2026-12-07, G8 = A) | < 50 ms | < 25 ms | hart |
| G9 `bg_core_p95` | Frame-Set von `core_p95` (GPU-Zeitstempel Kern-Pass) **während** der Hintergrund-Renderer ausgelastet ist (Manuel 2026-12-07, G9 = C) | < 8 ms | < 8 ms | hart |
| G9e `bg_edit_p95` | `FRAME_EDIT` (GPU-Zeitstempel) während der Hintergrund-Renderer ausgelastet ist, Grenze wie `edit_p95` (Manuel 2026-12-07, G9 = C) | < 8,8 ms | < 8,8 ms | hart |
| G9b `bg_frame_latency_p95` | Editor-Frame Submit → fertig, bei laufendem Hintergrund | < 12 ms | < 10 ms | hart |
| G10 | RSS-Zuwachs Bibliothek mit 10 000 Bildern ggü. leerer App | < 400 MB | < 400 MB | Warnung |
| G11 | alle bestehenden Gates (`core_p95`, `edit_p95`, `heavy_*`, `detail_p95`, N5 `denoise_drag_ms`/`denoise_proxy_ms`, Öffnen bearbeitbar/voll) | unverändert | unverändert | hart |

Messregel für Serien (Manuel 2026-12-07, G11 = Option 3; gilt für G11 und alle
`bench5.sh`-/`bench-catalog.sh`-Serien, nicht für den Einzellauf in `ci.sh`):
Vorbedingung „ruhige testbox“ vor dem Start einer Serie — in `tb-status` ist kein
anderer Slot belegt und PSI cpu `avg300` < 5 %; die Skripte prüfen das
(`scripts/ruhige-testbox.sh`) und warten bis 30 min, sonst ist die Serie
ungültig (abgebrochen, nicht rot). Ein roter Einzellauf wird sofort einmal
wiederholt und zählt nur rot, wenn auch die Wiederholung rot ist; beide Werte
stehen im Ledger. G8 `meta_batch_ms` behält die Grenze (keine Leerlauf-Bedingung
für die Platte); im Lauf wird G7/G8 zuerst gemessen, vor der Importlast von G4/G5
(Manuel 2026-12-07, G8 = A: nach ~1 GB Importschreiben hängte die testbox-SSD die
Katalog-Commits auf, 167/271 ms statt 15–20 ms).

Schätzungen dahinter (nicht gemessen, in N6 zu bestätigen): Insert in einer
Transaktion 200k–500k Zeilen/s; ID-Abfrage 10k mit Index 1–5 ms (auch `NameAsc`
über `ix_images_name`; eine Kollation per FFI-Rückruf hätte bei ~130k Vergleichen
15–30 ms gekostet, A49); je Bild Metadaten 2–10 ms, eingebettete Vorschau
dekodieren 2–15 ms bei kleinen Vorschauen (NEF, ARW, DNG), 20–60 ms bei
vollformatigen (CR2, CR3, RAF; `zune-jpeg` ohne skaliertes Dekodieren),
Verkleinern ~3–10 ms, JPEG 400 kodieren ~2 ms → 20–80 ms je Bild, 4 Worker →
5 000 Bilder 25–100 s (Reserve zum Gate bleibt, weil die USB-/SD-Wirklichkeit
langsamer ist).

### Messung auf testbox

- `lumen-bench catalog --gate testbox|reference [--quick]`, neues Unterkommando
  in `tools/bench`, schreibt `catalog-bench.json` wie die bestehenden Gates.
- **Daten**: `desktop/scripts/catalog-corpus.sh` kopiert 12 Korpus-Dateien
  (verschiedene Formate, ~400 MB) einmal vom Korpus (`/srv/tbdata`, USB) nach
  `~/work/lumen-bench-data/src/` (lokale SSD) und legt 10 000 **Hardlinks** in
  `JJJJ/JJJJ-MM-TT/`-Ordnern an (50 Ordner); Hardlinks über Dateisysteme gehen
  nicht, deshalb die Kopie. Einschränkung: Seiten-Cache warm, also misst G5 die
  CPU-Arbeit, nicht die Platte; kalte Messung einmal von Hand auf CachyTop mit
  echter Karte (Abnahme).
- **G7/G8** nutzen nicht die Hardlink-Bilder (nur 12 verschiedene Aufnahmezeiten,
  Sortierung fast nur Gleichstände), sondern einen synthetischen Katalog, den das
  Bench direkt über den Writer füllt: 10 000 Zeilen mit festem Seed, verteilte
  `captured_at` über 3 Jahre, Bewertungen/Labels/Markierungen nach realistischer
  Verteilung (60 % 0 Sterne, 5 % abgelehnt …), Namen `DSC_0001…` mit Lücken und
  gemischter Groß/Kleinschreibung (A67).
- G2/G3 laufen in der echten App über `LUMEN_DIAG=library` (neben `frames`):
  synthetischer Katalog, skriptgesteuertes Scrollen, schreibt `lumen-diag.json`
  (`grid_frame_p95_ms`, `grid_frame_max_ms`, `thumb_visible_p95_ms`,
  `thumb_cached_p95_ms`, `catalog_open_ms`); auf testbox headless wie die
  bestehenden Diag-Läufe.
- G6: synthetische Karte auf der lokalen SSD
  (`~/work/lumen-bench-data/card/DCIM/100NIKON/`, 80 Kopien der 25-MB-Korpusdatei
  = 2 GB, einmal angelegt und wiederverwendet), Ziel `~/work/lumen-bench-data/target`
  (nach jedem Lauf geleert). Vergleichskopie im selben Lauf (Manuel 2026-12-07,
  G6 = A, zweite Runde): dieselben Dateien aus `card/DCIM` je Datei seriell nach
  `target/vergleich` mit derselben Dauerhaftigkeit wie Lumen (lesen + schreiben in eine
  Zwischendatei, Puffer 4 MiB, jeder Puffer zugleich an einen eigenen Hash-Thread mit
  demselben SHA-256 wie Lumen (`sha2` über `lumen_raw::hash::StreamHasher`, Kanal 4),
  `fsync`, Warten auf den Hash der Datei, `rename`, Verzeichnis-`fsync`, dann die nächste
  Datei; Manuel 2026-12-08, G6 = A, dritte Runde) direkt vor und direkt nach
  dem Kamera-Import (vor jeder Zeitmessung `sync`), G6 = Lumen-MB/s in Prozent des
  Mittels beider Vergleichskopien (die zweite 2-GB-Schreibfolge auf derselben SSD
  ist langsamer, sobald der SLC-Cache voll ist; das Einrahmen benachteiligt
  keine Seite). G6 misst damit Lumens Mehraufwand über Hash und dauerhaftes
  Schreiben hinaus, nicht ob der Hash bremst: auf CPUs ohne SHA-NI (testbox i5-9400,
  `sha2` ~244 MB/s) begrenzt der Hash den Kamera-Import auf ~210 MB/s (Nebenbefund
  Task 21; Hash von Datei n parallel zur Kopie von Datei n+1 = Backlog nach N7).
  Die reference-Maschine behält zusätzlich die absolute Grenze ≥ 600 MB/s.
  **Endgültig für G6 (Manuel 2026-12-08, Runde 4 = A):** auf der testbox wird G6 nur
  berichtet (`BERICHT G6 card_copy_mb_s … MB/s, Vergleichskopie … MB/s, Verhaeltnis … %`,
  kein Exit 1; fehlt die Messung, bleibt das ein Fehler); auf reference bleibt G6 hart
  (≥ 600 MB/s absolut UND ≥ 90 % der Vergleichskopie im selben Lauf). Begründung: die
  testbox-SSD (HP EX900, DRAM-los, 82–86 % voll) fällt nach ~2 GB aus dem SLC-Cache auf
  115–165 MB/s; das Verhältnis schwankte in drei Runden zwischen 69 und 134 % (Mittel 96 %)
  und misst den SSD-Zustand, nicht Lumen; der i5-9400 hat kein SHA-NI (`sha2` 244 MB/s). Kein tmpfs: 4 GB in `/dev/shm` auf der 14-GB-testbox
  neben anderen `tb-run`-Slots riskieren Speicherdruck (Exit 137). Die Karte ist
  per `LUMEN_CARD_ROOTS` gesetzt (A67).
- G9: Editor-Frame-Sets messen, während `ThumbRenderer` eine Warteschlange von
  50 Aufträgen abarbeitet (Scheduler aktiv, Interaktions-Pause ausgeschaltet,
  damit die Last wirklich gleichzeitig ist; Hintergrund-Aufträge mit
  `FRAME_EDIT`): G9 = Frame-Set von `core_p95`, G9e = `FRAME_EDIT`, G9b = Wandzeit
  der `FRAME_EDIT`-Serie; Frames direkt hintereinander wie `core_p95`/`edit_p95`
  (Manuel 2026-12-07, G9 = C).
- Serien nur auf ruhiger testbox, ein roter Einzellauf wird einmal wiederholt
  (Messregel unter der Gate-Tabelle).
- `ci.sh` ruft `lumen-bench catalog --gate testbox --quick` (1 000 Bilder, G5 auf
  1 000 Bilder skaliert: < 72 s; übrige Gates unskaliert), der volle Lauf
  `desktop/scripts/bench-catalog.sh` (5 Läufe, schlechtester je Gate wie
  `bench5.sh`) läuft zur Abnahme von Hand über TB.
- Aufräumen nach Läufen: `~/work/lumen-bench-data` bleibt (wiederverwendbar,
  ~2,5 GB: Quelle 400 MB + Karte 2 GB), `target/` darin wird geleert.

### Mittel, die das tragen

- Abfragen und Seiten auf `lumen-catalog-read`, nie in `logic()`.
- Zeilen-Cache (LRU 2 000) und Textur-LRU nach Byte-Budget (A50); sichtbare Kacheln
  zuerst und ohne Upload-Grenze, Vorlauf ≤ 8 Texturen je Frame, 4 Lese-Threads (A31,
  geändert 2026-12-10); bei einem Sprung Anforderung im selben Frame wie das erste
  Zeichnen des Ziels (A31, geändert 2026-12-11).
- Writer bündelt (256 Zeilen / 50 ms), `synchronous=NORMAL`.
- `CpuBudget`: Hintergrund-Pool = min(4, physische Kerne − 2), schrumpft auf 1
  bei Interaktion (`AppEvent::Interaction`), niedrige OS-Priorität; Hash ≤ 2
  Threads. `CpuBudget::new(physical, logical)` bekommt die Kernzahlen injiziert
  (lumen-core macht kein I/O); ermittelt werden sie in der App
  (`available_parallelism` + `/sys/devices/system/cpu/…/topology` bzw.
  `GetLogicalProcessorInformationEx`, A68).
- OpenMP-Gate: Hintergrund-Decodes mit `TaskCx::max_threads = 1` (ein Thread
  startet keine wartenden OpenMP-Arbeiter) und das Vordergrund-Gate der
  Plugin-Spec. **Keine** Umgebungsvariablen beim Start: Linux linkt GNU `libgomp`,
  das `OMP_WAIT_POLICY` schon im Lade-Konstruktor vor `main` liest, und
  `KMP_BLOCKTIME` gilt nur für LLVM-`libomp`; `set_var` ist in Rust 2024 zudem
  `unsafe` (A53).
- `GpuScheduler`: Hintergrund ≤ 4 ms je Submit, einer in Arbeit, 250 ms Pause nach
  Interaktion.

## Windows

- **Pfade**: Katalog/Cache unter `%LOCALAPPDATA%\Lumen` (A4). Lange Pfade über die
  Rust-Standardbibliothek (`\\?\` automatisch). Dateinamen-Vergleich ohne
  Groß/Klein (`DSC_0001.NEF` = `dsc_0001.nef`) auf allen Volumes mit
  `case_insensitive = 1` (unter Windows immer): Kamera-Import, Abgleich,
  Verschiebe-Erkennung; im Katalog bleibt die Schreibweise erhalten (A58).
- **Volumes**: GUID-Identität, Laufwerksbuchstaben-Wechsel wird erkannt
  (`last_mount_path`). Zugeordnete Netzlaufwerke über UNC. `subst`-Laufwerke →
  `path:<Wurzel>` (A48). Art zusätzlich über den Bus-Typ
  (`IOCTL_STORAGE_QUERY_PROPERTY`): USB-/SD-Platten mit `DRIVE_FIXED` sind
  `removable` (A48).
- **Kartenerkennung**: Abfrage 1,5 s, Seriennummer je Schacht,
  `SEM_FAILCRITICALERRORS`, keine Filterung nach `DRIVE_REMOVABLE`.
  windows-sys-Features: `Win32_Storage_FileSystem`, `Win32_System_Diagnostics_Debug`,
  `Win32_NetworkManagement_WNet`, `Win32_UI_Shell` (Bilder-Ordner),
  `Win32_System_Threading` (Thread-Priorität), `Win32_System_Ioctl` +
  `Win32_System_IO` (Bus-Typ), `Win32_System_SystemInformation`
  (Kern-Topologie).
- **Watcher** nur auf `fixed`-Volumes (nach Laufwerks- **und** Bus-Typ), damit
  „Hardware sicher entfernen“ nie blockiert. Startkosten des Datei-ID-Caches von
  `notify-debouncer-full` misst der Selbsttest (A72).
- **Dateizugriff**: Lesen mit der Rust-Standardfreigabe (Lesen/Schreiben/Löschen
  geteilt), damit andere Programme Dateien während des Imports löschen können;
  `ERROR_SHARING_VIOLATION` → Datei überspringen, beim nächsten Abgleich erneut.
- **exFAT/FAT-Karten**: mtime mit 2 s Auflösung und Ortszeit; Zielordner deshalb
  bevorzugt aus EXIF.
- **Defender**: 400er als BLOB (keine 10k Einzeldateien).
- **Build**: `rusqlite bundled` kompiliert SQLite per `cc` mit clang-cl
  (cargo-xwin) — beim ersten Windows-Build prüfen; `build-windows.sh` nimmt die
  Testbinaries von `lumen-catalog` in `PFLICHT_TESTS` auf.
- **tb-win-Test**: `install.bat` legt per `subst K: C:\lumen-card` eine
  „Karte“ mit `DCIM\100NIKON\` (3 Korpus-Dateien) an, startet
  `lumen --selftest-catalog` (neu, headless): Katalog anlegen, Referenz-Import
  eines Ordners, Kartenerkennung über die Laufwerksabfrage (subst meldet
  `DRIVE_FIXED`, genau der CFexpress-Fall; Identität `path:K:\`, nicht als
  Systemlaufwerk ausgeschlossen, weil der Vergleich per Buchstabe läuft, A48),
  Kamera-Import, Duplikat beim zweiten Lauf, Bewertung setzen, XMP schreiben
  (Einstellung an, in einen Ordner auf C:, nicht auf die „Karte“, A47), Startzeit des
  Watchers über 10 000 Dateien (A72), Ergebnis
  `catalog-selftest.json`; `install.bat` prüft die erwarteten Zahlen. `windows-
  skips.expected` um neue `#[cfg(unix)]`-Tests (mountinfo, inotify-Grenze)
  ergänzt.

## Plugin-Nahtstellen

Nach Plugin-Spec, Zeile N6 („interne Registries, kein Plugin-Code läuft“):

| Naht | N6 baut |
|---|---|
| `MetadataReader` | `lumen-raw/src/registry.rs`: `trait MetadataReader { fn id(&self) -> &str; fn read_meta(&self, src: &RawSource, cx: &TaskCx) -> Result<Vec<(MetaKey, MetaValue)>, RawError>; }`, `MetaKey(String)` (eingebaute Schlüssel ohne Präfix, Plugin-Schlüssel `x.`-Präfix, Regel aus `validate.rs:624`), `MetaValue { Text(String), Int(i64), Real(f64), Time(i64) }`; `MetadataRegistry::with_builtin()` mit `LibRawMeta`/`ExifMeta`; der Katalog schreibt eingebaute Schlüssel in `images`-Spalten, unbekannte nach `plugin_meta` (≤ 4 KiB, ≤ 64 Schlüssel, Bündel 256) |
| Import-Hooks | `hooks.rs`: `ImportHook` (bekommt Kandidaten-Bündel ≤ 256 Pfade nach Phase 1, darf filtern/annotieren), intern registriert, heute leer bis auf einen Test-Hook |
| Aktions-Hooks | `ActionHook::on_import_done(import_id, count)`, `on_meta_changed(ids)` intern |
| Job-System | `jobs.rs`: `JobId`, `JobKind`, `JobProgress { phase, done, total, failed }`, Abbruch über `TaskCx`; die Jobleiste zeigt alle Jobs generisch |
| Spalte Kompression | `images.compression`, Liste und Info zeigen sie; Filter folgt mit dem Manifest-Feld `filterable` (später) |
| GPU-Scheduler | `lumen-gpu/src/sched.rs` (A18) |
| `CpuBudget` | `lumen-core/src/sched.rs` (Kernzahlen injiziert, A68) |
| Ereignisse | `AppEvent::{ImageOpened(ImageRef), EditChanged(ImageRef), SelectionChanged { count, ids }, ImportDone { count }, Interaction(Millis)}`; `selection-changed` 100 ms entprellt |
| Befehle | alle Bibliotheksaktionen als `builtin.library.*`/`builtin.import.*` im `CommandBus`, `CommandContext::Library`, `CommandEnv.library` wird gesetzt; Menü „Bibliothek“ |
| Abzeichen | Kachel-Abzeichen als Liste generischer `Badge { text, kind }` (heute eingebaut), später aus Manifest `badge` |

## Teststrategie

- **lumen-core (rein)**: `library::query::{matches, compare, merge_sticky}`,
  `selection` (Umschalten, Beschneiden, Bereich per Anker, Alles, Aufheben nach
  O3 = b), `shortcut_gate`,
  `view_prefs`, `sched::CpuBudget` (Größen aus injizierten Kernzahlen, Schrumpfen),
  `natural_cmp` (verschoben, Tests mit), `natural_key`: Eigenschaftstest
  `cmp(natural_key(a), natural_key(b)) == natural_cmp(a, b)` über erzeugte Namen
  (Ziffernfolgen mit führenden Nullen, Umlaute, Groß/Klein, Gleichstände); wo
  `natural_cmp` Gleichstand meldet, entscheidet im SQL `id` (A49). Keys: jede neue Bindung, Scopes,
  Konfliktfreiheit über beide Scopes, Hilfetabelle je Ansicht.
- **lumen-raw**: `read_meta` gegen `exiftool`-Werte für jede Korpus-Datei
  (eingecheckte Erwartungsdatei, gezählter Korpus-Test wie N2, Pflicht mit
  `LUMEN_REQUIRE_FIXTURES=1`); `read_meta` liest nie Pixel (Zeit-/Speicher-
  obergrenze je Datei); `sha256_file` = `StageEvent::Fingerprint`; Abbruch.
  Kopf-Leser `head`: Aufnahmedatum für jede Korpus-Datei gleich `read_meta`
  (gezählt, Pflicht mit Fixtures), gelesene Bytes ≤ 4 MiB je Datei (Zähl-Reader),
  abgeschnittene/kaputte Köpfe → `None` statt Panik (Fuzz-Kurztest);
  `RawSource::open_read` mappt nie (A43).
- **lumen-catalog**:
  - Migrationen: Schema-Snapshot (`insta`, `sqlite_schema` sortiert), jede
    Zwischenversion migriert bis zum Ende, `user_version` > bekannt wird
    abgelehnt ohne Schreiben (Datei-Hash vorher = nachher), Sicherung entsteht,
    fremde `application_id`, Sperre (zweites `open` scheitert).
  - Abfragen: Tabelle aller Filter-/Sortier-Fälle aus der Web-API
    (`backend/tests` als Vorlage: `minRating` 0 = kein Filter, `[red, none]`,
    Tiebreak), plus erzeugte Daten (fester Seed, 2 000 Zeilen, 500 Anfragen):
    SQL-Ergebnis == `lumen_core::library::query`-Referenz.
  - Meta: Patch-Dreiwertigkeit (`color_label` weglassen/`None`/Wert), Stapel
    alles-oder-nichts (eine ID gelöscht → Rollback), `meta_changed_at`.
  - Import: Temp-Baum mit RAW/JPEG/Fremddateien/versteckten Ordnern/Symlink-
    Schleife/nicht-UTF-8-Namen (Linux); Phasen, Abbruch und Fortsetzen nach
    Neustart, Elternordner-Regel, Wiederholung idempotent.
  - Kamera-Import: Karte per `LUMEN_CARD_ROOTS`; Zielordner nach EXIF und
    mtime-Rückfall; Duplikat (zweiter Lauf: alle übersprungen, kein Schreiben;
    dritter Lauf nach einem `-2`-Konflikt legt kein `-3` an, A46); Kandidat offline
    ohne Hash → kopiert und gezählt (A59); nach dem Import entsteht weder `.lumen`
    noch `.xmp` auf der Karte, auch nicht nach Bearbeiten eines verknüpften
    Kartenbildes (A47);
    gleicher Name + andere Größe; gleicher Name + gleiche Größe + anderer Inhalt
    → `-2`; Karte schreibgeschützt (`chmod -R a-w`, als root SKIP gezählt) läuft
    durch; **Inventar der Karte vorher = nachher (Namen, Größen, mtimes,
    SHA-256)**; Abbruch zwischen Temp und Rename (Fehlerinjektion über einen
    Test-Hook) hinterlässt keine Datei unter Endnamen und keine Zeile; Platte voll
    (kleines tmpfs bzw. loop-Image auf testbox, sonst SKIP gezählt).
  - Watcher: echte notify-Ereignisse auf Temp-Ordnern (Erzeugen, Löschen,
    Umbenennen, Ordner umbenennen, Überlauf simuliert über den Rescan-Pfad), mit
    Zeitlimit 10 s; `reconcile::diff` als reine Funktion mit Tabellentests;
    Verschiebe-Erkennung per Hash; offline ≠ fehlt (Volume-Auflösung über eine
    injizierte Volume-Quelle). Volume-Identität aus eingecheckten
    mountinfo-Beispielen (btrfs-Subvolumes `/@`, `/@home`, `/@srv` auf einer UUID,
    Bind-Mount, exFAT-Karte unter `/run/media`, NFS): eigene Zeilen je Mount-Wurzel,
    `case_insensitive` richtig (A41, A58). Importer und Watcher auf demselben
    Zielordner: genau eine Zeile, `import_id` und `content_sha256` vom Importer,
    `added` stimmt (A44). Eigene `.lumen`-/XMP-Schreibvorgänge lösen keinen
    Abgleich aus (A61).
  - Abfrage-Teilbaum: Volume-Wurzel (`rel_path = ''`), Groß/Klein-Geschwister
    (`Fotos` vs. `fotos` unter Linux), Präfix-Nachbarn (`Fotos` vs. `Fotos2`).
  - Begleitdatei: jede Zeile der Import-Tabelle, Fingerabdruck-Nachprüfung
    (`provisional` → 0 bzw. Entfernen), externe Änderung (beide Richtungen),
    Ausweichordner, Waise per Fingerabdruck, `pending_writes` bei
    schreibgeschütztem Ordner; Inventar fremder Dateien unverändert.
  - XMP: eingecheckte Beispieldateien im Stil Lightroom (Attributform),
    Bridge (Elementform), darktable (`.NEF.xmp` mit `darktable:history`),
    Capture One; Lesen aller Label-Schreibweisen, −1; Schreiben ändert nur
    Rating/Label (Rest bytegleich bis auf die geänderten Attribute, Test per
    Diff), nie `.NEF.xmp`, unlesbar → unverändert; −1 bleibt bei abgelehnt + 0
    Sterne; Label-Schreibweise folgt der Datei; RAW+JPEG: nur das RAW schreibt
    `<base>.xmp` (A45, A62); Zeitvergleich mit FAT-Toleranz; XMP-Temp-Dateien werden
    beim Start geräumt; Einstellung fehlt in `settings.toml` → Standard an,
    ausgeschaltet → keine `.xmp` entsteht und offene XMP-Aufträge verfallen,
    Einschalten schreibt nichts rückwirkend (O1 = b, A74). **Aufgabe im Plan**: an echten
    Dateien aus deutschem Lightroom, Bridge und darktable prüfen (Label-Namen und
    ob darktable `xmp:Label` liest) und die Fixtures dann ersetzen.
  - Cache: Schlüssel/Gültigkeit, Umschlüsseln nach Hash, `catalog_uuid`-Wechsel
    leert, Räumung 1600, defekte DB wird ersetzt.
- **lumen-gpu**: `GpuScheduler` (Budget-Formel, Pause 250 ms, einer in Arbeit)
  mit Fake-Uhr; `ThumbRenderer` liefert für ein Golden-Set dasselbe Bild wie
  `render_to_rgba8` bei gleicher Größe und gleicher Quelle (≤ 2/255), auch mit
  Pass-weisem Einreichen. Editor-Thumb gegen Hintergrund-Thumb desselben
  Edit-Stands (verschiedene Quellen: Proxy vs. 1600er-Verkleinerung): für Sets
  ohne auflösungsabhängige Stufen ΔE-Mittel ≤ 1,0 und höchstens 0,1 % der Pixel mit
  einer Kanalabweichung > 8/255 (hart, verglichen bei 400 px; das blanke max wird nur
  berichtet, Manuel 2026-12-07); für Sets mit N5-Detail/Entrauschen nur berichtet (`LUMEN_DE_MODE`-Logik wie die Goldens,
  A54). `Developer::new_lazy` startet keinen Thread; Thumb-Render verändert den
  Masken-Wirkungs-Cache nicht (Treffer/Fehlschlag-Zähler vorher = nachher, A51).
- **App (kittest)**: Raster-Tastatur (alle `next_grid_index`-Fälle, Scrollen zum
  Ziel, Roving Fokus, Tab-Reihenfolge der aktiven Kachel), Liste, Filterleiste
  (jede Option → Abfrage, Reset behält Sortierung, Sichtbarkeit), Meta-Steuerung
  (Toggle-Regeln, Menü-Fokus, Esc), Einzeltasten inkl. Sperren, Stapelleiste,
  optimistische Änderung + Fehler-Rollback (Fake-Katalog), Sticky, Leerzustände,
  Entfernen mit Fokusregel, Bibliothek ↔ Editor (Blättern folgt der Liste,
  Rückkehr fokussiert die Kachel, Blättern überspringt fehlende/offline Bilder),
  Kamera-Dialog (Gruppen, Platzprüfung, „Datum aus Dateizeit“), Jobleiste,
  Scroll-Anker bei Neuabfrage während Import (A60), nur die aktive Kachel in der
  Tab-Reihenfolge und egui-Pfeilnavigation gesperrt (A64), Ablegen von Bilddateien
  (A57), `library-shortcuts-open`, Einzahl-Text `import-hidden-notice`,
  `ui_ids`-Vollständigkeit, `strings_only`.
- **Bench**: G1–G10 wie oben; G9 mit `ThumbRenderer` auf demselben Gerät wie der
  gemessene Editor-`Developer` (A42).
- **Windows**: Selbsttest wie im Abschnitt Windows, alle Testbinaries.

## Abnahme

N6 wird als ein Block abgenommen (O6 = a): alle Punkte unten gelten zusammen,
einschließlich Kamera-Import, Watcher, XMP, Hintergrund-Renderer und aller Gates.

1. `make -C desktop ci` und `ci.sh` grün auf testbox, inklusive
   `lumen-bench catalog --gate testbox --quick` und allen bestehenden Gates.
2. `bench-catalog.sh` (5 Läufe, Messregel unter der Gate-Tabelle) auf testbox:
   G1–G9b (inkl. G9e) im schlechtesten Lauf grün;
   Reference-Gate auf CachyTop grün.
3. Windows: `build-windows.sh` + `tb-win run` grün, `catalog-selftest.json`
   mit erwarteten Zahlen.
4. Handabnahme Manuel (CachyTop, echte Sitzung):
   - Z6III-Karte (CFexpress B und SD) im Leser: Banner, Dialog, Import eines
     Fototags nach `Fotos/2026/2026-12-xx/`, zweiter Import derselben Karte
     überspringt alles; Inventar der Karte vorher/nachher gleich
     (`find DCIM -type f -printf '%p %s %T@\n' | sha256sum`).
   - Referenz-Import eines Archivordners mit ≥ 5 000 RAWs: Raster sofort
     bedienbar, Scrollen flüssig, Vorschaubilder ≤ 3 min.
   - Datei im Dateimanager umbenennen, verschieben, löschen: Raster folgt
     (Bewertung/Bearbeitung bleiben beim Verschieben).
   - Externe Platte abziehen: Ordner offline, nichts „fehlt“, Bewertungen
     änderbar; wieder anstecken: Schreibvorgänge nachgeholt.
   - Bewerten per Tastatur (0–5, 6–9, P/X/U) und Maus, Filter/Sortierung, Liste,
     Editor öffnen/blättern/zurück, Vorschaubild nach Bearbeitung aktualisiert.
   - Web-Vergleich: gleiche Texte, gleiche Tastenwirkung wie H2b–H2d.
   - Orca-Stichprobe: Kachelnamen, Ansagen bei Bewertung.
5. Ein Ordner mit `.lumen`-Dateien aus N3–N5 wird importiert: Bearbeitungen
   erscheinen als entwickelte Vorschaubilder; eine Begleitdatei aus „neuerer
   Version“ bleibt unberührt (Prüfsumme).
6. Mit `xmp_write = true` (Standard, O1 = b): Lightroom/darktable sehen die
   Sterne und Labels; eine darktable-`.NEF.xmp` ist bytegleich geblieben, in einer
   Lightroom-`<base>.xmp` sind nur `xmp:Rating`/`xmp:Label` geändert. Nach
   Ausschalten im Menü entsteht bei weiteren Bewertungen keine neue `.xmp`.
7. CLAUDE.md-Abschnitt „Desktop (Phase N)“ um N6 ergänzt (Katalog-Ort,
   `LUMEN_CACHE_DIR`, `LUMEN_CARD_ROOTS`, Bench-Daten, Lizenzausnahmen),
   Roadmap aktualisiert, Plan + Ledger vorhanden.

## Entscheidungen Manuel

Bindend (aus Desktop-Spec, Nachtrag N3 und Vorgaben vom 2026-12-05):

1. **N6 = `lumen-catalog`**: ein zentraler SQLite-Katalog (rusqlite bundled, WAL,
   versionierte Migrationen).
2. **Referenz-Import**: Ordner, nie kopieren oder verändern.
3. **Kamera-Import** vom Kartenleser: `DCIM` auf eingehängtem Volume (Linux
   `/run/media/<user>/`, Windows Laufwerk mit `DCIM`), Zielordner nach
   Aufnahmedatum `Fotos/JJJJ/JJJJ-MM-TT/` mit einstellbarer Wurzel, Duplikate
   übersprungen (Name + Größe + Inhalts-Hash), Karte nie löschen/verändern,
   Temp-Datei + Umbenennen, nur vollständige Kopien in den Katalog; PTP/MTP später.
4. **Watcher** (`notify`) + Abgleich beim Fokus: neu erscheint, gelöscht = „fehlt“,
   verschoben per Inhalts-Hash.
5. **Vorschaubild-Cache**, Raster + Liste, Meta (Sterne 0..5, Farblabel,
   Ausgewählt/Abgelehnt), Filter/Sortierung wie Web H2b/H2d.
6. **`.lumen` bleibt** (N3): N6 importiert vorhandene Dateien und schreibt sie
   weiter. **XMP für Bewertungen/Labels ist N6**, Edits nie in XMP.
7. **Parität** mit der Web-App, Test-IDs = Web-`data-testid`, deutsche UI mit
   echten Umlauten, Kommentare ohne, Arbeit nie an `ui()`, `CommandBus` für alle
   Aktionen, `PanelDesc`-Muster, `strings.rs`, Leistungs-Gates nie lockern,
   testbox für Builds/Tests, Windows-Check, keine Cloud.
8. N7 übernimmt Lupe, Vergleich, 1:1, Lightroom-Einzeltasten, Presets, YAML,
   Batch-Apply.
9. Fingerabdruck = SHA-256 über die ganze Datei (N3, 2026-11-30).

Antworten auf O1…O6 vom 2026-12-05 (bindend):

10. **O1 = b · XMP schreiben, Standard an.** XMP ist ein offenes Format
    (ISO 16684-1, Adobe-XMP-Spezifikation, BSD-lizenziertes Toolkit
    veröffentlicht). Lesen immer; Schreiben nach `<base>.xmp` als Einstellung
    „Bewertungen in XMP schreiben“ (`import.xmp_write`, Standard `true`, Menü
    „Bibliothek“). Folgen: Die N3-Regel „nie `DSC_0001.xmp` schreiben“ wird für
    genau `xmp:Rating` und `xmp:Label` gelockert; aller andere XMP-Inhalt bleibt
    unberührt, nie `<name>.xmp` (darktable), nie auf Karten-Volumes (A47), nie bei
    unerwarteter Struktur (A20). Neben jedem in Lumen bewerteten RAW kann eine neue
    `<base>.xmp` entstehen. Abschnitte „XMP“, „Einstellungen“, Abnahme 6.
11. **O2 = a · „Entfernen“ nur aus dem Katalog.** Datei, `.lumen`, `.xmp` bleiben.
    Folge: N6 fasst keine Originale an; „In den Papierkorb verschieben“ (z. B. für
    Abgelehnte) ist ein eigener kleiner Schritt nach N7.
12. **O3 = b · Auswahl erweitert.** Strg+A (alle sichtbaren), Umschalt+Klick und
    Umschalt+Pfeil (Bereich ab der aktiven Kachel), Strg+Klick (umschalten), Esc
    hebt die Auswahl auf. Meta-Tasten wirken auf das fokussierte Bild, die
    Stapelleiste auf die Auswahl. Folgen: `selection.rs` bekommt Bereich/Anker/
    Alles als reine Funktionen mit Tests; Tastentabelle und Abschnitt „Auswahl“.
13. **O4 = a · `notify`** mit zwei engen Ausnahmen in `deny.toml` (`notify` →
    CC0-1.0, `xxhash-rust` → BSL-1.0). Kein eigener Watcher.
14. **O5 = a · Eingebettete Kamera-Vorschau** für unbearbeitete RAWs. Das Raster
    zeigt bis zur ersten Bearbeitung den Kamera-Look, nicht Lumens PV2-Standard
    (wie Lightroom vor dem Rendern). Option c (Menü „Vorschaubilder entwickeln“ für
    Auswahl/Ordner) kommt später; Gate „Erstimport ≤ 3 min“ bleibt erreichbar.
15. **O6 = a · N6 als ein Block** mit einer Abnahme am Ende: alle Funktionen dieser
    Spec (Katalog, Referenz- und Kamera-Import, Watcher, XMP,
    Hintergrund-Renderer, GPU-Scheduler, alle Gates G1–G11) in einem Plan, keine
    Teil-Lieferung N6a/N6b. Folge: der Plan ordnet die Aufgaben nach
    Abhängigkeit, nicht nach Lieferstufen; Zwischenstände werden nicht abgenommen.

## Entscheidungen des Spec-Autors (zum Gegenlesen)

- **A1** Neue Crates: `rusqlite =0.43.0` (bundled), `notify =9.0.0`,
  `notify-debouncer-full =0.8.0`, `quick-xml =0.42.0`, `walkdir =2.5.1`;
  Versionen beim Hinzufügen auf testbox bestätigen.
- **A2** `sha2` auf `=0.11.3` (0.11.2 zurückgezogen), Fingerabdruck-Test bytegleich.
- **A3** Migrationen selbst gebaut über `user_version`, Sicherung per `VACUUM INTO`
  (letzte 3 behalten), neuere Version wird nie geöffnet (kein Nur-Lese-Modus).
- **A4** Katalog unter `data_dir()`; Windows `%LOCALAPPDATA%\Lumen` statt
  `%APPDATA%` (SQLite gehört nicht ins Roaming-Profil; gleiche Wurzel wie der
  Begleitdatei-Ausweichordner).
- **A5** `app_dirs::cache_dir()` + `LUMEN_CACHE_DIR`.
- **A6** Abfragen auf eigenem Lese-Thread mit Generationszähler, Writer als
  einziger Schreiber, Bündel 256 Zeilen / 50 ms.
- **A7** Zweite Instanz: Fehlerseite statt Übergabe des Bildes (IPC später).
- **A8** „Created“-Sortierung = Aufnahmedatum (`captured_at`, Kamerazeit ohne
  Zone), Rückfall mtime in Ortszeit; Kamera-Import-Datum ebenso.
- **A9** Dateinamen-Sortierung natürlich, Groß/Klein gefaltet (gleiche Ordnung
  wie das N3-Blättern, umgesetzt als Schlüssel `name_key`, A49); im Web undefiniert.
- **A10** Nicht-UTF-8-Dateinamen werden übersprungen und gezählt.
- **A11** Standard-Fotowurzel = System-Bilderordner + `Fotos`.
- **A12** Duplikat-Prüfung gestuft (Name+Größe ohne Lesen, Hash nur für
  Kandidaten), kein Teil-Hash.
- **A13** `edit_hash` = SHA-256 über `serde_json::to_vec(&state.normalized())`
  (Feldreihenfolge der Structs, keine Leerzeichen); Bearbeitungszeile erst bei der
  ersten Nutzeränderung.
- **A14** 400er als BLOB in `thumbs.sqlite` im Cache-Ordner, 1600er als Dateien;
  `thumbs` nicht im Katalog.
- **A15** Katalog kennt keine GPU; die App beauftragt entwickelte Vorschaubilder.
- **A16** Entwickelte Vorschaubilder bei 1600 px gerendert, auf 400 verkleinert
  (Detailstufen rechnen in Texeln; bei 400 px direkt gerendert wiche Schärfen
  stärker vom Editor ab; bei 1600 ist es näher am Editor, aber nicht identisch,
  weil der Editor aus dem Proxy rendert, A54). Unbearbeitete RAWs behalten die
  eingebettete Kamera-Vorschau (O5 = a).
- **A17** XMP mit eigenem `quick-xml`-Leser/-Schreiber, kein Adobe-SDK.
- **A18** GPU-Scheduler in N6 nur als Tor für Hintergrund-Submits; der
  interaktive eframe-Pfad bleibt auf dem UI-Thread. Zweiter `Developer` auf
  `lumen-thumb-gpu`.
- **A19** Verwaiste `.lumen`-Dateien werden per Fingerabdruck zugeordnet, nie
  gelöscht.
- **A20** XMP wird bei unerwarteter Struktur nie geschrieben (gleiche Haltung
  wie `.lumen` „defekt/neuer“), kein Ausweichordner für XMP.
- **A21** In N6 öffnen `Enter` und Doppelklick den Editor; N7 belegt `Enter` mit
  der Lupe um (dann wie Web).
- **A22** Lose Dateien (Dateidialog/Kommandozeile) bleiben N3-Verhalten, Banner
  bietet die Aufnahme des Ordners an; kein automatischer Import.
- **A23** Referenz-Import einer Karte ist erlaubt, mit Hinweis auf den
  Kamera-Import.
- **A24** Hash-Job nur für feste Laufwerke automatisch; Verschiebe-Erkennung ohne
  Umbenennungs-Ereignis braucht einen bekannten Hash des fehlenden Bildes.
- **A25** Karte erkannt → Banner, nie automatischer Import; Auswahl im Dialog je
  Aufnahmetag (keine Einzelbild-Auswahl in N6).
- **A26** Kopie: Temp-Name `.lumen-tmp-<16 hex>-<name>`, `sync_all`, mtime
  übernommen, Existenzprüfung vor `rename`, Verzeichnis-`fsync` unter Linux;
  liegengebliebene Temp-Dateien > 1 h werden beim Start gelöscht.
- **A27** Keine Rücklese-Prüfung der Kopie.
- **A28** Geänderter Inhalt eines Bildes (gleicher Pfad) behält Bewertung und
  Bearbeitung; der `.lumen`-Fingerabdruck meldet die Abweichung beim Öffnen (N3).
- **A29** Fokus-Abgleich höchstens alle 60 s und nur für Wurzeln ohne gesunden
  Watcher.
- **A30** Liste ohne `egui_extras`, gleiche `show_rows`-Mechanik wie das Raster;
  keine Spaltensortierung per Kopfzeile (Web hat keine).
- **A31** Textur-LRU (Byte-Budget, A50) und Zeilen-LRU selbst gebaut; Upload ≤ 8
  Texturen je Frame **für den Vorlauf**; wartende Texturen sichtbarer Kacheln zuerst
  und ohne diese Grenze, `lumen-thumb-io` mit 4 statt 2 Lese-Threads. *Geändert
  2026-12-10 (Manuel, G3b = A):* nach einem Sprung im Raster warten ~30 sichtbare
  Kacheln auf Cache-Treffer; mit FIFO-Warteschlange (Vorlauf vor den sichtbaren) und
  „≤ 8 je Frame“ lag G3b auf ruhiger testbox bei p95 169–170 ms, rechnerisch ≥ 4
  Upload-Frames ≈ 67 ms, die Grenze < 50 ms war unter der alten A31 unerreichbar.
  Grenzen G3b/G2/G2b unverändert. *Geändert 2026-12-11 (Manuel, G3b = A3):* danach
  lag G3b bei p95 50–51 ms, weil die Anforderung erst im Frame nach dem ersten
  Zeichnen des Sprungziels kam (`note_drawn` in `ui()`, Anforderung in `logic()`;
  Untergrenze 2 Frames). Seitdem berechnet `logic()` bei offener Sprung-Anforderung (Tasten,
  Scroll-Anker; fortlaufendes Scrollen per Mausrad/Rollbalken und im Bench-Treiber
  ab `40fc661` ohne diesen Vorlauf)
  die sichtbaren Kacheln des Ziels voraus (`LibraryState::visible_at`, Zeilenrechnung
  von `ScrollArea::show_rows`, Offset an den Rand geklemmt) und fordert sie vor
  `ui()` an; die Scroll-Anforderung selbst bleibt für `ui()` stehen (Scroll-Anker
  A60 unverändert). Untergrenze 1 Frame, G3b auf ruhiger testbox p95 34 ms in 5 von
  5 Läufen. Die Zusatzmittel A2 (6 Lese-Threads, DCT-Skalierung der 400er) waren
  damit nicht nötig.
- **A32** Ordner-Quelle zeigt Unterordner mit.
- **A33** Kachelgröße als Regler (140..320 px) statt der Web-Breakpoints.
- **A34** Sticky-Menge explizit, weil Import/Watcher auch Neuabfragen auslösen.
- **A35** Liste zeigt zusätzlich Aufnahmedatum, Kamera, Objektiv,
  Belichtungsdaten, Kompression (Desktop hat die Metadaten lokal).
- **A36** *entfällt*: N3 bettet Noto Sans Symbols/Symbols 2 schon ein, ⚑ ist da.
- **A37** Texte „hochgeladen“ → „im Katalog“/„importiert“, Test-ID
  `import-hidden-notice` statt `upload-hidden-notice`.
- **A38** `ImageOpened` trägt `ImageRef { id, path }`.
- **A39** Eine Tastentabelle mit Scopes statt einer zweiten Tabelle.
- **A40** Positionsansage nur bei großen Sprüngen.

Aus der Builder- und Vollständigkeitsprüfung 2026-12-05 (jeweils **Entscheidung des
Spec-Autors**):

- **A41** Volume-Identität Linux = `uuid:<fs-uuid>:<mount-root>` (mountinfo Feld 4);
  `rel_path` relativ zum Einhängepunkt. btrfs-Subvolumes und Bind-Mounts bekommen
  eigene Zeilen; dieselbe Identität mehrfach eingehängt → kürzester Einhängepunkt.
  Ordner-Teilbaum per Bereichsvergleich statt `LIKE`, Volume-Wurzel als Sonderfall.
- **A42** `ThumbRenderer` teilt `wgpu::Device`/`Queue` mit eframe (Budget und „einer
  in Arbeit“ durchsetzbar, ein Geräteverlust für beide); `interaktiv_p95` aus dem
  Editor-Frame-Timer (ohne Sitzung 0), im Bench aus demselben Lauf; G9 misst mit
  geteiltem Gerät.
- **A43** Aufnahmedatum auf Karten (und für `open_read` allgemein) über einen
  eigenen Kopf-Leser `lumen_raw::head` mit begrenztem Präfix (256 KiB, einmal 4 MiB),
  Rückfall mtime mit Hinweis „Datum aus Dateizeit“; LibRaw liest auf Karten nie.
  `RawSource::open_read` (kein mmap) für Wechseldatenträger und Netzlaufwerke.
- **A44** Importer- vor Watcher-Zeilen: Watcher `ON CONFLICT DO NOTHING`, Importer
  `ON CONFLICT DO UPDATE`; `added` zählt der Importer; kein Aussetzen des Watchers.
- **A45** RAW+JPEG gleichen Basisnamens: `<base>.xmp` gehört dem RAW, das JPEG
  schreibt nie XMP; ohne RAW gehört sie dem einzigen anderen Bild, bei mehreren
  niemandem.
- **A46** `images.source_name` (Name auf der Karte); Duplikat-Kandidaten über
  Größe + (`source_name` oder `file_name`) und Suffix-Formen im Zielordner; vor jeder
  Suffix-Stufe Inhaltsvergleich. Bleibt in Manuels Regel „Name + Größe + Hash“
  (Name = Kartenname).
- **A47** Karten-Volume (`DCIM/` in der Wurzel, `volumes.is_card`): Lumen schreibt
  dort nie, `.lumen` immer in den Ausweichordner, nie XMP, keine `pending_writes`;
  gilt auch für lose Dateien von der Karte.
- **A48** Windows: Art zusätzlich über den Bus-Typ (`IOCTL_STORAGE_QUERY_PROPERTY`;
  USB/SD/MMC/1394 → `removable`); `subst`/Volumes ohne GUID → `path:<Wurzel>`;
  Systemlaufwerk-Ausschluss der Kartenerkennung per Laufwerksbuchstabe.
- **A49** Natürliche Namenssortierung über vorberechneten, indizierten Schlüssel
  `name_key = natural_key(file_name)` statt Kollation (G7 hielte mit FFI-Kollation
  nicht); Eigenschaftstest gegen `natural_cmp`; damit braucht `rusqlite` kein
  Feature `collation`.
- **A50** Textur-LRU nach Byte-Budget (192 MiB, mindestens 3 × sichtbar, bis 384 MiB);
  1600er auch aus der eingebetteten Vorschau, aber bei Bedarf (Kachel × dpr ≥ 480,
  N7-Lupe), nicht beim Import; bis dahin 400er hochskaliert. Gleicht die
  Desktop-Spec („400 und 1600 aus dem eingebetteten JPEG“) und die N7-Erwartung
  „1600 aus dem N6-Cache“ an.
- **A51** Editor-Thumb-Render nutzt den Masken-Pass ohne Eintrag in den N4-Cache
  (`render_uncached`), damit die 2er-LRU des Editors nicht verdrängt wird.
- **A52** Hintergrund-Renderer reicht je Pass einen Submit ein; Zielkante sinkt nur,
  wenn ein einzelner Pass das Budget reißt. `Developer::new_lazy` ohne
  `lumen-pipelines`-Thread, Varianten bei Bedarf.
- **A53** Keine OpenMP-Umgebungsvariablen beim Start (wirkungslos mit `libgomp`);
  Hintergrund-Decodes mit 1 Thread plus Vordergrund-Gate.
- **A54** Thumb-Parität: Hintergrund vs. `render_to_rgba8` gleiche Quelle ≤ 2/255;
  Editor- vs. Hintergrund-Thumb ohne auflösungsabhängige Stufen hart: ΔE-Mittel ≤ 1,0
  und höchstens 0,1 % der Pixel mit einer Kanalabweichung > 8/255 (verglichen bei
  400 px, D7100; Editor-Thumb = `render_uncached` auf dem 2560er-Proxy mit langer Kante
  1600); das blanke max wird nur berichtet; mit N5-Stufen (Schärfen, lokaler Kontrast,
  Entrauschen) nur berichtet. Nachtrag Manuel 2026-12-07 (Option B): vorher „max
  8/255“ hart — riss an einzelnen Kantenpixeln diskontinuierlicher Stufen
  (Lichterrettung, Dynamik, Drehung; schlechtester Fall 83 von 106 800 Pixeln =
  0,078 %).
- **A55** Entfernen-Texte: „Entfernen“, Name „„name“ aus dem Katalog entfernen“,
  Bestätigung „Aus Katalog entfernen?“ statt Web „Löschen“/„Endgültig löschen?“;
  Test-IDs bleiben die Web-IDs.
- **A56** `Enter` läuft wie im Web durch die Einzeltasten-Sperre (`onImageKey`
  prüft `getSingleKeyShortcutsEnabled` und `isShortcutBlocked` auch für Enter).
- **A57** Bilddateien auf die Bibliothek ziehen → ihre Elternordner werden
  aufgenommen (Gegenstück zum Web-Ablegen = Hochladen); im Editor N3-Verhalten.
- **A58** Groß/Klein je Volume (`volumes.case_insensitive`: Windows, vfat/exfat/
  ntfs unter Linux); Namensvergleiche dort gefaltet in Rust, Unique-Indizes
  bleiben binär; reine Groß/Klein-Umbenennung = Umbenennen der Zeile.
- **A59** Duplikat-Kandidat offline/fehlt ohne Hash → kein Treffer, Datei wird
  kopiert und im Ergebnis eigens gezählt (eine Kopie zu viel verliert nichts).
- **A60** Scroll-Anker bei jeder Neuabfrage (aktive bzw. erste sichtbare Kachel bleibt
  an ihrer Bildschirmposition); Import-/Watcher-Neuabfragen warten während aktiven
  Scrollens bis 2 s.
- **A61** Eigene `.lumen`-/XMP-Schreibvorgänge werden vorher mit erwarteter
  Signatur angemeldet (10 s); der Watcher ignoriert passende Ereignisse.
- **A62** XMP-Einzelheiten: Label-Schreibweise folgt der Datei, sonst Einstellung
  `xmp_label_names` (Standard `"de"`); vorhandenes −1 bleibt bei abgelehnt + 0
  Sternen; Zeitvergleich in ms UTC mit 2 s Toleranz; XMP-Temp-Dateien räumt
  `cleanup_temp` mit. (Die Plan-Aufgabe „an echten Lightroom-/darktable-Dateien
  prüfen“ bleibt und kann den Standard `"de"` begründet ändern.)
- **A63** Kartendateien unter Linux mit `O_NOATIME` öffnen, wenn erlaubt; das
  Anti-Ziel meint Inhalt, Name, mtime, Attribute und neue Dateien, nicht die vom
  System nachgeführte Zugriffszeit (unter Windows nicht vermeidbar ohne
  Schreibrecht).
- **A64** Kachel-Steuerelemente als eigene Widgets, `FOCUSABLE` nur auf der aktiven
  Kachel; egui-Pfeilnavigation per `set_focus_lock_filter` gesperrt.
- **A65** Blättern im Editor überspringt fehlende/offline Bilder mit Ansage; sonst
  N3-Regel „kein Umbruch“.
- **A66** Alle Katalog-Ids `AUTOINCREMENT` (keine Wiederverwendung).
- **A67** Bench-Daten: G6 von lokaler SSD (2 GB) statt tmpfs (Speicherdruck auf
  testbox); G7/G8 auf synthetischem Katalog mit verteilten Werten statt Hardlinks.
- **A68** `CpuBudget` bekommt Kernzahlen injiziert; Ermittlung (sysfs bzw.
  `GetLogicalProcessorInformationEx`) in der App.
- **A69** `shortcut_gate`, `view_prefs`, `selection` kommen schon in N6 nach
  lumen-core (rein, vektortestbar); der gegenteilige Hinweis in
  `lumen-core/src/library/mod.rs:1-6` wird angepasst. Ein Lighttable-Reducer im
  Sinne von CLAUDE.md („kommt mit N7“) entsteht in N6 nicht: Zustand und
  Optimismus leben in der App (`catalog_bridge.rs`).
- **A70** Vorschaubild-Schlüssel zuerst `SHA-256(size ‖ mtime_ns)`, nach fertigem
  Inhalts-Hash umgeschlüsselt (Desktop-Spec: Inhalts-Hash + Edit-Hash). Grund: der
  Hash entsteht im Hintergrund später, Vorschaubilder sollen sofort da sein.
- **A71** Abgleich mit der N7-Spec (die N7-Spec folgt N6, nicht umgekehrt; N7 ist
  am 2026-12-05 nachgezogen): Tabelle heißt `catalog_meta`; `edits.revision` ohne
  Default, erste Zeile 1, „0 = keine Zeile“ wie die Web-API (N7 rechnet mit 0 = neu,
  das passt); keine SQL-Kollation (A49), N7 sortiert Presets in Rust; Katalog unter
  `%LOCALAPPDATA%\Lumen` (A4, nie `%APPDATA%`); fehlende und offline Bilder bleiben
  in jeder Quelle sichtbar (mit Abzeichen). Die N7-Lupe überspringt sie nicht (zeigt
  Cache-Bild und Hinweis, „Bild i von n“ bleibt gleich dem Raster); nur das
  Editor-Blättern überspringt sie (A65).
- **A72** Windows-Watcher: Startkosten des Datei-ID-Caches messen; > 5 s für
  10 000 Dateien → `NoCache`, Umbenennungen dann über `ReadDirectoryChangesW`-Paare
  und Abgleich.
- **A73** G1 gemessen ab `Catalog::open` mit festem Fenster (1600 × 1000, dpr 1,
  Kachel 200); Prozessstart inkl. wgpu als Warnung G1c.
- **A74** (nach O1 = b) Einschalten von „Bewertungen in XMP schreiben“ schreibt
  nichts rückwirkend; Ausschalten verwirft offene XMP-Aufträge. Grund: Ein
  Massen-Schreiben Tausender `.xmp`-Dateien wäre eine überraschende
  Dateisystem-Last und ließe sich nicht zurücknehmen.

## Nachtrag Umsetzung (2026-12-08)

Umgesetzt nach Plan `docs/superpowers/plans/2026-12-05-n6-catalog.md`, Ledger
`docs/superpowers/plans/2026-12-05-n6-ledger.md` (dort je Task „Interfaces as built“,
Tests, Messungen und alle Builder-Rulings mit Begründung). Branch `feat/desktop-n6`,
nicht gepusht; Abnahme als ein Block (O6 = a, Plan Task 24).

### Builder-Rulings des Plans (umgesetzt)

1. **Reihenfolge nach Abhängigkeit**: `util/natural.rs` und `library/query.rs`
   (Referenz für SQL) schon mit dem Schema (Task 3), `sched::CpuBudget` mit dem
   Job-Pool (Task 8), übrige lumen-core-Module in Task 11.
2. **Spike nur zur Bestätigung** (Task 1): keine Messung machte ein hartes Gate
   rechnerisch unerreichbar; Gate-Zahlen unverändert.
3. **App spricht über einen Port**: `lumen::catalog_bridge::CatalogPort`, implementiert
   von `lumen_catalog::Catalog` und `tests/common::FakeCatalog`; kittests der
   Bibliothek gegen den Fake, echte Integration in `tests/library_catalog.rs`.
4. **A51 für alle GPU-Caches**: Vorschaubild-Renders (Editor und Hintergrund) über
   `Developer::render_uncached`, Treffer-/Fehlschlag-Zähler von Masken-Wirkungs-,
   Entrauschen- und Detail-Cache vorher = nachher (Test).
5. **Rauschmodell der Vorschaubilder**: `estimate_noise(&full, 2)` auf dem vollen
   Decode, unverändert an `DevelopParams::with_noise`; der `Developer` skaliert.
6. **XMP-Fixtures synthetisch** im Stil von Lightroom, Bridge und darktable; echte
   Dateien liefert Manuel in der Abnahme (Plan Task 24 Punkt 11), danach Folgecommit.
7. **Quellen-, Filterleiste, Raster und Liste als feste Blöcke**, kein `PanelDesc`;
   Befehle trotzdem über den `CommandBus`.
8. **Ein Lesepfad für Zeilen**: `catalog_bridge::RowCache` (LRU 2 000) ist die einzige
   Quelle in `ui()`; fehlende Zeilen = Platzhalter, Seitenabruf in `logic()`.
9. **Positionsansage** „Bild i von n“ nur bei Pos1/Ende und Hoch/Runter im Raster mit
   `cols > 1`, nie bei Links/Rechts; Lesart von A40 im Ledger (Task 14) bestätigt.
10. **`Catalog::open` asynchron**: statt `open(&CatalogPaths, Notify) -> Result<Catalog,
    OpenError>` gilt `open(paths: CatalogPaths, notify: Notify) -> Catalog` mit Ergebnis
    `CatalogEvent::Opened` bzw. `OpenFailed`; alle Zeitangaben als `at_ms: i64`
    (Millisekunden UTC, wie `Millis` der App).
11. **Tägliche Sicherung beim sauberen Schließen**: höchstens einmal je 24 h
    `VACUUM INTO backups/catalog-v1-<ts>.sqlite` (gleiche Rotation, letzte 3), damit
    „Letzte Sicherung wiederherstellen“ (Abschnitt „Start“ Schritt 6) auch ohne
    Migration etwas anbietet. Gemessen 21,8–22,6 ms bei 10 000 Bildern (Ziel
    < 300 ms). Von Manuel am 2026-12-05 angenommen.
12. **`Enter` in der Bibliothek**: `library_key_action` meldet weiter
    `LibraryKeyAction::Loupe` (vektorgeprüft, unverändert); N6 bildet `Editor` und
    `Loupe` auf `builtin.library.open_editor` ab (A21), N7 bildet `Loupe` auf die Lupe ab.
13. **1600er-Schwelle ≥ 480 Gerätepixel** (das Spec-Beispiel 320 px × 1,5 ergibt
    genau 480; Spec-Stellen in Task 12 korrigiert, `HIRES_MIN_DEVICE_PX`).
14. **Eindeutige Test-IDs**: Banner-Knopf `card-detected-import`, Quellenzeilen
    `source-card-{n}` (0-basiert in Erkennungsreihenfolge); `card-import-open` nur der
    Quellenleisten-Knopf; `ui_ids.rs` prüft Eindeutigkeit.
15. **`lumen_core::formats::{SUPPORTED_EXT, RAW_EXT_COUNT}`** (RAW zuerst, Reihenfolge
    unverändert); die App re-exportiert aus `folder.rs`.
16. **Bibliotheks-Messung ohne Fenster**: `LUMEN_DIAG=library` (`diag_headless.rs`)
    treibt `LumenApp` mit `egui::Context` + `egui_wgpu::Renderer` in eine
    Offscreen-Textur 1600 × 1000 auf `Gpu::headless()` (dasselbe Gerät für
    `ThumbRenderer` und `Developer`), Eingaben skriptgesteuert; `lumen-bench catalog`
    startet das Release-`lumen` je Phase (`LUMEN_DIAG_PHASE`).

### Abweichungen und Entscheidungen während der Umsetzung

Alle mit Begründung im Ledger; die für Nutzer oder Folgemeilensteine wichtigen:

- **Manuels Entscheidungen zu den Gates** (2026-12-07/08, oben in Tabelle und
  „Messung“ eingearbeitet): G6 relativ zu einer Vergleichskopie mit demselben
  SHA-256 im selben Lauf, auf testbox nur Bericht, reference hart (≥ 90 % und
  ≥ 600 MB/s); G8 vor der Importlast gemessen; G9 = C (Frame-Sets `core_p95` und
  `FRAME_EDIT` unter Last, G9e neu); A54 = B (Editor- gegen Hintergrund-Vorschaubild:
  ΔE-Mittel ≤ 1,0 und höchstens 0,1 % Pixel mit Kanalabstand > 8/255); Messregel
  „ruhige testbox“ für Serien (G11 = Option 3).
- **Messmethode G3/G3b** (Review Task 21): G3 zählt nur Kacheln, die ohne Textur
  sichtbar werden (vorausgeladene Kacheln getrennt, nicht als 0 ms); G3b misst jede
  Anforderung vom ersten Frame, in dem das Bild wartet, bis die Textur da ist. Die
  Bestätigung dieser Methode und die Folge für G3 sind offene Fragen an Manuel (Ledger
  „Review Task 21“).
- **G9-Last**: jede G9-Serie läuft fest 120 s mit voll gehaltener Warteschlange;
  gerenderte und vom Scheduler abgelehnte (`ERR_TOO_EXPENSIVE`) Aufträge zählen getrennt.
- **Threads** zusätzlich zur Spec: `lumen-sidecar` (alle `.lumen`-/XMP-Lesezugriffe
  außerhalb von Phase 2, auch der XMP-Abgleich), `lumen-reconcile` (Abgleich-Stapel
  außerhalb des Job-Pools), `lumen-card-scan`, `lumen-card-hash`, `lumen-tmp-clean`,
  `lumen-free-space`, `lumen-photo-root`.
- **Windows**: `canonicalize` liefert `\\?\C:\…`; eigene Schreibvorgänge werden über
  `own_writes::same_key` verglichen. `prepare_restore` öffnet die Temp-Datei mit
  Schreibrecht (`FlushFileBuffers` auf Nur-Lese-Handle = Zugriff verweigert).
  `watcher_start_ms` in der Windows-VM 222 ms für 10 000 Dateien → `RecommendedCache`
  bleibt (A72, kein `NoCache`).
- **Test-IDs**: zusätzliche Desktop-IDs (`catalog-foreign`, `catalog-migration-failed`,
  `library-banner`, `editor-menu-bibliothek`, `source-folder-{id}-toggle` u. a.) in
  `ui/ids.rs`; `web-testids.sh` gleicht die Web-IDs (`data-testid=` und `testId=`) ab.

### Nachtrag Code-Review Runde 2 (2026-12-13)

- **Bekannte Grenze CATB-9 (Ruling G2, 2026-12-13)**: der XMP-Abgleich erkennt eine
  fremde Änderung nur an Name + `xmp_mtime_ns`. Ändert ein anderes Programm die
  `<base>.xmp`, ohne dass sich die mtime ändert (FAT/exFAT mit 2-s-Auflösung,
  `rsync -t`/`cp -p`, Wiederherstellen aus einer Sicherung mit alter mtime), bleibt
  die Änderung unbemerkt, bis sich die mtime ändert. Ein sicherer Fix braucht Größe
  oder Hash je XMP im Katalog, also Schema 002; Schema 001 ist festgeschrieben, und
  jedes XMP je Abgleich zu hashen verbietet CATB-1. Wiedervorlage mit der nächsten
  Schema-Migration (Spalten `xmp_size` und/oder `xmp_sha256`).
- **Verlinkte XMP-Dateien** (R2-CATALOGB-5): eine als Symlink abgelegte `<base>.xmp`
  wird gelesen (Ziel muss eine reguläre Datei sein, kein FIFO, höchstens
  `XMP_MAX_BYTES`), aber nie ersetzt; Schreiben zählt sie als „unerwartet“. Die
  Regel „Symlinks werden nicht verfolgt“ gilt für den Ordner-Durchlauf.
- **Einhängepunkt-Prüfung ohne Dateizugriff** (R2-CATALOGA-1/B-1/B-2): die
  Gerätenummer eines Einhängepunkts kommt unter Linux aus `/proc/self/mountinfo`
  (längster enthaltender Einhängepunkt), nie per `stat` (hängender `hard`-NFS-Mount);
  der Abgleich gibt die Nummer von vor dem Lesen im Apply mit, der Writer vergleicht
  sie mit mountinfo und verlangt, dass der Einhängepunkt noch in der letzten
  Volume-Liste steht.

### Gemessene Zahlen

- **Spike (Plan Task 1, testbox)**: Insert 62 264 Zeilen/s, `walkdir` + `stat` 10 000 Dateien 22 ms,
  Abfrage p95 4,04 ms, Vorschaubild-Pipeline je Bild im Mittel ~40 ms (CR2/CR3 bis 164 ms, kein skaliertes
  JPEG-Dekodieren) → G5-Schätzung 50 s, Raster-Frame p95 1,01 ms. Keine Stop-Regel ausgelöst.
- **Tägliche Sicherung** (`VACUUM INTO`, 10 000 Bilder): 21,8–22,6 ms, 8,7 MB.
- **testbox, 5er-Serie `bench-catalog.sh` (`t21bench13`, ruhig, vor der Korrektur der G3/G3b-Methode)**:
  worst G1 207,57 ms, G2 5,78 ms, G2b 9,91 ms, G4 413,95 ms, G5 57,0 s, G7 5,34 ms, G8 19,70 ms, G9 7,57,
  G9e 8,63, G9b 9,05 ms, G10 18,2 MB, G6-Verhältnis 68,8–112,3 % (Bericht). G11 (`t21bench5`, ruhig) worst:
  `core_p95` 7,68, `edit_p95` 8,56, `heavy_p95` 9,21, `heavy_drag_p95` 5,04, `detail_p95` 9,50,
  `denoise_drag_ms` 11,75, `denoise_proxy_ms` 81,02, bearbeitbar 1 649 ms.
- **Nach der Methodenkorrektur (Review Task 21) und im CI-Lauf von Task 23** (testbox belastet): G3
  435–938 ms bzw. 508 ms, G3b 17–33 ms bzw. 1 278 ms — G3 und G3b rot, offene Fragen an Manuel.
- **Reference (CachyTop, Radeon 680M, Ryzen 7 7735HS, Task 23, zwei Läufe)**: GPU-Gates alle grün
  (`core_p95` 1,18, `edit_p95` 1,60, `heavy_p95` 1,58, `detail_p95` 1,88 ms, bearbeitbar 1 223 ms);
  Katalog G1 135 ms, G2 2,4 ms, G3b 18 ms, G4 321–332 ms, G5 53–59 s, G7 3,6 ms, G8 14 ms, G9/G9e/G9b
  1,9–2,8 ms grün; **G3 302 / 420 ms (< 150) und G6-Verhältnis 72 / 66 % (< 90 %) rot**, G6 absolut
  833 / 747 MB/s (≥ 600) grün.
- **Windows-VM (DX12-WARP)**: 135 Testbinaries, Goldens 76 geprüft / 2 ersetzt (max ΔE pixel 1,661),
  Katalog-Selbsttest `ok`, `watcher_start_ms` 222 ms für 10 000 Dateien (Task 22 Lauf 2; Lauf auf dem
  committeten Stand steht aus).

- **Nach Manuels Entscheidungen 1A/2A/4C/5A (2026-12-09) und G3b = B/A/A3 (2026-12-10/11)**: G3 misst nur
  sichtbar wartende Kacheln (Vorlauf nicht als 0 ms), G3b nur Sprünge außerhalb von Vorlauf und Textur-LRU.
  testbox-Serie `bench-catalog.sh` auf `5a03f94` (ruhig, 2026-12-11): G3 worst 369 ms (< 400), **G3b 34 ms in
  allen Läufen** (< 50; vorher 169–170 ms, nach A 50–51 ms), G2 6,32 ms, G2b 12,27 ms, G1 91 ms, G4 393 ms,
  G5 56,2 s, G7 4,7 ms, G8 21,1 ms, G9/G9e/G9b 7,55/8,62/9,06 ms, G10 18,4 MB; G6-Verhältnis 56–190 % (Bericht).
  Das sind die schlechtesten Werte je Gate nach der Je-Gate-Lesart (Builder-Ruling 14, **nicht von Manuel
  bestätigt**). Das Skript selbst wertet die Serie **rot**: in Lauf 1 war der erste Versuch rot in G3 (459 ms),
  die Wiederholung rot in G4 (2 753 ms, < 2 000) und G8 (731 ms, < 50).
  Diese Serie lief mit einem Bench-Treiber, der in der Scroll- und der G3-Kaltphase in jedem Frame den
  A3-Sprung-Vorlauf auslöste (den Mausrad und Rollbalken nicht bekommen). Behoben in `40fc661`: fortlaufendes
  Scrollen ohne Vorlauf, nur die G3b-Sprünge mit A3. Neue Serie auf `40fc661`: UNGÜLTIG (fremder Slot,
  30 min). Ersatzweise 3 Einzelläufe ohne Vorbedingung (fremder Slot ohne Last, PSI 0 %), alle bestanden:
  G2 6,26–6,29 ms, G3 335–354 ms, G3b 34/34/37 ms, G4 357–365 ms, G8 14–20 ms.
  Windows-VM auf `0270499`: `GESAMT FAILED=0` (1 514 Tests, 135 Binaries), `watcher_start_ms` 222 ms.

Offen bis zur Abnahme: Reference-Katalog-Gate (G3 < 150, G3b < 33, G6) bei freiem Speicher auf CachyTop
(Manuel 3C), echte XMP-Dateien (Builder-Ruling 6), Zweitmeinung (Kontingente erschöpft).
