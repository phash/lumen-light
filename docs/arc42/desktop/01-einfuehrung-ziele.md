# 1. Einführung und Ziele

Lumen Desktop ist die native RAW-Entwickler-App von Lumen. Sie ist komplett in Rust geschrieben
(egui 0.37 und wgpu 30) und liegt als eigener Cargo-Workspace in `desktop/` im Repo `lumen-light`.
Sie löst den Web-Editor von Lumen · light ab. Projektverantwortlicher ist Manuel.

Grundlage: [Spec Desktop-App](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md),
[Roadmap Phase N](../../06-roadmap.md).

## 1.1 Aufgabenstellung

### Warum

Der Web-Ansatz trägt nicht. Ein RAW (25–60 MB) muss erst hochgeladen werden, bevor man es sieht.
Das macht Sichten und Bearbeiten eines Shootings zäh. Lumen wird deshalb eine Desktop-App für Linux
und Windows. Die Bilder bleiben auf der eigenen Platte. Vorgabe von Manuel: Unter Linux muss die App
sehr performant sein. Deshalb fiel die Wahl auf egui + wgpu statt Tauri/WebView (Ansatz C der Spec).

### Was die App leistet

Lumen Desktop ist eine Lightroom-Alternative für einen Nutzer, lokal und ohne Cloud:

- **Katalog wie Lightroom Classic**: ein zentraler SQLite-Katalog (`catalog.sqlite`) mit
  Referenz-Import (Dateien werden nur referenziert, nie kopiert oder verändert), Kamera-Import von der
  Speicherkarte in Datumsordner, Watcher und Abgleich, Vorschaubild-Cache.
  Siehe [Spec N6](../../superpowers/specs/2026-12-05-n6-catalog-design.md).
- **Bibliothek**: Raster und Liste, Sterne 0–5, Farblabels, Markierung, Filter und Sortierung,
  Lupe, Vergleich zweier Bilder, 1:1-Zoom, Schärfe-Overlay, Lightroom-Tasten.
  Siehe [Spec N7](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md).
- **Editor** mit Parität zum Web-Editor: Grundregler, Prozessversionen PV1/PV2, HSL, Tonkurve,
  Crop und Begradigen, Linse/TCA/Vignette, je 4 lineare und 4 radiale Masken, Lichterrettung,
  Schärfen, lokaler Kontrast, Entrauschen, Undo/Redo, Bypass, Vergleichs-Split.
  Siehe [Spec N3](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md),
  [Spec N4](../../superpowers/specs/2026-12-01-n4-geometry-masks-design.md),
  [Spec N5](../../superpowers/specs/2026-12-04-n5-detail-design.md).
- **Begleitdateien `.lumen`**: Der Bearbeitungsstand liegt als `<exakter Dateiname>.lumen` neben dem
  Foto (z. B. `DSC_0001.NEF.lumen`), Formatkennung `lumenSidecar: 1`. Ist der Ordner nicht
  beschreibbar, landet die Datei still im Ausweichordner der App. Autosave ohne Speichern-Knopf.
- **Presets**: 20 mitgelieferte Default-Presets, eigene Presets im Katalog, YAML-Import und -Export
  (`lumenProfile: 1`), Batch-Apply mit den 8 Schritt-Gruppen aus `edit-groups.json`.
- **Export**: JPEG, PNG und 16-bit-TIFF in voller Auflösung, auch als Stapel, über dieselbe
  GPU-Pipeline wie die Vorschau. Siehe [Spec N8](../../superpowers/specs/2026-12-11-n8-export-design.md).

- **Marketplace (N9)**: Presets anderer lesen und herunterladen ohne Konto; mit optionalem Konto
  (Anmeldung im System-Browser, Token im Schlüsselbund) eigene Presets veröffentlichen, zurückziehen
  und fremde melden. Crate `lumen-net`, Netz nur auf Zutun des Nutzers. Siehe
  [Spec N9](../../superpowers/specs/2026-12-18-n9-marketplace-net-design.md).

- **Workflow (N11):** Katalog und Vorschaubilder in einem frei wählbaren Lumen-Ordner (auch auf
  einer zweiten Platte, mit Verschieben), Schärfe-Prüfung als Hintergrundlauf mit Filter
  „Schärfe“, Lupe und Vergleich unter der Menüleiste, Windows-Installer für einen oder alle Benutzer.
  Siehe [Spec N11](../../superpowers/specs/2026-12-20-n11-workflow-design.md).

Noch nicht umgesetzt: Feedback aus der App.

### Nicht-Ziele (v1)

- Keine Cloud-Synchronisation von Bildern, Edits oder Katalog. Kein Konto außer zum Teilen.
- Keine macOS-Version.
- Keine Stichwörter, Alben, Sammlungen, EXIF-Suche, virtuellen Kopien.
- Kein Import eines Lightroom-Katalogs.
- Keine Gesichtserkennung in v1.
- Keine Web-Version des Editors mehr; der Web-Editor wird abgelöst.
- Kein eigenes Demosaic und kein neuer Look (PV3).

### Anti-Ziele

Diese Fälle gelten als Fehlschlag, auch wenn die App technisch läuft:

- Die App ist unter Linux spürbar träge.
- Bestehende Presets sehen anders aus als im Web-Editor.
- Die App ändert Original-RAWs. Originale werden nie geschrieben.
- Die App funkt ohne Zutun nach Hause.
- Man braucht ein Konto, um die App zu benutzen.

### Stand

Phase N ist in Meilensteine geschnitten. N0 (Spike) bis N9 (Marketplace) sind umgesetzt, die Abnahmen
liegen teils noch bei Manuel. Der neueste Stand ist der Branch `feat/n9-marketplace`.

| Meilenstein | Inhalt |
|---|---|
| N0 | Spike, Go/No-Go, Golden-Generator, Workspace |
| N1 | `lumen-core`: reine Module aus dem TS-Code portiert, Referenzvektoren |
| N2 | `lumen-raw` + `lumen-gpu`: Decode in Stufen, Proxy, PV1/PV2, Goldens |
| N3 | Editor-UI, Begleitdatei `.lumen` (`lumen-sidecar`) |
| N4 | Geometrie und Masken |
| N5 | Detail: Lichterrettung, Schärfen, lokaler Kontrast, Entrauschen |
| N6 | `lumen-catalog`: Katalog, Import, Kamera-Import, Watcher, XMP, Bibliothek |
| N7 | Lupe, Vergleich, 1:1-Zoom, lokale Presets, YAML, Batch-Apply |
| N8 | `lumen-export`: JPEG/PNG/TIFF16, Kachel-Render, Stapel |
| N9 | `lumen-net`: Marketplace, Login, Veröffentlichen; Server nur noch Marketplace und App-Download |
| N10 | Paketierung (AppImage, `.deb`, NSIS-Setup, PKGBUILD), Onboarding, Update-Hinweis; Publish offen |
| N11 | Installer „Nur für mich“/„Für alle“, frei wählbarer Lumen-Ordner (Verschieben), Lupe unter der Menüleiste, Schärfe prüfen mit Filter |

## 1.2 Qualitätsziele

Die fünf wichtigsten Qualitätsziele, nach Priorität. Die Grenzwerte sind harte Gates in
`lumen-bench --gate` bzw. in den Tests; Details in [Qualitätsanforderungen](10-qualitaetsanforderungen.md).

| # | Qualitätsziel | Bedeutung | Messgröße |
|---|---|---|---|
| 1 | Reaktionszeit unter Linux | Regler, Öffnen und Raster fühlen sich sofort an | `core_p95` < 8 ms GPU-Zeit je Frame (testbox und reference). Öffnen Z6III-NEF: Vorschau 300 ms (testbox) / 150 ms (reference), bearbeitbar 2 000 ms / 1 250 ms, voll 3 000 ms / 1 500 ms |
| 2 | Look-Gleichheit mit dem Web-Editor | Presets sehen gleich aus wie im Web | Goldens aus dem WebGL-Renderer, Toleranz max. 2/255; ΔE2000 < 1 im Mittel pro Bild; 76 Vergleiche grün |
| 3 | Unversehrtheit der Daten | Originale und Speicherkarte werden nie verändert, kein halber Stand | Originale nie geschrieben, auf der Karte nichts geschrieben; Kamera-Import kopiert mit SHA-256 über Temp-Datei, `fsync` und `rename`; Katalog wird nie ohne Sicherung migriert |
| 4 | Lokalität und Privatsphäre | Alles läuft ohne Netz und ohne Konto | Keine Netzwerkverbindung ohne Zutun des Nutzers; einziger Netz-Baustein `lumen-net` (N9), Thread erst beim ersten Auftrag |
| 5 | Prüfbarkeit und Portabilität | Jeder Stand ist automatisch prüfbar, auf Linux und Windows | `make -C desktop ci` (fmt, clippy `-D warnings`, test, deny) grün; Windows-VM `GESAMT FAILED=0`; kittest-Test-IDs = Web-`data-testid` (`tests/ui_ids.rs`) |

## 1.3 Stakeholder

| Rolle | Wer | Erwartung |
|---|---|---|
| Projektverantwortlicher, Abnahme | Manuel | Entscheidet Rulings und offene Fragen, nimmt Meilensteine ab, legt Grenzwerte fest |
| Nutzer | Manuel (einziger Nutzer, Fotograf mit Nikon Z6III) | Schnelles Sichten und Bearbeiten ganzer Shootings, lokal, ohne Upload |
| Entwicklung | Claude-Sitzungen nach Plan und Ledger | Klare Specs, Pläne mit Tasks, Ledger mit „Interfaces as built“ |
| Web-App Lumen · light | Backend und Frontend im selben Repo | Gemeinsame Formate bleiben kompatibel (Edit-State, Presets, YAML, `edit-groups.json`) |
| Künftige Plugin-Autoren | noch keine | Stabile Plugin-Schnittstellen (`lumen-plugin-manifest`, `lumen-plugin-api`), siehe [Plugin-Spec](../../superpowers/specs/2026-11-28-plugin-system-design.md) |
