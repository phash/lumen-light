# 3. Kontextabgrenzung

Lumen Desktop läuft lokal auf dem Rechner des Nutzers. Einziger Netz-Nachbar ist seit N9 der
Lumen-Server mit Marketplace und Keycloak; die App spricht ihn nur auf Zutun des Nutzers an
(Marketplace öffnen, Anmelden, Veröffentlichen). Die übrigen Nachbarn sind der Nutzer, das Dateisystem mit den Fotoordnern, die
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
    server["Lumen-Server<br/>Marketplace + Keycloak"]
    browser["System-Browser<br/>(Anmeldung)"]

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
    lumen <-- "Presets lesen, herunterladen,<br/>veröffentlichen (HTTPS)" --> server
    lumen -- "Anmeldeseite öffnen" --> browser
    browser -- "Callback auf 127.0.0.1" --> lumen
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
| Web-App Lumen · light | Vorgänger; seit N9 nur noch Marketplace-Ansicht und Download-Seite | Gemeinsame Formate und Prüfdaten, siehe [3.3](#33-gemeinsame-formate-mit-der-web-app) |
| Lumen-Server (Marketplace) | Presets anderer Nutzer, eigenes Konto | Liste, Detail, Vorschaubild, Download (anonym); Veröffentlichen, Zurückziehen, Melden, Profil (mit Konto). Wire-Vertrag `schemas/preset-wire.json` |
| Keycloak (Realm `lumen`) | Anmeldung für den Marketplace | PKCE S256 über den System-Browser, Client `lumen-desktop`, Offline-Token |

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
        keyring[("Schlüsselbund<br/>Secret Service / Credential Manager")]
        browser["System-Browser"]
    end
    a11y["Screenreader<br/>(AccessKit)"]
    server["Lumen-Server<br/>/api (FastAPI) + /auth (Keycloak)<br/>gleicher Ursprung"]

    app <-- "winit/eframe, rfd" --> os
    app <-- "wgpu 30" --> gpu
    app <-- "std::fs, notify" --> fs
    app <-- "rusqlite (WAL)" --> data
    app <-- "rusqlite, Dateien" --> cache
    app <-- "TOML" --> conf
    vol -- "nur lesen" --> app
    app -- "Baum, Live-Regionen" --> a11y
    app <-- "HTTPS (ureq + rustls, OS-Wurzeln)" --> server
    app <-- "keyring" --> keyring
    app -- "Anmeldeseite" --> browser
    browser -- "http://127.0.0.1:port/callback" --> app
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
| Marketplace-API | Lumen-Server | beidseitig | Nur auf Zutun des Nutzers, Thread `lumen-net`. HTTPS über `ureq` 3 + rustls (ring) mit `rustls-platform-verifier`: Wurzeln aus dem Betriebssystem (Windows CryptoAPI, Linux System-Zertifikate, gesetztes `SSL_CERT_FILE`/`SSL_CERT_DIR` ersetzt sie), keine eingebauten Wurzeln; nur `https://` außer `127.0.0.1`/`localhost`. Verbinden 10 s, gesamt 30 s (Veröffentlichen 120 s), keine Weiterleitungen. Pfade `/api/v1/meta`, `/api/v1/marketplace/*`, Konto `/api/v1/auth/me/*`. Fehler als `{"detail": {"code", "message"}}` | `lumen-net/src/client.rs`, [Spec N9](../../superpowers/specs/2026-12-18-n9-marketplace-net-design.md) |
| Anmeldung | Keycloak, System-Browser | beidseitig | PKCE S256, Scope `openid offline_access`, Redirect `http://127.0.0.1:<Port>/callback` (Kurzläufer `lumen-net-login`), Abbruch nach 5 min. Keycloak muss unter `/auth` am selben Ursprung wie die API laufen (Discovery `<Server>/auth/realms/lumen`) | `lumen-net/src/auth.rs`, `loopback.rs` |
| Schlüsselbund | OS | beidseitig | Nur das Refresh-Token, Dienst `lumen`, Eintrag je Server. Linux Secret Service über D-Bus (`libdbus-1.so.3` zur Laufzeit), Windows Credential Manager. Ohne Schlüsselbund nur im Speicher | `lumen-net/src/token_store.rs` |

## 3.3 Gemeinsame Formate mit der Web-App

Die Web-App Lumen · light (FastAPI-Backend + React/WebGL2-Frontend im selben Repo) ist zur Laufzeit
kein Partner. Sie liefert aber Formate, Daten und das Orakel für Look und Logik. Die Kopplung läuft
über Dateien im Repo und über Tests.

```mermaid
flowchart LR
    subgraph web["Web-App Lumen · light"]
        groups["schemas/<br/>edit-groups.json"]
        adj["schemas/<br/>adjustments.schema.json"]
        defaults["schemas/<br/>default-presets.json"]
        lens["schemas/<br/>lensfun-profiles.json"]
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
| Gruppen → Felder (8 Gruppen) | `schemas/edit-groups.json` | Batch-Apply, Merge der Schritt-Gruppen | `include_str!`; Backend führt nur `KNOWN_GROUP_KEYS` mit Sync-Test |
| Adjustments-Schema | `schemas/adjustments.schema.json` | Nicht eingebettet; Abgleich mit den Edit-State-Typen in `lumen-core` | Schema-Sync-Test `lumen-core/tests/schema_sync.rs` |
| Default-Presets (20) | `schemas/default-presets.json` | Seeding im Katalog, versioniert über `versionAdded` | `tests/default_presets.rs` (Server legt seit N9 keine Defaults mehr an) |
| Objektivprofile | `schemas/lensfun-profiles.json` | Profil-Automatik beim Öffnen eines RAW | `include_str!` |
| Edit-State, Presets | Wire-Format camelCase | Begleitdatei `editState`, Presets im Katalog | Vektoren, Pydantic-Schema im Backend |
| Preset-YAML | `lumenProfile: 1` (`profileYaml.ts`) | Import/Export im Preset-Dialog | Vektoren `profile_yaml` |
| Logik-Orakel | früher TS-Module unter `frontend/src/editor`, `frontend/src/library` (mit N9 entfernt) | `lumen-core`, ein Modul je früherem TS-Modul; Rust ist seit N9 die Wahrheit | eingefrorene Vektoren `desktop/crates/lumen-core/tests/fixtures/` |
| Look-Referenz | WebGL-Renderer | WGSL-Pipeline in `lumen-gpu` | Goldens `tests-fixtures/goldens/`, Toleranz max. 2/255 |
| Batch-Semantik | früherer Server-Weg `POST /presets/{id}/apply` (mit N9 entfernt, Vektoren eingefroren) | `lumen_catalog::batch::apply_batch` muss dieselben Edit-States liefern | `lumen-catalog/tests/batch.rs` gegen `lumen-catalog/tests/fixtures/batch_vectors.json` (12 Fälle) |

Die Datenquellen liegen seit N9 in `schemas/` im Repo-Root. Einzelheiten zu den Bausteinen stehen in der
[Bausteinsicht](05-bausteinsicht.md), Entscheidungen in den
[Architekturentscheidungen](09-architekturentscheidungen.md).
