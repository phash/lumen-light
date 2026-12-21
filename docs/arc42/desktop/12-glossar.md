# 12. Glossar

Begriffe der Desktop-App „Lumen“ (Phase N). Code-Bezeichner in `Schreibmaschinenschrift`. Details zu den
Bausteinen in der [Bausteinsicht](05-bausteinsicht.md), Grenzwerte in
[Kapitel 10](10-qualitaetsanforderungen.md).

## Bild und Entwicklung

| Begriff | Bedeutung |
|---|---|
| **RAW** | Unverarbeitete Sensordaten einer Kamera (z. B. NEF, CR3, RAF). Dekodiert mit LibRaw 0.22.3 (Crate `libraw-sys`, statisch gelinkt). Format wird an Magic Bytes und TIFF-Inhalt erkannt, nicht an der Endung. |
| **Stufen (Preview, Editable, Full)** | Die drei Ereignisse von `open_staged`: `StageEvent::Preview` = kleinste ausreichende eingebettete JPEG-Vorschau, `Editable` = bearbeitbarer Proxy, `Full` = volles Bild aus demselben Decode. `cancel()` oder Drop beendet ohne weitere Stufe. |
| **Proxy** | Verkleinertes Arbeitsbild: `box_downscale` des vollen Decodes auf `proxy_long_edge(display, dpr)`. Grundlage der Live-Bearbeitung. |
| **Ziehbild / Drag-Proxy** | Noch kleineres Renderziel während eines Reglerzugs (`out_drag`). Für Entrauschen eigenes Ziel `Target::DenoiseDrag` mit `min(960, Ziehbild)`. |
| **Develop** | Der Haupt-Render-Pass in `lumen-gpu` (WGSL-Port des Web-Fragment-Shaders `shaders.ts`). Eingang ist `DevelopParams`. |
| **Develop-Variante** | Vorkompilierte Pipeline mit abgeschalteten Stufen per WGSL-`override` (`MASK_STAGE`, `TCA_STAGE`, `LENS_STAGE`, `DETAIL_STAGE`). `Variant::COUNT` = 16, Labels `develop-m{0\|1}-t{0\|1}-l{0\|1}`, mit Detail-Stufe zusätzlich `-d1`. Die Uber-Variante `develop-m1-t1-l1-d1` steht sofort bereit, die übrigen baut der Thread `lumen-pipelines`. |
| **Vorpass** | Pass, der vor Develop läuft und nur bei Cache-Fehlschlag rendert: Entrauschen, Detail-Cache, Masken-Wirkung. |
| **Detail-Cache** | Vorpass-Textur (`Rgba32Float`, Bindung 9) mit `avg4` und `gauss5x5(Y)`, um 2 Texel je Seite erweitert (`DETAIL_BORDER`). Grundlage für Schärfen und lokalen Kontrast. |
| **Masken-Wirkung** | Textur (`Rgba16Float`, Bindung 8) mit `Σ m·local` aller Masken, gerendert im eigenen Pass `mask-effect`. Develop liest sie nur bei gesetztem Flag `MASK_EFFECT`. |
| **Maske (linear, radial)** | Lokale Korrektur als Verlauf oder Ellipse. Höchstens 4 lineare und 4 radiale (`MAX_LINEAR_MASKS`, `MAX_RADIAL_MASKS`). |
| **Starlet** | Wavelet-Zerlegung (5 Stufen, horizontale und vertikale Pässe `denoise-h1..5`/`denoise-v1..5`, dann `denoise-compose`), auf der das Entrauschen in N5 beruht. Koeffizienten werden per Garrote-Schwelle gedämpft; die Faktoren je Stufe rechnet die CPU (`level_uniforms`). |
| **Rauschmodell** | `NoiseModel` aus `estimate_noise(img, 2)`: Rauschhülle je Y/Cb/Cr in 8 Helligkeitsklassen. Erst aus dem Proxy, nach `Full` aus dem vollen Decode; das volle Modell ersetzt das Proxy-Modell, nie umgekehrt. |
| **PV1 / PV2** | Prozessversion 1 und 2 der Tonstufe (Lightroom-Semantik). Edit-State ohne Version = 1, neue Bilder = 2. Der PV1-Block im WGSL ist als insta-Snapshot eingefroren. |
| **Objektivprofil** | Linsenkorrektur (Verzeichnung, TCA = transversale chromatische Aberration, Vignette) aus 18 Profilen (`schemas/lensfun-profiles.json`). Automatik nur für RAW-Quellen beim Öffnen. |
| **Edit-State** | Vollständiger Bearbeitungsstand eines Bildes (Regler, HSL, Kurve, Masken, Crop, Linse). Gleiches Wireformat wie das Web. |
| **Gruppen (Schritte)** | 8 Gruppen `tone/color/hsl/curve/detail/masks/crop/lens` aus `schemas/edit-groups.json`; steuern, welche Teile ein Preset anwendet. |

## Dateien und Speicherorte

| Begriff | Bedeutung |
|---|---|
| **Begleitdatei (`.lumen`)** | `<exakter Dateiname>.lumen` neben dem Foto, z. B. `DSC_0001.NEF.lumen`. Enthält `lumenSidecar: 1`, `writer`, `savedAt`, `image` (mit SHA-256-`fingerprint`) und `editState`. Schema `schemas/lumen-sidecar.schema.json`. Autosave entprellt 1 200 ms, nie beim bloßen Öffnen. |
| **Ausweichordner** | `<data_dir>/sidecars/<32 hex>.lumen`. Ziel der Begleitdatei, wenn der Bildordner nicht beschreibbar ist. Bei zwei Dateien gewinnt der neuere `savedAt`, bei Gleichstand die Datei neben dem Foto. |
| **XMP** | Fremdes Metadatenformat. Lesen immer; Schreiben nur `xmp:Rating` und `xmp:Label` nach `<base>.xmp`, nie andere Felder (O1 = b). |
| **Fotowurzel** | Zielordner des Kamera-Imports; Kopien landen unter `<Fotowurzel>/JJJJ/JJJJ-MM-TT/`. |

## Katalog und Bibliothek

| Begriff | Bedeutung |
|---|---|
| **Katalog** | SQLite-Datenbank `data_dir()/catalog.sqlite` (Crate `lumen-catalog`) mit Bildern, Metadaten, Edits, Presets. `application_id` 0x4C554D4E, WAL. Exklusive Sperre `catalog.lock`. Vor jeder Migration entsteht eine Sicherung unter `backups/` (die letzten 3). Einziger Schreiber ist der Thread `lumen-catalog-w`. |
| **Referenz-Import** | Import, der Bilder an ihrem Ort lässt und nur im Katalog verzeichnet. |
| **Kamera-Import** | Kopier-Import von einer Karte nach `<Fotowurzel>/…`, mit SHA-256 im selben Durchgang, Temp-Name, `fsync`, `rename`. |
| **Karte** | Erkanntes Wechselmedium einer Kamera. Auf der Karte wird nie geschrieben (A47). Kartenwurzeln kommen nur aus dem Katalog. In Tests ersetzt `LUMEN_CARD_ROOTS` die Erkennung. |
| **Volume (online/offline)** | Laufwerk, auf dem Bilder liegen. Ausgehängt heißt offline, nie „fehlt“. Dateien auf `Removable`/`Network` werden nie per mmap gelesen. |
| **Vorschaubild-Cache** | Getrennter Cache `cache_dir()/thumbs.sqlite` (400 px) plus `thumbs/…-1600.jpg` bei Bedarf. Unbearbeitete RAWs bekommen die eingebettete Kamera-Vorschau, nie einen eigenen Render (O5 = a). |
| **Tombstone** | Eintrag in `preset_builtin_tombstones`: ein gelöschtes Default-Preset bleibt gelöscht und wird beim Nachtragen neuer Defaults nicht wieder angelegt. |
| **Default-Presets** | 20 mitgelieferte Presets, beim ersten Katalogstart angelegt. Geänderte Defaults werden nie überschrieben. |
| **Preset-YAML** | Austauschformat für Presets (`lumenProfile: 1`), kompatibel zum Web-Export. |
| **Batch-Apply** | Anwenden eines Presets auf mehrere Bilder in einer Katalog-Transaktion (`batch::apply_batch`), danach Begleitdateien und Vorschauen. |
| **Batch-Undo** | Rückgängig der letzten Preset-Anwendung (O3 = b). Datensatz in `batch_undo`/`batch_undo_items` aus derselben Transaktion; Toast „Rückgängig“ für 8 s und Menüeintrag. |

## Lupe und Ansicht

| Begriff | Bedeutung |
|---|---|
| **Lupe** | Vollbildansicht zum Sichten und Schärfe-Prüfen aus der Bibliothek, mit Blättern, Bewerten und 1:1-Zoom (N7). |
| **Vergleich** | Zwei Bilder nebeneinander, Bewertung je Bild. |
| **Sofortbild** | Das beste sofort vorhandene Bild in der Lupe (Vorschaubild-Cache oder eingebettete Vorschau), bis das live aus dem aktuellen Edit-State entwickelte Bild (Live-Bild) es ersetzt. |
| **Vorab-Entwickeln (Prefetch)** | Entwickeln des Nachbarbildes in der Lupe vor dem Blättern; Gate `prefetch_render_ms`. |
| **1:1-Zoom / Zoom-Kachel** | Ausschnitt in voller Auflösung aus dem `Full`-Bild, gerendert als Kachel. |
| **„Vorschau“ (Editor)** | Kennzeichnung im Editor ab 100 % Zoom, wenn er nur vergrößerte Proxy-Pixel zeigt (`editor-zoom-preview`). Echte Pixel zeigt die Lupe 1:1. |
| **Schärfe-Overlay** | Anzeige in der Lupe als Kanten oder Heatmap (`OverlayMode { Edges, Heatmap }`), aus einer CPU-Schärfemessung (`measure`). |
| **Scope** | Gültigkeitsbereich einer Taste: `Global`, `Editor`, `Library`, `Loupe`, `Compare` (die letzten zwei seit N7). Eine Bindung gilt für eine `ScopeSet` (Bitmaske, `keys.rs`). |
| **Smart-Suggestion** | Vorschlag eines Genre-Presets nach dem ersten Render: Statistik des entwickelten Bildes (verkleinerter Readback) plus Brennweite, `suggest_genre` im Kurzläufer `lumen-suggest`; Banner `preset-suggestion`. |

## Architektur und Laufzeit

| Begriff | Bedeutung |
|---|---|
| **`logic()` / `ui()`** | Getrennte Phasen der egui-App: Arbeit nur in `logic()`, `ui()` zeichnet nur. Hintergrundarbeit hängt nie an `ui()`. |
| **CommandBus** | Zentrale Befehlsverteilung (`commands.rs`). Jede Aktion läuft als `builtin.*`-Befehl, egal ob Knopf, Menü oder Taste. |
| **GpuScheduler** | Tor für Hintergrund-Submits auf die GPU (Vorschaubilder, Export). Lehnt zu teure Aufträge mit `ERR_TOO_EXPENSIVE` ab, damit der Editor flüssig bleibt. |
| **ThumbRenderer** | Hintergrund-Renderer für entwickelte Vorschaubilder hinter dem `GpuScheduler` (Thread `lumen-thumb-gpu`). |
| **Kachel-Render (Export)** | `ExportRenderer` rendert in Kacheln (Start 1 024, Halbieren bei Speichermangel) mit 64 Texel Rand (`EXPORT_TILE_BORDER`). |

## Entwicklung und Qualitätssicherung

| Begriff | Bedeutung |
|---|---|
| **Phase N (N0–N11)** | Meilensteine der Desktop-App: N0 Spike, N1 `lumen-core`, N2 RAW + GPU, N3 Editor-UI, N4 Geometrie/Masken, N5 Detail, N6 Katalog, N7 Lupe/Presets, N8 Export, N9 `lumen-net` + Server-Umbau, N10 Paketierung, N11 Workflow (Lumen-Ordner, Schärfe prüfen, Installationsart). Mit N9 wandern die gemeinsamen Schemas nach `schemas/` (Web-Abschaltung). |
| **Spike** | Wegwerf-Versuch zur Klärung eines Risikos (N0: S1–S5; später `spikes/n5-denoise`, `spikes/n8-noise`). Nicht in `make ci`. |
| **Spec / Plan / Ledger** | Design-Dokument je Phase (`docs/superpowers/specs/`), Umsetzungsplan in Tasks und laufendes Protokoll mit Messwerten, Rulings und „Interfaces as built“ (`docs/superpowers/plans/`). |
| **Ruling** | Protokollierte Entscheidung mit Begründung („why“) und Folgen („cost if wrong“), von Manuel oder im Ablauf getroffen. |
| **Gate** | Automatische Grenzprüfung, meist in `lumen-bench --gate testbox\|reference` bzw. `lumen-bench catalog`. Exit 1 bei verfehlter harter Grenze. |
| **testbox / reference** | Messprofile: CI-Rechner im LAN (UHD 630) bzw. Zielrechner mit den Spec-Werten. |
| **Frame-Set** | Fester Parametersatz für Frame-Messungen (`frame_sets`, z. B. `frame_edit`, `heavy`, `detail`). |
| **Serie** | 5 Gate-Läufe auf ruhiger testbox (`bench5.sh`, `bench-catalog.sh`), gewertet nach dem schlechtesten Lauf. |
| **Golden** | Look-Referenzbild aus dem WebGL-Renderer (`tests-fixtures/goldens/`), gegen das `lumen-gpu` mit max 2/255 geprüft wird. |
| **Vektor (Referenzvektor)** | JSON-Fixture, die die echten TypeScript-Funktionen erzeugen (`frontend/scripts/vectors/`). Rust-Tests in `lumen-core` müssen sie reproduzieren. Der TS-Code ist das Orakel. |
| **Korpus** | Sammlung echter RAW-Testdateien (`tests-fixtures/raw-samples`). Mit `LUMEN_REQUIRE_FIXTURES=1` Pflicht, sonst gezählter SKIP. |
| **Selbsttest** | `lumen --selftest` bzw. `--selftest-catalog`: Funktionsprüfung im echten Programm, vor allem in der Windows-VM. |
| **WARP** | Software-Rasterizer von DX12 in der Windows-VM ohne GPU. Nur Funktionsprüfung, keine Leistung. |
| **Abnahme** | Handprüfung einer Phase durch Manuel nach Checkliste im Ledger. |
