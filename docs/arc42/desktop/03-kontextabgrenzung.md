# 3. Kontextabgrenzung

Lumen Desktop läuft lokal auf dem Rechner des Nutzers. Es gibt heute keinen Server und keine
Netzwerkverbindung. Die Nachbarn sind der Nutzer, das Dateisystem mit den Fotoordnern, die
Speicherkarte, Fremdprogramme mit XMP-Dateien, das Betriebssystem und der GPU-Treiber. Die Web-App
Lumen · light ist kein Laufzeit-Nachbar, aber eine Quelle gemeinsamer Formate und Prüfdaten.

## 3.1 Fachlicher Kontext

```mermaid
flowchart LR
    nutzer(["Nutzer (Fotograf)"])
    karte[("Speicherkarte<br/>Volume mit DCIM/")]
    fotos[("Fotoordner<br/>RAW, JPEG, PNG, TIFF")]
    begleit[(".lumen-Begleitdateien<br/>neben dem Foto")]
    xmp[("XMP-Dateien<br/>von Fremdprogrammen")]
    yaml[("Preset-YAML<br/>lumenProfile: 1")]
    export[("Export-Dateien<br/>JPEG / PNG / TIFF16")]
    web["Web-App Lumen · light<br/>(gemeinsame Formate)"]

    lumen["Lumen Desktop"]

    nutzer -- "Import, Sichten, Bewerten,<br/>Bearbeiten, Export" --> lumen
    lumen -- "Bild, Histogramm,<br/>Ansagen" --> nutzer
    karte -- "Kamera-Import (nur lesen)" --> lumen
    lumen -- "Kopie in Datumsordner" --> fotos
    fotos -- "Referenz-Import, Watcher" --> lumen
    lumen <-- "Bearbeitungsstand" --> begleit
    xmp -- "Bewertung, Label" --> lumen
    lumen -- "nur xmp:Rating / xmp:Label" --> xmp
    lumen <-- "Import / Export" --> yaml
    lumen -- "Ergebnisbilder" --> export
    web -. "Edit-State, Presets,<br/>Gruppen, Defaults" .- lumen
```

| Nachbar | Rolle | Was ausgetauscht wird |
|---|---|---|
| Nutzer | Fotograf, einziger Nutzer (Manuel) | Eingaben über Maus, Tastatur, Drag & Drop; Ausgabe Bild, Bibliothek, Dialoge, Screenreader-Ansagen über AccessKit |
| Fotoordner | Ablage der Originale, nur referenziert | Lesen der Bilder; Originale werden nie geschrieben. `Export`-Unterordner kommen nie in den Katalog |
| Speicherkarte | Quelle beim Kamera-Import | Nur lesen. Auf der Karte wird nichts geschrieben, auch keine `.lumen`/`.xmp` daneben |
| Begleitdateien `.lumen` | Bearbeitungsstand je Foto, portabel neben dem Foto | `<exakter Dateiname>.lumen`, Format `lumenSidecar: 1`, Schema `schemas/lumen-sidecar.schema.json` |
| XMP von Fremdprogrammen | Bewertung und Farblabel aus anderen Programmen | Lesen immer; Schreiben nur `xmp:Rating`/`xmp:Label` nach `<base>.xmp`, nie `<name>.xmp` (darktable), nie andere Felder |
| Preset-YAML | Austausch von Presets | YAML-Format-Version 1 (`lumenProfile: 1`), gleich wie im Web |
| Export-Dateien | Ergebnis | JPEG, PNG, TIFF 16 bit mit sRGB-ICC; bestehende Dateien werden nie überschrieben |
| Web-App Lumen · light | Vorgänger, bis N9 parallel in Betrieb | Gemeinsame Formate und Prüfdaten, siehe [3.3](#33-gemeinsame-formate-mit-der-web-app) |

## 3.2 Technischer Kontext

```mermaid
flowchart TB
    subgraph rechner["Rechner des Nutzers (Linux x86_64 / Windows 10/11 x86_64)"]
        app["Lumen Desktop<br/>Prozess lumen"]
        os["Betriebssystem<br/>Fenster (Wayland/X11, Win32),<br/>Dateidialog, Einhängepunkte"]
        gpu["GPU-Treiber<br/>Vulkan / DX12 über wgpu"]
        fs[("Dateisystem<br/>Fotoordner, .lumen, .xmp<br/>auch Wechselmedien ohne DCIM/ (kein mmap)")]
        data[("Datenordner<br/>catalog.sqlite, backups/, sidecars/")]
        cache[("Cache-Ordner<br/>thumbs.sqlite, thumbs/")]
        conf[("Konfigordner<br/>settings.toml")]
        vol[("Speicherkarte<br/>Volume mit DCIM/")]
    end
    a11y["Screenreader<br/>(AccessKit)"]

    app <-- "winit/eframe, rfd" --> os
    app <-- "wgpu 30" --> gpu
    app <-- "std::fs, notify" --> fs
    app <-- "rusqlite (WAL)" --> data
    app <-- "rusqlite, Dateien" --> cache
    app <-- "TOML" --> conf
    vol -- "nur lesen" --> app
    app -- "Baum, Live-Regionen" --> a11y
```

### Schnittstellen

| Schnittstelle | Partner | Richtung | Technik und Regeln | Beleg |
|---|---|---|---|---|
| Fenster und Eingabe | OS | beidseitig | eframe/winit, Wayland und X11 unter Linux. Drag & Drop unter X11 und Windows, unter Wayland nicht | Roadmap N3 |
| Dateidialog | OS | beidseitig | Crate `rfd` | `app/lumen/Cargo.toml` |
| GPU | Treiber | beidseitig | wgpu 30. Die App nutzt nur Vulkan (Linux) und DX12 (Windows), nie GL. Ohne passenden Adapter: Fehlermeldung. Nach Grafikfehler Neustart, zweiter Neustart binnen 60 s = Fehlerseite (`LUMEN_RESTARTS`, `LUMEN_RESTART_AT`) | `app/lumen/src/device.rs` (`BACKENDS`), `app/lumen/src/lifecycle.rs` (`restart_decision`, `RESTART_WINDOW_MS`), `lumen-gpu/src/error.rs` (`GpuError::NoAdapter`) |
| RAW-Dateien | Dateisystem | lesen | LibRaw (statisch), Format per Magic Bytes, nicht per Endung. mmap nur für Kopf und eingebettete Vorschau, Decode auf einer Kopie. Auf `Removable`/`Network`-Volumes nie mmap; ein Wechseldatenträger ohne `DCIM/` kann Fotowurzel sein | Ledger N2, Spec N6 |
| JPEG/PNG/TIFF | Dateisystem | lesen | `image`-Crate, EXIF-Orientierung angewandt; Metadaten über `kamadak-exif` | Ledger N2 |
| Begleitdatei `.lumen` | Dateisystem | beidseitig | Atomares Schreiben; Ausweichordner `<data_dir>/sidecars/<32 hex>.lumen`. Neuere Version oder unlesbar: nie überschreiben; defekt: vorher `.bak` | `lumen-sidecar`, [Spec N3](../../superpowers/specs/2026-11-30-n3-editor-ui-design.md) |
| XMP | Dateisystem | beidseitig | Siehe 3.1. Schreiben abschaltbar über `settings.toml` `[import] xmp_write` (Standard an) | [Spec N6](../../superpowers/specs/2026-12-05-n6-catalog-design.md) |
| Watcher | Dateisystem | lesen | `notify` mit Debouncer, dazu Abgleich (`reconcile`). Ausgehängtes Laufwerk = offline, nie „fehlt“ | Spec N6 |
| Kamera-Import | Speicherkarte | lesen | Karte = Volume mit `DCIM/` in der Wurzel; Linux unter `/run/media/$USER/` und `/media/$USER/`, Windows jedes Laufwerk außer Systemlaufwerk, Netz und CD. Kopie nach `<Fotowurzel>/JJJJ/JJJJ-MM-TT/` mit SHA-256 im selben Durchgang (Temp-Name, `fsync`, `rename`, Verzeichnis-`fsync`). `LUMEN_CARD_ROOTS` ersetzt die Erkennung | `lumen-catalog/src/card.rs` (Erkennung), `lumen-catalog/src/card_import.rs` (Kopie, `sync_all`, `rename_noreplace`, Verzeichnis-`fsync`) |
| Volumes | OS | lesen | Linux `/proc/self/mountinfo`, Windows über `windows-sys` | `lumen-catalog/src/volumes.rs` |
| Katalog | Datenordner | beidseitig | `catalog.sqlite` mit exklusiver Sperre `catalog.lock` (zweite Instanz = Fehlerseite), `application_id` 0x4C554D4E, Sicherungen `backups/` (letzte 3) | Spec N6, CLAUDE.md |
| Vorschaubild-Cache | Cache-Ordner | beidseitig | `thumbs.sqlite` (400er) und `thumbs/ab/cd/<id>-<sig>-1600.jpg` | Spec N6 |
| Einstellungen | Konfigordner | beidseitig | `settings.toml` | CLAUDE.md |
| Ordnerorte | OS | lesen | Standard Linux `~/.local/share/lumen`, `~/.config/lumen`, `~/.cache/lumen` (bzw. XDG), Windows: Daten und Konfiguration `%LOCALAPPDATA%\Lumen`, Cache `%LOCALAPPDATA%\Lumen\cache`. Umlenkbar mit `LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR`, `LUMEN_CACHE_DIR` | `lumen-sidecar/src/app_dirs.rs` |
| Export | Dateisystem | schreiben | Temp `.<stamm>.<hex>.lumen-tmp`, dann `RENAME_NOREPLACE`, Rückfall harter Link, nie überschreiben. Fester Zielordner auf einer erkannten Karte wird abgelehnt | [Spec N8](../../superpowers/specs/2026-12-11-n8-export-design.md) |
| Barrierefreiheit | Screenreader | schreiben | AccessKit-Baum aus egui, Test-IDs als `author_id`, Live-Regionen für Ansagen | `app/lumen/src/ui/ids.rs` |
| Netzwerk | – | – | Heute keine. Marketplace, Teilen (PKCE), Feedback und Update-Check kommen mit `lumen-net` in N9, nur auf Zutun des Nutzers | Spec, Abschnitt `lumen-net` |

## 3.3 Gemeinsame Formate mit der Web-App

Die Web-App Lumen · light (FastAPI-Backend + React/WebGL2-Frontend im selben Repo) ist zur Laufzeit
kein Partner. Sie liefert aber Formate, Daten und das Orakel für Look und Logik. Die Kopplung läuft
über Dateien im Repo und über Tests.

```mermaid
flowchart LR
    subgraph web["Web-App Lumen · light"]
        groups["backend/schemas/<br/>edit-groups.json"]
        adj["backend/schemas/<br/>adjustments.schema.json"]
        defaults["backend/schemas/<br/>default-presets.json"]
        lens["infra/lensfun/<br/>profiles.json"]
        ts["frontend/src/editor,<br/>frontend/src/library (TS)"]
        glsl["WebGL-Renderer<br/>frontend/golden/"]
    end
    subgraph desk["Lumen Desktop"]
        core["lumen-core"]
        gpu["lumen-gpu"]
        cat["lumen-catalog"]
    end
    groups -- "include_str!" --> core
    adj -- "Schema-Sync-Test (nur Test)" --> core
    defaults -- "include_str!" --> core
    lens -- "include_str!" --> core
    ts -- "Vektoren (pnpm vectors)" --> core
    glsl -- "Goldens (pnpm golden)" --> gpu
    web -- "batch_vectors.json (Server-Vektoren)" --> cat
```

| Format/Daten | Quelle | Nutzung im Desktop | Absicherung |
|---|---|---|---|
| Gruppen → Felder (8 Gruppen) | `backend/schemas/edit-groups.json` | Batch-Apply, Merge der Schritt-Gruppen | `include_str!`, gleiche Datei für Backend und Frontend |
| Adjustments-Schema | `backend/schemas/adjustments.schema.json` | Nicht eingebettet; Abgleich mit den Edit-State-Typen in `lumen-core` | Schema-Sync-Test `lumen-core/tests/schema_sync.rs` |
| Default-Presets (20) | `backend/schemas/default-presets.json` | Seeding im Katalog, versioniert über `versionAdded` | Sync-Test `backend/tests/test_default_presets_sync.py` gegen `auth.py` |
| Objektivprofile | `infra/lensfun/profiles.json` | Profil-Automatik beim Öffnen eines RAW | `include_str!` |
| Edit-State, Presets | Wire-Format camelCase | Begleitdatei `editState`, Presets im Katalog | Vektoren, Pydantic-Schema im Backend |
| Preset-YAML | `lumenProfile: 1` (`profileYaml.ts`) | Import/Export im Preset-Dialog | Vektoren `profile_yaml` |
| Logik-Orakel | TS-Module unter `frontend/src/editor`, `frontend/src/library` | `lumen-core`, ein Modul je TS-Modul | `frontend/scripts/vectors/` → `desktop/crates/lumen-core/tests/fixtures/`, `LUMEN_VECTORS_CHECK=1 pnpm vectors` in `ci.sh` |
| Look-Referenz | WebGL-Renderer | WGSL-Pipeline in `lumen-gpu` | Goldens `tests-fixtures/goldens/`, Toleranz max. 2/255 |
| Batch-Semantik | Server-Weg `POST /presets/{id}/apply` (`backend/tests/test_batch_vectors.py`, schreibt mit `LUMEN_WRITE_BATCH_VECTORS`, sonst Drift-Prüfung) | `lumen_catalog::batch::apply_batch` muss dieselben Edit-States liefern | `lumen-catalog/tests/batch.rs` gegen `lumen-catalog/tests/fixtures/batch_vectors.json` (12 Fälle) |

Die Datenquellen bleiben bis zur Abschaltung des Web-Editors (N9) an ihrem heutigen Ort und wandern
dann nach `schemas/` im Repo-Root. Einzelheiten zu den Bausteinen stehen in der
[Bausteinsicht](05-bausteinsicht.md), Entscheidungen in den
[Architekturentscheidungen](09-architekturentscheidungen.md).
