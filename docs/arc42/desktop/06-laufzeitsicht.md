# 6. Laufzeitsicht

Dieses Kapitel zeigt acht typische Abläufe der Desktop-App zur Laufzeit, dazu den Start mit dem
Öffnen des Katalogs, den Fehlerfall „Grafikgerät verloren“ und seit N11 den Lumen-Ordner (Start ohne
Ordner, Verschieben) und den Schärfe-Lauf. Jedes Szenario hat ein
Sequenzdiagramm und eine kurze Erklärung. Die Bausteine selbst beschreibt die
[Bausteinsicht](05-bausteinsicht.md), die Gründe für die Thread-Aufteilung stehen in den
[Architekturentscheidungen](09-architekturentscheidungen.md), die Zeitgrenzen in den
[Qualitätsanforderungen](10-qualitaetsanforderungen.md).

## Grundregeln für alle Szenarien

- **Ein UI-Thread.** eframe ruft `logic()` und `ui()` auf. Arbeit passiert nur in `logic()`, `ui()`
  zeichnet nur. Es gibt genau einen `Developer` auf dem UI-Thread; gerendert wird nur bei `dirty`.
- **Hintergrund über Kanäle.** Threads liefern Ergebnisse über Kanäle und wecken die App per
  Weckruf. Die App spricht mit dem Katalog nur über `Catalog::poll()` aus `logic()` und den Port
  `catalog_bridge::CatalogPort`.
- **Ein Schreiber im Katalog.** Alle Schreibzugriffe auf `catalog.sqlite` laufen über den Thread
  `lumen-catalog-w`. Lesen läuft über `lumen-catalog-read`.
- **Hintergrund-GPU über das Tor.** Vorschaubilder (`lumen-thumb-gpu`) und Export (`lumen-export`)
  reichen GPU-Arbeit nur über den `GpuScheduler` ein. Der interaktive Pfad (Editor, Lupe) reicht
  direkt auf dem UI-Thread ein. Das Warten auf die GPU passiert im Hintergrund-Thread, nie auf dem
  UI-Thread.
- **Generationen.** Jede Bild-Ladung bekommt eine Generation. Ergebnisse alter Generationen fallen
  weg.

Thread-Namen in diesem Kapitel stammen aus dem Code (`std::thread::Builder::name`).

| Thread | Ort im Code | Szenarien |
|---|---|---|
| `lumen-open` | `lumen-raw/src/staged.rs` | 1, 5 |
| `lumen-hash` | `lumen-raw/src/staged.rs` | 1, 8 |
| `lumen-prepare` | `app/lumen/src/loader.rs` | 1, 2 |
| `lumen-pipelines` | `lumen-gpu/src/pipeline.rs` | 1, 2 |
| `lumen-io` | `app/lumen/src/io_worker.rs` | 1, 6, 8 |
| `lumen-catalog-w`, `lumen-catalog-read` | `lumen-catalog` | 3, 4, 5, 6, 8, 9 |
| `lumen-import-<job>`, `lumen-job-<i>`, `lumen-import-resume`, `lumen-hash-job` | `lumen-catalog/src/jobs.rs` | 3 |
| `lumen-watch`, `lumen-reconcile`, `lumen-sidecar` | `lumen-catalog/src/jobs.rs` | 3, 8 |
| `lumen-card-scan`, `lumen-card-copy`, `lumen-card-hash` | `lumen-catalog/src/jobs.rs`, `card_import.rs` | 4 |
| `lumen-volumes` | `lumen-catalog` | 4, 9 |
| `lumen-loupe-open`, `lumen-loupe-prep`, `lumen-loupe-sharp` | `app/lumen/src/loupe/` | 5 |
| `lumen-thumb-io-<i>` | App | 5 |
| `lumen-thumb-gpu` | `lumen-gpu/src/thumb.rs` | 6 |
| `lumen-export`, `lumen-export-decode` | `app/lumen/src/export_worker.rs` | 7 |
| `lumen-net`, `lumen-net-login`, `lumen-net-browser` | `lumen-net/src/worker.rs`, `loopback.rs`, `browser.rs` | – (N9) |
| `lumen-mkt-img` | `app/lumen/src/marketplace/previews.rs` | – (N9) |
| `lumen-dir-check`, `lumen-dir-move`, `lumen-dir-clean` | `app/lumen/src/app.rs` | 11 (N11) |
| `lumen-sharp-batch` | `app/lumen/src/sharp_batch.rs` | 12 (N11) |

## 6.1 Bild öffnen im Editor

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant IO as lumen-io
    participant Open as lumen-open
    participant Hash as lumen-hash
    participant Prep as lumen-prepare
    participant GPU as Developer (UI-Thread)

    UI->>UI: neue Generation, reset_for_new_image
    UI->>Open: Loader startet open_staged(pfad, OpenOptions)
    UI->>IO: IoJob::Load (Begleitdatei suchen und lesen)
    Note over UI: GpuScheduler.set_foreground_decode(true)
    Open->>Open: read_all, Format per Magic Bytes
    Open->>Hash: SHA-256 über Dateiinhalt
    Open-->>UI: StageEvent::FileSize
    Open-->>UI: StageEvent::Preview (eingebettetes JPEG)
    UI->>Prep: PrepareJob::Preview
    Prep-->>UI: hochgeladene Vorschau
    IO-->>UI: Begleitdatei (Ok, Missing, Newer, Corrupt …)
    Open->>Open: voller Decode, box_downscale
    Open-->>UI: StageEvent::Editable (Proxy, format)
    UI->>Prep: PrepareJob::Proxy (estimate_noise auf Proxy, Upload)
    Prep-->>UI: Proxy-Quelle + Proxy-Rauschmodell
    UI->>UI: dirty = true
    UI->>GPU: render(Target::Full, DevelopParams)
    Hash-->>UI: StageEvent::Fingerprint
    Open-->>UI: StageEvent::Full (gleiche Pixel)
    UI->>Prep: PrepareJob::Noise (voller Decode)
    Prep-->>UI: volles Rauschmodell
    UI->>UI: Modell ersetzen, dirty nur bei aktivem Entrauschen
    UI->>GPU: render(Target::Full, …)
```

**Ablauf.** `open_staged` startet einen eigenen Thread `lumen-open`. Er liefert drei Stufen:
`Preview` (kleinste ausreichende eingebettete JPEG-Vorschau), `Editable` (Proxy aus
`box_downscale` des vollen Decodes) und `Full` (dieselben Pixel in voller Größe). Daneben rechnet
`lumen-hash` den SHA-256 der Datei; er ist kein Endereignis und kann vor oder nach `Editable` kommen.
Das Hochladen erledigt `lumen-prepare`. Dort schätzt `PrepareJob::Proxy` auch das Rauschmodell auf
dem Proxy (`estimate_noise(proxy, 2)`), das zählt in `editable_ms`.

**Rauschmodell.** Nach `Full` reiht der Loader selbst `PrepareJob::Noise` ein. Das volle Modell
ersetzt das Proxy-Modell, nie umgekehrt. Ein Modell einer alten Generation wird verworfen.

**Render nur bei `dirty`.** `render()` kehrt sofort zurück, wenn nichts schmutzig ist. Gleiches
Ziel und gleiche Parameter wie beim letzten Render überspringen den Render ebenfalls.

**Begleitdatei und Pipelines.** Die `.lumen`-Datei liest `lumen-io`. Eine vorhandene Begleitdatei
gewinnt gegen die Objektivprofil-Automatik; diese greift nur für `SourceFormat::Raw(_)`. Bloßes
Öffnen schreibt nie. `Developer::new` baut nur die Uber-Variante. Die übrigen Develop-Varianten baut
`lumen-pipelines` im Hintergrund; bis dahin rendert die Uber-Variante.

**Abbruch.** Ein Bildwechsel ruft `cancel()` auf. Der Loader hält höchstens einen aktiven und einen
auslaufenden Decode; es zählt nur die zuletzt gewünschte Ladung.

## 6.2 Regler ziehen

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant UI as UI-Thread (logic)
    participant Sched as GpuScheduler
    participant Dev as Developer
    participant Cache as LRU-Caches (2 Einträge)

    User->>UI: Ziehen am Regler beginnt
    UI->>Sched: on_interaction (Pause 250 ms)
    UI->>UI: drag = true, drag_denoise je nach Regler
    loop je Frame mit Änderung
        UI->>UI: dirty = true
        UI->>Dev: render(Target::Drag bzw. Target::DenoiseDrag)
        Dev->>Dev: Variante passend zu Masken/TCA/Linse/Detail
        Dev->>Cache: Entrauschen, Detail-Cache, Masken-Wirkung nachschlagen
        alt Cache-Treffer
            Cache-->>Dev: vorhandene Textur
        else Cache-Fehlschlag
            Dev->>Dev: Vorpass (denoise, detail-cache, mask-effect)
        end
        Dev->>Dev: develop-Pass
        Dev-->>UI: Ausgabe im Ziehbild
    end
    User->>UI: loslassen
    UI->>UI: drag = false, dirty = true
    UI->>Dev: render(Target::Full)
```

**Ziele.** Beim Ziehen rendert der Editor in das kleinere Ziehbild `Target::Drag`. An den drei
Entrauschen-Reglern rendert er `Target::DenoiseDrag` mit langer Kante `min(960, Ziehbild)`
(`DENOISE_DRAG_MAX_EDGE`). Ist dieses nicht kleiner als das Ziehbild, gibt es keine eigene Textur,
und es gilt der Rückfall `Drag` → `Full`. Nach dem Loslassen rendert der Editor wieder
`Target::Full`. `drag_denoise` wird mit jeder Geste zurückgesetzt.

**Vorpässe und Caches.** Vorpässe laufen synchron im Render-Encoder und nur bei
Cache-Fehlschlag: `denoise-h1..5`/`denoise-v1..5`/`denoise-compose` → `detail-cache` →
`mask-effect` → `develop`. Entrauschen, Detail-Cache und Masken-Wirkung haben je einen LRU mit zwei
Einträgen (Proxy und ein Ziehbild). Linse und Vignette lösen keinen Masken-Pass aus. Stufen sind
erst ab `> 0.001` aktiv; Regler 0 bedeutet kein Pass.

**Varianten.** Develop gibt es in 16 Varianten (`Variant::COUNT`), gewählt über die
Override-Bits für Masken, TCA, Linse und Detail. So zahlt ein Frame nur für die Stufen, die aktiv
sind.

**Hintergrund.** Jede interaktive Änderung meldet `on_interaction` an den `GpuScheduler`. Danach
pausieren Hintergrund-Submits `PAUSE_AFTER_INTERACTION_MS` = 250 ms. Die harten Frame-Grenzen
stehen in den [Qualitätsanforderungen](10-qualitaetsanforderungen.md).

## 6.3 Referenz-Import, Watcher und Abgleich

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant Ctl as lumen-import-JOB
    participant W as lumen-catalog-w
    participant Pool as lumen-job-i (Pool)
    participant HJ as lumen-hash-job
    participant SC as lumen-sidecar
    participant Watch as lumen-watch
    participant Rec as lumen-reconcile

    UI->>Ctl: Catalog::import_folder(ordner)
    Note over Ctl: Phase 1 Durchlaufen
    Ctl->>W: Ordner- und Bildzeilen (Bündel 256, meta_state=pending)
    W-->>UI: ImagesAdded (Platzhalter im Raster)
    Ctl->>Pool: Phase-2-Aufträge
    UI->>Pool: Catalog::prioritize(sichtbare IDs)
    Pool->>Pool: read_meta, eingebettete Vorschau 400, .lumen, XMP
    Pool-->>Ctl: Ergebnisse (Kanal)
    Ctl->>W: CatalogCmd::StoreMeta (je 256 Bilder bzw. 50 ms)
    W-->>UI: ImagesChanged (Kacheln)
    Ctl->>SC: SidecarTask::Orphans (nach Phase 2)
    HJ->>W: content_sha256 (Phase 3, niedrigste Priorität)
    Note over Watch: notify-Debouncer 750 ms
    Watch->>Watch: Ereignis auf überwachter Wurzel
    alt .lumen/.xmp und OwnWrites::is_own
        Watch->>Watch: eigenes Schreiben, kein Abgleich
    else .lumen oder .xmp fremd
        Watch->>SC: SidecarTask::Check bzw. CheckXmp
    else Umbenennen mit altem und neuem Pfad
        Watch->>W: Zeile bzw. Teilbaum umhängen
    else Bilddatei oder Ordner
        Watch->>Rec: Abgleichsauftrag je Ordner
        Rec->>Rec: Verzeichnis lesen, diff gegen Katalog
        Rec->>W: Änderungen anwenden (fehlt, neu, geändert)
        Rec->>W: insert_from_watcher (DO NOTHING)
    end
```

**Drei Phasen.** Der Steuer-Thread `lumen-import-<job>` durchläuft den Ordner selbst (Phase 1) und
schreibt Zeilen in Bündeln zu 256 über den Writer. Phase 2 läuft im Pool `lumen-job-<i>`, Größe aus
`CpuBudget`. Sichtbare Kacheln kommen zuerst dran (`Catalog::prioritize`). Die Pool-Threads sprechen
nicht mit dem Writer: Der Steuer-Thread sammelt ihre Ergebnisse über einen Kanal und schickt sie
gebündelt als `CatalogCmd::StoreMeta`. Nach Phase 2 meldet er die in Phase 1 gefundenen
`.lumen`-Dateien als `SidecarTask::Orphans` an `lumen-sidecar`. Phase 3 ist der
Dauer-Job `lumen-hash-job`. Er pausiert während eines Imports. Offene `pending`-Zeilen setzt nach
dem Start `lumen-import-resume` fort.

**Watcher.** `lumen-watch` überwacht Katalog-Wurzeln auf eingehängten `fixed`-Volumes, nie Karten,
Wechseldatenträger oder Netz. Ereignisse ändern nie direkt Zeilen. Sie werden zu
Abgleichsaufträgen je Ordner für `lumen-reconcile`. Eine Ausnahme ist Umbenennen mit altem und neuem
Pfad: Der Writer hängt die Zeile um; ID, Meta und Edit bleiben. `.lumen-tmp-*` und Export-Unterordner
ignoriert der Watcher.

**Abgleich.** `lumen-reconcile` liest Verzeichnisse nie auf dem Writer. Er vergleicht Namen,
Größe und mtime mit dem Katalog und wendet die Änderungen über den Writer an. „Fehlt“ gilt nur auf
eingehängten Volumes; offline ist nie „fehlt“. Neue Dateien, deren Größe einem fehlenden Bild mit
bekanntem Hash gleicht, werden gehasht. Bei gleichem Hash hängt der Abgleich das fehlende Bild um.
Bei Wurzeln ohne gesunden Watcher gleicht die App beim Fokus ab, höchstens alle 60 s.

## 6.4 Kamera-Import

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant Vol as lumen-volumes
    participant UI as UI-Thread (logic)
    participant Scan as lumen-card-scan
    participant Copy as lumen-card-copy
    participant CH as lumen-card-hash
    participant FS as Zielordner
    participant W as lumen-catalog-w

    Vol-->>UI: Karte erkannt (DCIM/ in der Wurzel)
    UI->>User: Banner card-detected
    User->>UI: Importieren …
    UI->>Scan: Catalog::card_scan(karte, ziel)
    Scan->>Scan: Kopf-Leser je Datei (nur read, kein mmap)
    Scan-->>UI: CardScan (Gruppen je Aufnahmetag)
    User->>UI: Tage wählen, card-import-start
    UI->>Copy: Catalog::card_import(plan)
    loop je Datei, sortiert nach Aufnahmezeit
        Copy->>W: Duplikat-Kandidaten (Größe, Name)
        opt Kandidaten vorhanden
            Copy->>Copy: SHA-256 der Kartendatei vergleichen
        end
        Copy->>FS: .lumen-tmp-16hex-name (create_new)
        loop je Puffer 4 MiB
            Copy->>FS: schreiben
            Copy->>CH: derselbe Puffer
        end
        Copy->>FS: sync_all, mtime der Quelle
        Copy->>CH: HashMsg::Finish
        CH-->>Copy: SHA-256
        Copy->>FS: rename_noreplace auf Endnamen
        Copy->>FS: Verzeichnis-fsync (Linux)
        Copy->>W: Importer-Upsert (content_sha256, hash_state=done)
        W-->>UI: ImagesAdded
    end
    Copy-->>UI: JobDone CardImport
```

**Lesen.** `lumen-volumes` meldet eine Karte. Lumen importiert nie automatisch. Der Scan auf
`lumen-card-scan` liest nur einen begrenzten Präfix je Datei (Kopf-Leser), unter Linux mit
`O_NOATIME`. LibRaw liest auf der Karte nie.

**Kopieren.** `lumen-card-copy` kopiert eine Datei nach der anderen nach
`<Fotowurzel>/JJJJ/JJJJ-MM-TT/`. Jeder Puffer geht an das Schreiben und über einen Kanal an
`lumen-card-hash`. So entsteht der SHA-256 im selben Lesedurchgang. Nach `sync_all` wartet der
Kopierfaden auf den Hash; erst danach folgen `rename_noreplace` und unter Linux `fsync` des
Verzeichnisses. Unter einem Endnamen liegt nie eine
unvollständige Datei. Ist der Name belegt, nimmt der Import den nächsten Suffix (`-2`, `-3`, …).

**Katalog.** Erst nach dem `rename` schreibt der Writer die Zeile. Der Importer-Upsert gewinnt gegen
eine Watcher-Zeile für denselben Pfad. Auf der Karte schreibt Lumen nichts. Ein Ziel auf einer Karte
lehnt der Import ab, bevor er etwas anlegt. Bei Fehlern löscht der Import die Temp-Datei; fertige
Kopien bleiben. Während des Imports pausiert der Hash-Job.

## 6.5 Lupe: Vorab-Entwickeln, 1:1-Zoom und Schärfe-Overlay

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant UI as UI-Thread (logic)
    participant R as lumen-catalog-read
    participant TIO as lumen-thumb-io-i
    participant LO as lumen-loupe-open
    participant LP as lumen-loupe-prep
    participant LS as lumen-loupe-sharp
    participant Dev as Developer (UI-Thread)

    User->>UI: Enter auf Kachel
    UI->>R: read_edit(aktuell und Nachbarn)
    UI->>TIO: Sofortbild aus thumbs.sqlite
    TIO-->>UI: Sofortbild (ersetzt 400er-Kachel)
    UI->>LO: Fenster aktuell, nächster, voriger
    LO->>LO: open_staged, ein Decode zugleich
    LO-->>UI: Editable (aktuell)
    UI->>LP: PrepareJob::Proxy (RenderSlot::Loupe)
    LP-->>UI: Proxy-Quelle
    UI->>Dev: Develop in Lupen-Ausgabetextur
    LO-->>UI: Full (aktuell)
    UI->>LP: PrepareJob::Noise (sigma auf Full)
    UI->>LS: PrepareJob::Sharpness (measure)
    LS-->>UI: SharpnessMap
    UI->>Dev: Pass sharpness-overlay
    LO-->>UI: Editable (Nachbar in Blätterrichtung)
    Note over UI,Dev: Vorab-Entwickeln nur in Frames ohne eigenen Render
    UI->>Dev: Develop Nachbar, danach GPU-Quelle freigeben
    User->>UI: Pfeil rechts
    UI->>UI: Ausgabetextur tauschen, kein Develop
    User->>UI: Z (1:1)
    UI->>UI: Proxy-GPU-Quelle und Proxy-Caches freigeben
    UI->>LP: PrepareJob::Tile (Fenster aus Full, ggf. measure_tile)
    LP-->>UI: Kachel per upload_window
    UI->>Dev: render_slot(RenderSlot::Tile), Nearest beim Zeichnen
```

**Sofortbild zuerst.** Die Lupe zeigt sofort das beste vorhandene Bild: die 400er-Kachel aus der
Textur-LRU, dann das Cache-Bild über `lumen-thumb-io-<i>`, ohne Cache die eingebettete Vorschau aus
`StageEvent::Preview`. Den Edit-Stand liest die Lupe über `read_edit` auf `lumen-catalog-read`; so
wartet sie nie hinter Import oder Stapel auf dem Writer.

**Vorab-Entwickeln.** Das Fenster umfasst das aktuelle Bild und zwei Nachbarn. `lumen-loupe-open`
dekodiert eins zur Zeit: aktuell, dann der Nachbar in Blätterrichtung, dann der andere. Ein Bild,
das das Fenster verlässt, wird mit `cancel()` abgebrochen. Ein Nachbar wird in eine eigene
Ausgabetextur entwickelt; danach gibt die Lupe seine GPU-Quelle frei. Beim Blättern tauscht sie nur
die Ausgabetextur. Teure Vorab-Renders (vorhergesagt > 8 ms) starten erst nach 250 ms ohne Eingabe.
Die Lupe rendert interaktiv mit dem einen `Developer`, nicht über den `GpuScheduler`. Jede
Interaktion pausiert Hintergrund-Submits.

**Rauschmodell und Schärfe.** Nach `Full` schätzt `lumen-loupe-prep` sigma für jedes der drei
Bilder. Mit Entrauschen wird danach neu entwickelt. Die Schärfemessung läuft auf eigenem Thread
`lumen-loupe-sharp` (`lumen_gpu::sharpness::measure`). Sie misst lineares Y des unbearbeiteten
`Full`, nie die Vorschau oder den Proxy. Solange `Full` fehlt, zeigt die Lupe kein Overlay, sondern
„Schärfe wird gemessen …“. Der GPU-Pass `sharpness-overlay` zeichnet Kanten oder Heatmap in eine
eigene RGBA8-Textur. Beim Blättern mit Overlay läuft kein Overlay-Pass; das Overlay entsteht schon
beim Vorab-Entwickeln.

**1:1-Zoom.** Ein Ausgabepixel entspricht einem physischen Bildschirmpixel. `zoom_tile_plan`
berechnet die Kachel um den sichtbaren Bereich. `lumen-loupe-prep` lädt nur das Fenster aus `Full`
hoch (`SourceTexture::upload_window`) und misst bei aktivem Overlay die Kachelkanten
(`measure_tile`). Der UI-Thread rendert in den Platz `RenderSlot::Tile` und zeichnet mit
`Nearest`. Verschieben innerhalb der Kachel ändert nur den Ausschnitt, ohne Develop.

## 6.6 Preset auf einen Stapel anwenden

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant UI as UI-Thread (logic)
    participant W as lumen-catalog-w
    participant IO as lumen-io
    participant TG as lumen-thumb-gpu
    participant Sched as GpuScheduler

    User->>UI: batch-apply-confirm (Preset, Gruppen)
    UI->>W: Catalog::apply_batch(ids, preset, groups)
    W->>W: BEGIN IMMEDIATE
    W->>W: Preset und Basis je Bild laden, batch_states
    W->>W: edits (revision + 1), pending_writes, batch_undo
    W->>W: COMMIT
    W-->>UI: BatchApplied
    W-->>UI: ImagesChanged(ids)
    W-->>UI: PendingWrites (Stand und Revision je Bild)
    UI->>User: batch-toast mit Rückgängig (8 s)
    UI->>TG: Vorschaubilder veraltet, sichtbare zuerst
    TG->>Sched: submit_background je Pass
    loop je Bild
        UI->>IO: IoJob::WritePending
        IO->>IO: OwnWrites anmelden, .lumen schreiben
        IO-->>UI: geschrieben (Signatur, savedAt)
        UI->>W: sidecar_written(id, revision, sig, savedAt)
    end
    User->>UI: Rückgängig (Toast oder Menü)
    UI->>W: Catalog::undo_batch
    W->>W: BEGIN IMMEDIATE, Revisionen prüfen
    alt alle Revisionen = new_revision
        W->>W: Stände zurück bzw. edits-Zeile löschen
        W->>W: eigene .lumen in pending_deletes vormerken
        W-->>UI: BatchUndone, ImagesChanged, PendingWrites
        W-->>UI: SidecarObsolete(id, photo, sha256)
        UI->>UI: warten, bis Autosave des Fotos ruht
        UI->>IO: IoJob::DeleteObsolete
        IO-->>UI: ObsoleteChecked (Deleted, Kept, Retry)
        UI->>W: sidecar_delete_done(id, sha256)
    else ein Bild inzwischen geändert
        W-->>UI: BatchUndoFailed
    end
```

**Eine Transaktion.** `apply_batch` läuft auf dem Writer in `BEGIN IMMEDIATE`, alles oder nichts.
Der Writer lädt Preset und Basis selbst. In derselben Transaktion schreibt er Edits,
`pending_writes` und den Rückgängig-Datensatz (`batch_undo`, `batch_undo_items`); ein älterer
Datensatz wird ersetzt. Bei Fehlern bleibt alles unverändert, und der Dialog zeigt `batch-error`.

**Begleitdateien danach.** Die `.lumen`-Dateien schreibt nicht der Writer. Er meldet
`PendingWrites` mit Revision; die App schreibt über `lumen-io` und meldet `sidecar_written`. Passt
die Revision nicht mehr, stempelt der Katalog nichts, legt einen Neuversuch an und meldet
`SidecarObsolete`. Vorschaubilder erneuert `lumen-thumb-gpu` hinter dem `GpuScheduler`.

**Rückgängig.** Der Datensatz gilt bis zur nächsten Edit-Revision eines betroffenen Bildes.
Bewertung, Label und Markierung zählen nicht. Eine vom Batch geschriebene `.lumen` löscht die App
nur bei gleicher SHA-256 und erst, wenn der Autosave des Fotos ruht. Die Vormerkung liegt dauerhaft
in `pending_deletes` und überlebt einen Absturz. Auf Karten löscht die App nie neben dem Foto, nur
die eigene Ausweichdatei.

## 6.7 Export in Kacheln

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant UI as UI-Thread (logic)
    participant Dec as lumen-export-decode
    participant Exp as lumen-export
    participant Sched as GpuScheduler
    participant GPU as ExportRenderer
    participant FS as Zielordner

    User->>UI: Strg+E, Export starten
    UI->>Exp: Stapel (ExportItems, ExportOptions)
    Exp->>Dec: nächstes Bild
    Dec->>Dec: voller Decode (Editor-Bild: dessen Rgb16Image)
    Dec-->>Exp: Bild (Rendezvous-Kanal)
    Exp->>Exp: start_state, params_for_state
    Exp->>GPU: render (estimate_noise auf ganzer Quelle)
    loop je Kachel (Start 1024)
        GPU->>GPU: source_window (CPU, f64, + 64 Texel Rand)
        GPU->>GPU: Teil-Upload (nicht über Scheduler)
        loop je Pass
            GPU->>Sched: submit_background_or_stop
            alt Admit::TooBig oder OOM
                Sched-->>GPU: Kachel halbieren (bis EXPORT_TILE_MIN)
            else zugelassen
                Sched-->>GPU: Pass läuft
            end
        end
        GPU->>Sched: Readback Rgba16Float zu u16
    end
    GPU-->>Exp: RGB16 in voller Ausgabegröße
    Exp->>Exp: resize_to, encode (JPEG, PNG, TIFF16)
    Exp->>FS: write_new_in (Temp, RENAME_NOREPLACE)
    Exp-->>UI: ExportEvent (Fortschritt, Ergebnis)
```

**Zwei Threads, höchstens zwei Bilder.** `lumen-export-decode` dekodiert das nächste Bild, während
`lumen-export` das aktuelle rendert. Die Übergabe ist ein Kanal ohne Puffer. Stapel laufen FIFO.
Ergebnisse holt `logic()` über `poll()`.

**Kacheln über den Scheduler.** `ExportRenderer` rendert in Kacheln, Start
`EXPORT_TILE_START` = 1024. Je Kachel bestimmt die CPU das Quellfenster samt
`EXPORT_TILE_BORDER` = 64 Texel. Jeder Pass läuft über
`GpuScheduler::submit_background_or_stop`. Der Upload selbst geht bewusst nicht durch den
Scheduler. Sagt die Vorhersage `Admit::TooBig` voraus oder fehlt GPU-Speicher, halbiert der
Renderer die Kachel bis `EXPORT_TILE_MIN`. Auflösungsabhängiges kommt aus ganzer Quelle bzw.
Ausgabe (`RenderRef`). Das Rauschmodell entsteht einmal je Bild. Die Caches des Editors bleiben
unberührt (eigener `Developer::new_lazy`).

**Schreiben.** `write_new_in` schreibt zuerst eine Temp-Datei `.<stamm>.<hex>.lumen-tmp` und
benennt sie mit `RENAME_NOREPLACE` um; vorhandene Dateien werden nie überschrieben. Platte voll
bricht den Rest des Stapels ab. Auf eine erkannte Karte schreibt der Export nie.

## 6.8 Autosave mit Revision

```mermaid
sequenceDiagram
    autonumber
    actor User as Nutzer
    participant UI as UI-Thread (logic)
    participant OW as OwnWrites
    participant W as lumen-catalog-w
    participant IO as lumen-io
    participant Watch as lumen-watch

    User->>UI: Regler ändern
    UI->>UI: Autosave entprellt 1 200 ms
    Note over UI: sofort bei Bildwechsel, Fokusverlust, Beenden
    UI->>OW: announce(pfad, Länge, SHA-256)
    UI->>W: upsert_edit(id, stand, at_ms, expected_revision)
    UI->>IO: IoJob::Write (expected = bekannte Datei)
    IO->>IO: .lumen atomar schreiben
    IO-->>UI: geschrieben (DiskState)
    alt Revision passt
        W-->>UI: EditStored(revision)
        UI->>W: sidecar_written(id, revision, sig, savedAt)
    else Katalog wurde anders geändert
        W-->>UI: EditConflict
        UI->>UI: Katalog gewinnt, eigener Stand bleibt abrufbar
    end
    Watch->>OW: is_own(pfad, Länge, SHA-256)
    OW-->>Watch: ja, kein Abgleich
```

**Reihenfolge.** Der Autosave ist eine reine Zustandsmaschine ohne Uhr und ohne Dateien. Er
entprellt 1 200 ms gleitend (`AUTOSAVE_DEBOUNCE_MS`). Bei einem Katalog-Bild meldet die App zuerst
das eigene Schreiben bei `OwnWrites` an (Pfad, Länge, SHA-256, 10 s gültig). Dann reiht sie
`upsert_edit` ein, höchstens eins je Bild unterwegs; der nächste Stand wartet. Die Datei geht sofort
an `lumen-io`.

**Revision.** `upsert_edit` schreibt nur bei passender erwarteter Revision. Erst nach `EditStored`
und geschriebener Datei stempelt die App die Datei mit `sidecar_written`. Bei `EditConflict` gewinnt
der Katalog. Der eigene Stand geht nicht verloren; die App hält ihn als `lost_own` abrufbar.

**Regeln der Begleitdatei.** Der erste Autosave wartet auf den Fingerabdruck aus `lumen-hash`. Eine
Datei aus einer neueren Version oder eine unlesbare wird nie überschrieben; eine defekte wird vorher
nach `.bak` gesichert. Fehler wiederholt der Autosave nach 2, 5, 10 und 30 s, danach alle 30 s.
Ist der Ordner nicht beschreibbar, landet die Datei im Ausweichordner. Auf Karten-Volumes schreibt
der Autosave nur in den Ausweichordner. Den Watcher-Treffer erkennt `OwnWrites::is_own` als eigenes
Schreiben; es folgt kein Abgleich.

## 6.9 Start und Katalog öffnen

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant W as lumen-catalog-w
    participant R as lumen-catalog-read
    participant FS as data_dir

    UI->>W: Catalog::open(paths, notify)
    Note over UI: kehrt sofort zurück, Aufträge warten
    W->>FS: CatalogLock::acquire(catalog.lock)
    alt Sperre gehört einer anderen Instanz
        W-->>UI: OpenFailed(Locked)
        UI->>UI: Fehlerseite mit „Beenden“
    else Sperre erhalten
        W->>FS: open_db: 100-Byte-Kopf prüfen
        opt letzter Lauf ohne sauberes Ende
            W->>W: PRAGMA quick_check
        end
        opt user_version kleiner als bekannt
            W->>FS: VACUUM INTO backups/
            W->>W: Migrationsstufen, je eine Transaktion
        end
        W->>W: Standard-Presets nachtragen
        W-->>UI: Opened(info)
        W->>R: ReaderCmd::Open
        UI->>UI: Bibliothek fragt Zeilen ab
    end
```

**Asynchron.** `Catalog::open` startet `lumen-catalog-read`, `lumen-catalog-w` und `lumen-volumes`
und kehrt sofort zurück. Das Ergebnis kommt als `CatalogEvent::Opened` bzw. `OpenFailed` über
`poll()`. Aufträge vor dem Öffnen arbeitet der Writer danach ab.

**Sperre.** Der Writer holt zuerst die exklusive Sperre `catalog.lock` (`File::try_lock`). Hält
sie eine andere Instanz, meldet er `OpenError::Locked`; die App zeigt eine Fehlerseite.

**Prüfen und migrieren.** `open_db` liest den Dateikopf, bevor SQLite die Datei anfasst. Eine neuere
Schema-Version wird nie geöffnet und nie migriert (`Newer`), eine fremde Datei nie angefasst
(`Foreign`). Nach unsauberem Ende läuft `PRAGMA quick_check`; scheitert er, meldet der Writer
`Corrupt` mit der jüngsten Sicherung. Vor der ersten Migrationsstufe sichert `VACUUM INTO` den
Katalog nach `backups/`; jede Stufe läuft in eigener Transaktion. Scheitert eine Stufe, zeigt die
App eine Fehlerseite mit dem Pfad der Sicherung.

## 6.10 Fehlerfall: Grafikgerät verloren

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant TG as lumen-thumb-gpu
    participant IO as lumen-io
    participant Exp as lumen-export
    participant Neu as neuer Prozess

    UI->>UI: renderer.lost() in jedem logic()
    UI->>TG: device_lost (anhalten, Aufträge bleiben)
    UI->>UI: Lupe schließen
    UI->>UI: decide(LUMEN_RESTARTS, LUMEN_RESTART_AT)
    UI->>IO: Begleitdateien schreiben (höchstens 3 s)
    UI->>UI: Einstellungen sofort schreiben
    alt erster Neustart oder letzter länger als 60 s her
        UI->>UI: Katalog schließen (Sperre frei)
        UI->>Neu: Start mit LUMEN_RESTARTS = n, LUMEN_RESTART_AT = jetzt
        UI->>UI: Fenster schließen
    else zweiter Fehler binnen 60 s
        UI->>UI: Fehlerseite mit Ursache
    end
    Note over Exp: eigener Pfad im Export
    Exp->>Exp: lost_reason(): Bild und Rest scheitern mit Gpu-Fehler
```

**Erkennen.** `tick_logic` prüft in jedem `logic()`, ob der Renderer das Gerät verloren hat. Dann
hält der Vorschaubild-Renderer an, und die Lupe gibt ihre Plätze frei.

**Sichern, dann neu starten.** Die App schreibt offene Begleitdateien blockierend, höchstens
`QUIT_WAIT_MS` = 3 000 ms, und die Einstellungen sofort. `lifecycle::decide` entscheidet über die
Umgebungsvariablen `LUMEN_RESTARTS` und `LUMEN_RESTART_AT`. Ein weiterer Grafikfehler innerhalb von
`RESTART_WINDOW_MS` = 60 000 ms nach einem Neustart zeigt die Fehlerseite statt eines Neustarts.
Vor dem Start der neuen Instanz schließt die App den Katalog; die neue träfe sonst auf die eigene
Sperre. Ein offenes Katalog-Bild bzw. die Bibliothek gibt sie über `LUMEN_RESTART_IMAGE_ID` bzw.
`LUMEN_RESTART_VIEW` weiter.

**Export.** Geräteverlust im Export ist ein Fehler, kein Abbruch: Das betroffene und alle weiteren
Bilder scheitern mit `Gpu`. Stirbt der Thread `lumen-export` durch eine Panik, scheitern das laufende
und alle wartenden Bilder mit `ERR_THREAD_PANIC`; spätere Stapel scheitern sofort.

## 6.11 Lumen-Ordner: Start ohne Ordner und Verschieben (N11)

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant ST as storage::start_mode
    participant C as lumen-dir-check
    participant M as lumen-dir-move
    participant W as lumen-catalog-w

    UI->>ST: storage_roots([storage] dir) → StorageRoots
    alt Einstellung gesetzt, Ordner fehlt
        ST-->>UI: Open(MustExist)
        UI->>W: Catalog::open_with_mode(MustExist)
        W-->>UI: OpenFailed(Missing) – nichts angelegt
        UI->>UI: Seite „Lumen-Ordner nicht erreichbar“
    else erster Start, kein Katalog am Standardort
        ST-->>UI: AwaitFolder
        UI->>UI: Onboarding-Seite „Lumen-Ordner“
        UI->>C: check_target(Ordner, Volumes, Kartenwurzeln)
        C-->>UI: TargetOk / TargetRefusal
        UI->>W: open_with_mode(CreateIfMissing bzw. MustExist)
    end
    Note over UI: Verschieben (Datei › Lumen-Ordner verschieben …)
    UI->>UI: work_in_flight()? sonst Ordnerdialog
    UI->>C: check_move_target, plan_move, check_space
    UI->>UI: Rückfrage (Größe, „Lumen startet danach neu.“)
    UI->>W: Katalog schließen (Checkpoint, WAL weg)
    UI->>M: copy_and_verify → finish_move
    alt Erfolg
        M-->>UI: Done(Ok)
        UI->>UI: [storage] dir + moved_from schreiben, Neustart
    else Abbruch, Prüfsummen- oder Platzfehler
        M-->>UI: Done(Err) nach discard_move
        UI->>W: alten Katalog MustExist neu öffnen
    end
```

**Eine Auflösung der Wurzeln.** `lumen_sidecar::app_dirs::storage_roots` bestimmt Daten- und
Cache-Ordner einmal je Start (je Wurzel Umgebungsvariable vor `[storage] dir` vor Plattform).
`storage::start_mode` entscheidet daraus: Einstellung → `MustExist`, Umgebung → `CreateIfMissing`,
Plattform ohne Katalog beim ersten Start → `AwaitFolder`. Bei `MustExist`/`AwaitFolder` bekommen
`lumen-io` und der Export den Datenordner erst nach `Opened`; so entsteht auf einer fehlenden Platte
weder `catalog.sqlite` noch `cache/` noch `sidecars/`.

**Prüfen auf Kurzläufern.** Die Zielprüfung (`lumen-dir-check`) legt den Zielordner nie an; die
Schreibprobe geht in den nächsten vorhandenen Vorfahren. Für Onboarding und „Anderen Ordner wählen …“
bestimmt sie die Kartenwurzeln selbst, beim Verschieben kommen sie aus dem offenen Katalog.

**Verschieben ohne Halbzustand.** Kopiert wird in `<Ziel>/.lumen-move-tmp/` mit SHA-256 beim Lesen,
`fsync` und `rename`, danach jede Datei erneut gelesen und verglichen und `PRAGMA integrity_check` auf
der Kopie. Abbruch, Prüfsummenfehler oder volles Ziel lassen den alten Ordner unverändert, das Ziel
ohne Reste und die Einstellung unverändert; der alte Katalog öffnet wieder. Nach dem Neustart bietet
Lumen einmal „Alte Daten löschen“ an (`lumen-dir-clean`, schont jede aktuelle Wurzel).

## 6.12 Schärfe prüfen (N11)

```mermaid
sequenceDiagram
    autonumber
    participant UI as UI-Thread (logic)
    participant R as lumen-catalog-read
    participant S as lumen-sharp-batch
    participant W as lumen-catalog-w

    UI->>R: sharpness_candidates(Ansicht)
    R-->>UI: SharpnessCandidates{items, valid}
    UI->>UI: Rückfrage „480 Bilder, etwa 12 Minuten“
    UI->>S: start(Kandidaten)
    loop je Bild, eins zugleich
        UI->>S: set_paused(Lupe/Vergleich/Export), set_max_threads(background_workers)
        S->>S: judge_file: open_read, voller Decode, estimate_noise, measure, trim
        S-->>UI: Measured{id, rec} oder Failed{id}, Progress
        UI->>W: set_sharpness(id, rec)
    end
    S-->>UI: Finished{done, failed, total, cancelled}
```

Der Lauf prüft nur Bilder ohne gültiges Urteil. Ein Bild zugleich, Thread-Deckel aus dem
CPU-Budget (1 bei Interaktion); unter offener Lupe, offenem Vergleich und laufendem Export hält er nach
dem aktuellen Bild an. Unlesbare, fehlende und Offline-Dateien zählen als Fehler, der Lauf bricht
nicht ab. `set_sharpness` schreibt nur die `sharp_*`-Spalten mit Größe, mtime und Hash aus der
Kandidatenzeile; ändert sich die Datei, ist das Urteil ungültig. Beenden während des Laufs fragt nach
und bricht ihn ab; gespeicherte Urteile bleiben.

## Quellen

- N11 Workflow: [2026-12-20-n11-workflow-design.md](../../superpowers/specs/2026-12-20-n11-workflow-design.md),
  Ledger [2026-12-20-n11-ledger.md](../../superpowers/plans/2026-12-20-n11-ledger.md)
- Desktop-Spec: [2026-11-27-desktop-native-rust-design.md](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md)
- N3 Editor-UI: [2026-11-30-n3-editor-ui-design.md](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md)
- N5 Detail: [2026-12-04-n5-detail-design.md](../../superpowers/specs/2026-12-04-n5-detail-design.md)
- N6 Katalog: [2026-12-05-n6-catalog-design.md](../../superpowers/specs/2026-12-05-n6-catalog-design.md),
  Ledger [2026-12-05-n6-ledger.md](../../superpowers/plans/2026-12-05-n6-ledger.md)
- N7 Lupe und Presets: [2026-12-05-n7-loupe-presets-design.md](../../superpowers/specs/2026-12-05-n7-loupe-presets-design.md),
  Ledger [2026-12-05-n7-ledger.md](../../superpowers/plans/2026-12-05-n7-ledger.md)
- N8 Export: [2026-12-11-n8-export-design.md](../../superpowers/specs/2026-12-11-n8-export-design.md),
  Ledger [2026-12-12-n8-ledger.md](../../superpowers/plans/2026-12-12-n8-ledger.md)
- Code: `desktop/crates/lumen-raw/src/staged.rs`, `desktop/app/lumen/src/{app,lifecycle,loader,render,autosave,io_worker,export_worker}.rs`,
  `desktop/app/lumen/src/loupe/`, `desktop/crates/lumen-catalog/src/{catalog,db,writer,jobs,import,card_import,watch,reconcile,pending,own_writes}.rs`,
  `desktop/crates/lumen-gpu/src/{sched,export,sharpness,sharpness_overlay}.rs`
