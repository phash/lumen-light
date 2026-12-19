# 7. Verteilungssicht

Lumen Desktop ist eine einzelne native Anwendung. Sie läuft vollständig auf dem Rechner des
Nutzers; Bearbeiten und Katalog brauchen keinen Server. Netzwerk gibt es nur, wenn der Nutzer es
auslöst (Marketplace, Anmeldung, Veröffentlichen über `lumen-net`) (Anti-Ziel „funkt nach
Hause“ in der [Spec Desktop-App](../../superpowers/specs/2026-11-27-desktop-native-rust-design.md)).
Die Bausteine dahinter beschreibt die [Bausteinsicht](05-bausteinsicht.md).

## 7.1 Infrastruktur Ebene 1: Nutzerrechner

```mermaid
flowchart TB
    subgraph PC["Nutzerrechner (Linux x86_64 oder Windows 10/11 x86_64)"]
        subgraph Proc["Prozess lumen"]
            APP["Binary lumen<br/>(eframe/egui 0.37, wgpu 30)"]
            LR["LibRaw 0.22.3<br/>statisch gelinkt"]
            OMP["OpenMP<br/>Linux: libgomp (System)<br/>Windows: libomp.dll"]
        end
        GPU["GPU<br/>Vulkan (Linux) / DX12 (Windows)"]
        subgraph Data["data_dir()"]
            CAT["catalog.sqlite<br/>+ catalog.lock"]
            BAK["backups/<br/>catalog-v{alt}-….sqlite"]
            SCF["sidecars/<br/>&lt;32 hex&gt;.lumen"]
        end
        subgraph Conf["config_dir()"]
            SET["settings.toml"]
        end
        subgraph Cache["cache_dir()"]
            TDB["thumbs.sqlite (400er)"]
            TJ["thumbs/ab/cd/&lt;id&gt;-&lt;sig&gt;-1600.jpg"]
        end
        subgraph Photos["Fotoordner (Katalogwurzeln)"]
            RAW["DSC_0001.NEF<br/>(nie geschrieben)"]
            SC["DSC_0001.NEF.lumen"]
            XMP["DSC_0001.xmp<br/>(nur Rating/Label)"]
            EXP["Export/"]
        end
        CARD["Speicherkarte<br/>(nur lesen)"]
    end
    APP --> LR
    LR --> OMP
    APP --> GPU
    APP --> CAT
    APP --> BAK
    APP --> SCF
    APP --> SET
    APP --> TDB
    APP --> TJ
    APP --> RAW
    APP --> SC
    APP --> XMP
    APP --> EXP
    CARD -- "Kamera-Import (Kopie + SHA-256)" --> Photos
```

### Artefakte und enthaltene Bausteine

| Artefakt | Enthaltene Bausteine | Wo es läuft |
|---|---|---|
| `lumen` | App-Crate `desktop/app/lumen` und statisch gelinkt alle Bibliotheks-Crates: `lumen-core`, `lumen-raw` mit `libraw-sys` (LibRaw statisch), `lumen-gpu`, `lumen-sidecar`, `lumen-catalog`, `lumen-export`, `lumen-net`. Dazu `lumen-plugin-manifest` (Ausdrücke des Befehlsbusses) und `lumen-plugin-api` (`PanelDesc` der Seitenleiste) | Nutzerrechner; das einzige auszuliefernde Artefakt |
| `lumen-bench` | `desktop/tools/bench`, linkt `lumen-core`, `lumen-raw`, `lumen-gpu`, `lumen-catalog` und `lumen-export`; startet für die Katalog-Phasen das Release-`lumen` | Nur Entwicklung und CI (testbox, CachyTop), wird nicht ausgeliefert |
| Testbinaries | Je Crate die Tests unter `tests/`, gebaut von `make -C desktop ci` | testbox; für Windows per Cross-Build |
| `lumen.exe` (Windows) | Wie `lumen`, Cross-Build mit `cargo-xwin`, dazu `libomp.dll` | Windows-VM (Selbsttest im echten Fenster); später Nutzerrechner unter Windows |

`ci.sh` baut beide Binaries mit `cargo build --release -p lumen -p lumen-bench`. Die
Plugin-Crates enthalten heute keinen Plugin-Host, siehe
[Konzepte, Plugin-System](08-querschnittliche-konzepte.md#812-plugin-system-stand).

### Binary und Laufzeit

| Element | Inhalt | Beleg |
|---|---|---|
| Binary | `lumen` aus dem App-Crate `desktop/app/lumen` (`src/lib.rs` + dünne `main.rs`) | [CLAUDE.md](../../../CLAUDE.md), Abschnitt „Desktop (Phase N)“ |
| Toolchain | Rust 1.100.0 über `rust-toolchain.toml`, Abhängigkeiten mit `=x.y.z` gepinnt | ebd. |
| RAW-Decoder | LibRaw 0.22.3 als Submodule, statisch gelinkt über `libraw-sys` | ebd. |
| OpenMP | Standard an (`LUMEN_OPENMP` unset/1 = an, 0 = aus). Linux linkt die System-`libgomp`. Windows (MSVC) braucht LLVM-`libomp.lib` über `LUMEN_LIBOMP_DIR`; `libomp.dll` wird mit ausgeliefert | ebd. |
| Grafik | wgpu-Backends der App: Vulkan (Linux) und DX12 (Windows), nie GL (`BACKENDS` in `app/lumen/src/device.rs`) | Code |
| Netz und TLS (N9) | `lumen-net`: `ureq` 3 + rustls (Provider ring, ohne Post-Quanten-Schlüsseltausch) mit `rustls-platform-verifier`. Keine eingebauten Wurzelzertifikate: Windows prüft über CryptoAPI, Linux über die System-Zertifikate (rustls-native-certs; ist `SSL_CERT_FILE` oder `SSL_CERT_DIR` gesetzt, gelten nur diese Zertifikate statt des System-Speichers). Ein Rechner ohne Systemzertifikate erreicht den Marketplace nicht | `crates/lumen-net/src/client.rs`, `desktop/Cargo.toml` |
| Schlüsselbund (N9) | Crate `keyring` 3.6.3: Linux Secret Service über D-Bus, braucht zur Laufzeit **`libdbus-1.so.3`** (Paket-Abhängigkeit für N10: `libdbus-1-3` bzw. `dbus`); fehlt der Dienst, bleibt das Token nur im Speicher. Windows Credential Manager (`windows-native`) | `crates/lumen-net/src/token_store.rs` |
| Speicher | `lumen_raw::alloc::configure()` am Anfang von `main`, vor allen Threads (gleich wie `lumen-bench`): glibc-mmap-Schwelle fest 16 MiB (nur glibc) | `app/lumen/src/main.rs`, `crates/lumen-raw/src/alloc.rs` |

Linux-Zielsysteme: x86_64 mit Wayland und X11. Windows: 10/11 x86_64, MSVC-Target.
Der Windows-Build entsteht als Cross-Build auf testbox (`cargo-xwin`, `clang-cl`).

### Paketierung

Paketierung ist Meilenstein N10 und noch offen ([Roadmap](../../06-roadmap.md)). Geplant laut
Spec: AppImage, AUR-PKGBUILD und `.deb` für Linux, NSIS-Installer für Windows (unsigniert in v1).
Artefakte liegen auf dem VPS **flach** in `/srv/lumen/releases/` (kein Versionsordner), zusammen mit
`releases.json`. Der Ordner ist read-only in `lumen-web` gemountet; dessen nginx liefert ihn unter
`/downloads/` aus (`releases.json` mit `no-cache`, Installer mit langem `immutable`-Cache, deshalb
trägt jeder Dateiname die Version). Download-Seite und Format gibt es seit N9; Format und Regeln
stehen im Kopfkommentar von `frontend/src/download/releases.ts`:

- `name` ist nur ein Dateiname (`[A-Za-z0-9][A-Za-z0-9._+-]{0,199}`, kein `/`, kein `..`) und enthält
  die Version als eigenes Segment (`Lumen-0.1.0-x86_64.AppImage`, `Lumen-0.1.0-setup.exe`).
- `sha256` sind genau 64 Hex-Zeichen, kleingeschrieben (Windows-Werkzeuge schreiben groß: umwandeln).
- `kind` `[a-z0-9-]{1,32}`, `size` ganze Bytes, `version` `X.Y.Z[-pre]`, `date` `JJJJ-MM-TT`.
- Ein einziger ungültiger Eintrag macht die ganze Datei ungültig („Noch keine Version verfügbar.“);
  `deploy.sh` prüft nur, dass `releases.json` 200 oder 404 liefert.

Das Linux-Paket muss `libdbus-1.so.3` als Abhängigkeit nennen (Schlüsselbund, siehe oben).

## 7.2 Ordner und Dateien auf dem Nutzerrechner

### Daten-, Konfig- und Cache-Ordner

Die Ordner bestimmt `lumen-sidecar::app_dirs` ohne die Crate `dirs`.

| Funktion | Linux | Windows | Umlenkung |
|---|---|---|---|
| `data_dir()` | `$XDG_DATA_HOME/lumen`, sonst `~/.local/share/lumen` | `FOLDERID_LocalAppData\Lumen` | `LUMEN_DATA_DIR` |
| `config_dir()` | `$XDG_CONFIG_HOME/lumen`, sonst `~/.config/lumen` | `FOLDERID_LocalAppData\Lumen` | `LUMEN_CONFIG_DIR` |
| `cache_dir()` | `$XDG_CACHE_HOME/lumen`, sonst `~/.cache/lumen` | `FOLDERID_LocalAppData\Lumen\cache` | `LUMEN_CACHE_DIR` |

Eine gesetzte, nicht leere `LUMEN_*`-Variable ersetzt das Ergebnis vollständig, auch unter
Windows. Eine XDG-Variable zählt nur, wenn sie absolut ist.

### Inhalt der Ordner

| Ort | Datei | Zweck |
|---|---|---|
| `data_dir()` | `catalog.sqlite` | SQLite-Katalog. Schema-Version `KNOWN_VERSION` 2 (Migrationen `001_init.sql`, `002_presets.sql`), `application_id` 0x4C554D4E, WAL, `synchronous=NORMAL`, `foreign_keys` |
| `data_dir()` | `catalog.lock` | Exklusive Sperre. Eine zweite Instanz bekommt eine Fehlerseite |
| `data_dir()` | `backups/catalog-v{alt}-{JJJJMMTT-hhmmss}.sqlite` | Sicherung vor jeder Migration, die letzten 3 bleiben |
| `data_dir()` | `sidecars/<32 hex>.lumen` | Ausweichordner für Begleitdateien, wenn der Fotoordner nicht beschreibbar ist |
| `config_dir()` | `settings.toml` | Einstellungen, z. B. `[import] xmp_write`, `xmp_label_names` |
| `cache_dir()` | `thumbs.sqlite` | 400er-Vorschaubilder (eingebettete Kamera-Vorschau aus dem Import) |
| `cache_dir()` | `thumbs/ab/cd/<id>-<sig>-1600.jpg` | Große Vorschaubilder, bei Bedarf ab Kachel × dpr ≥ 480 Gerätepixel |

Der Katalog wird nie von einer älteren Version migriert und nie ohne Sicherung. Beim sauberen
Schließen läuft höchstens einmal je 24 h zusätzlich `VACUUM INTO` (Ruling 11 im
[N6-Ledger](../../superpowers/plans/2026-12-05-n6-ledger.md)). Eine fremde Datei mit anderer
`application_id` wird nie angefasst.

### Dateien neben den Fotos

| Datei | Regel |
|---|---|
| Original (`*.NEF` usw.) | Wird nie geschrieben (Anti-Ziel) |
| `<exakter Dateiname>.lumen` | Begleitdatei, z. B. `DSC_0001.NEF.lumen`. Inhalt `lumenSidecar: 1`, `writer`, `savedAt`, `image`, `editState`; Schema `schemas/lumen-sidecar.schema.json` |
| `<base>.xmp` | Nur `xmp:Rating` und `xmp:Label`, nur wenn `xmp_write` an ist (Standard an). Nie `<name>.xmp`, nie andere Felder |
| `Export/` | Standardziel des Exports neben dem Original (`lumen_export::EXPORT_DIR`). Ordner dieses Namens unterhalb einer Wurzel kommen nie in den Katalog (E17) |

Auf einer Speicherkarte schreibt Lumen nichts, auch keine `.lumen` oder `.xmp` (A47). Der
Kamera-Import kopiert nach `<Fotowurzel>/JJJJ/JJJJ-MM-TT/`. Dateien auf `Removable`- oder
`Network`-Volumes werden nie per mmap gelesen; Kartendateien unter Linux mit `O_NOATIME`.
Ein ausgehängtes Laufwerk gilt als offline, nie als „fehlt“.

### Umgebungsvariablen der App

| Variable | Wirkung |
|---|---|
| `LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR`, `LUMEN_CACHE_DIR` | Lenken Daten-, Konfig- bzw. Cache-Ordner um |
| `LUMEN_CARD_ROOTS` | Pfadliste wie `PATH`, ersetzt die Kartenerkennung (Tests, Selbsttest) |
| `LUMEN_RESTARTS`, `LUMEN_RESTART_AT` | Neustart-Zähler nach Grafikfehler, siehe [Konzepte](08-querschnittliche-konzepte.md#82-fehlerbehandlung) |
| `LUMEN_DIAG` | `frames`, `library` (mit `LUMEN_DIAG_PHASE`) oder `loupe` (mit `LUMEN_DIAG_DIR`): Messläufe, schreiben `lumen-diag.json` |
| `LUMEN_SERVER_URL` | Ersetzt `settings.toml` `[net] server` (Standard `https://lumen.mr-development.de`); nur `https://`, außer `127.0.0.1`/`localhost` |
| `SSL_CERT_FILE`, `SSL_CERT_DIR` | Nur Linux: ersetzen die System-Wurzelzertifikate für `lumen-net` (gesetzt = nur diese Datei/Ordner) |
| `LUMEN_OPENMP` | Nur Build: OpenMP an/aus |
| `LUMEN_LIBOMP_DIR` | Nur Windows-Build: Ordner mit `libomp.lib` |

Für Messläufe und Tests gilt: `LUMEN_DATA_DIR` und `LUMEN_CACHE_DIR` auf frische Ordner setzen,
sonst öffnet `lumen` den Nutzerkatalog.

## 7.3 Build- und Testumgebung

Tests und schwere Builds laufen nicht auf dem Entwicklungsrechner (CachyTop), sondern auf
testbox. GitHub Actions sind abgeschaltet; CI läuft über `tb-ci`.

```mermaid
flowchart LR
    subgraph Dev["CachyTop (Entwicklung, Reference-Profil)"]
        SRC["Repo lumen-light"]
    end
    GH["GitHub<br/>(Commit-Status tb-ci)"]
    subgraph TB["testbox (LAN, UHD 630, Mesa anv)"]
        RUN["tb-run<br/>(Slots, FIFO)"]
        CI["tb-ci-Daemon<br/>→ ./ci.sh"]
        BENCH["lumen-bench --gate testbox"]
        XWIN["build-windows.sh<br/>(cargo-xwin, clang-cl)"]
        subgraph USB["USB-Platte /srv/tbdata"]
            KORPUS["archive/work/lumen-raw-samples"]
            LIBOMP["libomp-win (conda llvm-openmp)"]
        end
        subgraph VM["Windows-VM (tb-win, dockur)"]
            WARP["DX12-WARP<br/>install.bat, Selbsttest"]
        end
    end
    SRC -- "rsync (Excludes!)" --> RUN
    GH -- "Poll je Minute" --> CI
    CI --> RUN
    RUN --> BENCH
    RUN --> XWIN
    KORPUS -. "Symlink tests-fixtures/raw-samples" .-> RUN
    LIBOMP -. "LUMEN_LIBOMP_DIR" .-> XWIN
    XWIN -- ".win-test/share" --> VM
    CI -- "Status" --> GH
```

| Knoten | Rolle |
|---|---|
| CachyTop | Entwicklung; Profil `reference` der Gates (z. B. `export_ms` hart < 3 000 ms) |
| testbox | Läufe nur über `tb-run`. `ci.sh` = Desktop- (`make -C desktop ci`: fmt, clippy `-D warnings`, test, deny), Frontend- und Backend-Gates. Danach `lumen-bench --gate testbox --retry-red-frames --runs 5`, `lumen-bench catalog --gate testbox --quick`, `lumen-bench catalog-batch` |
| Korpus | `/srv/tbdata/archive/work/lumen-raw-samples` auf der USB-Platte (`nofail`). `tests-fixtures/raw-samples` ist dort ein Symlink. Jeder rsync braucht `--exclude tests-fixtures/raw-samples` |
| Windows-VM | `tb-win run lumen …/desktop/.win-test --until install-result.txt`. Keine GPU, wgpu läuft auf DX12-WARP: nur Funktion, keine Leistung. N7: 175 Testbinaries plus Selbsttest im echten Fenster |
| Bench-Daten | `~/work/lumen-bench-data` (Katalog-Korpus ~2,7 GB, Lupen-Korpus), nie tmpfs |

Build-Hinweise für die Platte von testbox: `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
CARGO_PROFILE_TEST_DEBUG=0` für `make ci` und den Windows-Build. Die Teststrategie im Detail steht
in [Konzepte, Abschnitt Teststrategie](08-querschnittliche-konzepte.md#89-teststrategie), die
Grenzwerte in den [Qualitätsanforderungen](10-qualitaetsanforderungen.md).
