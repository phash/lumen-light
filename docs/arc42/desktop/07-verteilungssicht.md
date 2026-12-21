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
| `lumen.exe` (Windows) | Wie `lumen`, Cross-Build mit `cargo-xwin`, dazu `libomp.dll` | Windows-VM (Selbsttest im echten Fenster); seit N10 Nutzerrechner unter Windows über das NSIS-Setup |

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

### Paketierung (N10)

Seit N10 baut `desktop/scripts/release.sh build` auf testbox (über `tb-run`) alle drei Pakete aus
einem sauberen Commit auf `origin/main` und legt sie mit `releases.json`, `SHA256SUMS`, `PKGBUILD` und
`COMMIT` unter `dist/release-<v>/` ab. Einzige Versionsquelle ist `version` in
`desktop/app/lumen/Cargo.toml`. `release.sh publish <v>` lädt nur nach Manuels Freigabe je Version hoch
(Tag `v<v>` zuerst, dann Pakete per Temp-Name und `mv -n`, zuletzt `releases.json` atomar).

| Paket | Name | Bau | Inhalt und Regeln |
|---|---|---|---|
| AppImage | `Lumen-<v>-x86_64.AppImage` | `release-linux.sh` im Container `ubuntu:22.04` (Digest gepinnt, `desktop/packaging/linux/Dockerfile`), Cargo-Ziel im Volume `lumen-release-target` | Statische Typ-2-Laufzeit (kein `libfuse2`), gebündelt nur `libgomp.so.1`, `AppRun` setzt nur `LD_LIBRARY_PATH` |
| `.deb` | `lumen_<v>_amd64.deb` | dasselbe Binary | `/usr/bin/lumen`, `.desktop`, hicolor-Icons, Lizenzen unter `/usr/share/doc/lumen/`; keine Maintainer-Skripte. `Depends` aus `dpkg-shlibdeps` plus `libvulkan1`, `libxkbcommon0` (per `dlopen` geladen); `Recommends: xdg-desktop-portal \| zenity, xdg-utils` |
| NSIS-Setup | `Lumen-<v>-setup.exe` | `release-windows.sh`: `cargo-xwin` mit Control Flow Guard, Ziel `~/work/lumen-release-target-win`, `makensis` | Seit N11 zwei Installationsarten (siehe unten). Schalter `/S`, `/AllUsers`, `/CurrentUser`, `/Desktop`, `/D=`. Neben `lumen.exe` liegen `libomp.dll` und app-lokal `vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll` |
| PKGBUILD | `lumen-bin` | `release.sh` füllt `desktop/packaging/aur/PKGBUILD.in` aus | Quelle ist das `.deb` von `/downloads/`; nur im Repo, nicht im AUR |

Die glibc-Untergrenze ist 2.35 (Ubuntu 22.04, Debian 12): `release-linux.sh` bricht ab, wenn ein
Symbol `GLIBC_2.36` oder höher verlangt. Jedes Paket enthält `LICENSE` (AGPL), die
Plugin-Ausnahme, `THIRD-PARTY-LICENSES` (`cargo about` 0.9.3), LibRaw unter LGPL-2.1, die
Noto-Lizenz (OFL), unter Windows die LLVM-OpenMP- und die VC-Laufzeit-Lizenz, und `SOURCE` bzw.
`SOURCE.txt` mit Repo-URL und Tag `v<v>`.

**Installationsarten unter Windows (N11).** Das Setup startet immer ohne Adminrechte
(`RequestExecutionLevel user`); die erste Seite fragt „Nur für mich (empfohlen, keine Adminrechte
nötig)“ oder „Für alle Benutzer dieses PCs (Adminrechte nötig)“.

| Art | Programmordner | Uninstall-Eintrag | Verknüpfungen | Rechte |
|---|---|---|---|---|
| Nur für mich | `%LOCALAPPDATA%\Programs\Lumen` | `HKCU\…\Uninstall\Lumen` | Startmenü/Desktop des Benutzers | keine |
| Für alle | `$PROGRAMFILES64\Lumen` | `HKLM\…\Uninstall\Lumen` (64-Bit-Ansicht) | Startmenü/Desktop aller Benutzer (`SetShellVarContext all`) | UAC: das Setup startet sich per `ExecShellWait runas` mit `/AllUsers /S` erhöht neu |

Die Datenablage (Katalog, Einstellungen, Lumen-Ordner) bleibt immer pro Benutzer; der Deinstaller
fasst sie nie an. „Lumen starten“ auf der Abschlussseite läuft über `explorer.exe`, also nie erhöht.
Ein Wechsel der Art entfernt die vorhandene Installation im Abschnitt Install (Exit-Code des alten
Deinstallers und dessen Schlüssel werden geprüft); es bleibt genau eine Kopie. `/S` ohne Schalter
behält die Art der einzigen vorhandenen Installation, sonst „Nur für mich“. Exit-Codes: 0 ok, 2 Lumen
läuft, 3 die andere Art konnte nicht entfernt werden (es wurde nichts installiert), 4 Adminrechte
fehlen bei `/S`. Regeln prüft `desktop/scripts/nsis-test.sh` (Gate `ops`), Laufzeit der VM-Test
`desktop/.win-test-install/oem/install.bat` (Schritte 0 und 10–17; die VM hat UAC aus, die
UAC-Rückfrage prüft Manuel von Hand).

**C-/C++-Laufzeit unter Windows**: `+crt-static` zusammen mit Control Flow Guard stürzt unter
`cargo-xwin` in `ntdll` mit `0xC0000409` ab (auch bei einem Hallo-Welt-Programm). Deshalb liefert der
Installer die VC-Laufzeit app-lokal aus (`vc14_runtime` 14.52 von conda-forge, SHA-256 gepinnt). Die
UCRT (`api-ms-win-crt-*`) gehört zu Windows 10/11.

Prüfungen beim Bau: höchstes GLIBC, `ldd` ohne `not found`, `lumen --version` aus Container, entpacktem
`.deb` und AppImage, `desktop-file-validate`, `.DirIcon`, CFG-Kennzeichen in `lumen.exe`, Importe von
`lumen.exe` und `libomp.dll`, `makensis -WX`, `releases.json` per `frontend/scripts/check-releases.mjs`
(nutzt den Parser der Download-Seite). Installationstests: `desktop/scripts/n10-install-test.sh
deb|appimage|pkgbuild` (Linux) und `desktop/.win-test-install/oem/install.bat` über
`tb-win run lumen-n10-install` (Windows-VM). Messwerte stehen im Ledger
`docs/superpowers/plans/2026-12-20-n10-ledger.md`.

Ablage auf dem VPS **flach** in `/srv/lumen/releases/` (kein Versionsordner), zusammen mit
`releases.json`. Der Ordner ist read-only in `lumen-web` gemountet; dessen nginx liefert ihn unter
`/downloads/` aus (`releases.json` mit `no-cache`, Installer mit langem `immutable`-Cache, deshalb
trägt jeder Dateiname die Version und eine abgelegte Datei wird nie überschrieben). Format und Regeln
stehen im Kopfkommentar von `frontend/src/download/releases.ts`:

- `name` ist nur ein Dateiname (`[A-Za-z0-9][A-Za-z0-9._+-]{0,199}`, kein `/`, kein `..`) und enthält
  die Version als eigenes Segment (`Lumen-0.1.0-x86_64.AppImage`, `Lumen-0.1.0-setup.exe`).
- `sha256` sind genau 64 Hex-Zeichen, kleingeschrieben (Windows-Werkzeuge schreiben groß: umwandeln).
- `kind` `[a-z0-9-]{1,32}`, `size` ganze Bytes, `version` `X.Y.Z[-pre]`, `date` `JJJJ-MM-TT`.
- Ein einziger ungültiger Eintrag macht die ganze Datei ungültig („Noch keine Version verfügbar.“);
  `deploy.sh` prüft nur, dass `releases.json` 200 oder 404 liefert. Die App liest dieselbe Datei für
  den Update-Hinweis (Opt-in, Rust-Parser mit denselben Testvektoren `schemas/fixtures/releases/`).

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

**Lumen-Ordner (N11).** `settings.toml` `[storage] dir = "<absoluter Pfad>"` legt Daten- und
Cache-Ordner zusammen an einen frei gewählten Ort (`data_dir = dir`, `cache_dir = dir/cache`), etwa
eine zweite Platte. Je Wurzel gilt Umgebungsvariable vor Einstellung vor Plattform-Standard
(`app_dirs::storage_roots`). `settings.toml` und der Schlüsselbund bleiben im Konfigordner. Fehlt der
eingestellte Ordner beim Start, legt Lumen nichts an und zeigt „Lumen-Ordner nicht erreichbar“. Nach
dem Verschieben merken `moved_from`/`moved_from_cache` den alten Ort bis „Alte Daten löschen“ oder
„Schließen“.

### Inhalt der Ordner

| Ort | Datei | Zweck |
|---|---|---|
| `data_dir()` | `catalog.sqlite` | SQLite-Katalog. Schema-Version `KNOWN_VERSION` 4 (Migrationen `001_init.sql`, `002_presets.sql`, `003_marketplace.sql`, `004_sharpness.sql`), `application_id` 0x4C554D4E, WAL, `synchronous=NORMAL`, `foreign_keys` |
| `data_dir()` | `catalog.lock` | Exklusive Sperre. Eine zweite Instanz bekommt eine Fehlerseite |
| `data_dir()` | `backups/catalog-v{alt}-{JJJJMMTT-hhmmss}.sqlite` | Sicherung vor jeder Migration, die letzten 3 bleiben |
| `data_dir()` | `sidecars/<32 hex>.lumen` | Ausweichordner für Begleitdateien, wenn der Fotoordner nicht beschreibbar ist |
| `config_dir()` | `settings.toml` | Einstellungen, z. B. `[import] xmp_write`, `xmp_label_names`, `[storage] dir` (N11), `[library.filter] sharpness` (N11) |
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
| `LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR`, `LUMEN_CACHE_DIR` | Lenken Daten-, Konfig- bzw. Cache-Ordner um; gewinnen je Wurzel über `[storage] dir`; mit einer gesetzten Wurzel ist „Lumen-Ordner verschieben“ aus |
| `LUMEN_RESTART_VIEW` | Nach einem Neustart (Grafikfehler, Verschieben des Lumen-Ordners) wieder in der Bibliothek starten |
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
| Korpus | `/srv/tbdata/archive/work/lumen-raw-samples` auf der USB-Platte (`nofail`). `tests-fixtures/raw-samples` ist dort ein Symlink. Jeder rsync braucht `--exclude tests-fixtures/raw-samples`, seit N10 auch `--exclude desktop/.win-test-install/share --exclude /dist` |
| Windows-VM | `tb-win run lumen …/desktop/.win-test --until install-result.txt`. Keine GPU, wgpu läuft auf DX12-WARP: nur Funktion, keine Leistung. N7: 175 Testbinaries plus Selbsttest im echten Fenster |
| Paketbau (N10) | `release.sh build` über `tb-run`: Container-Image `lumen-release-linux:1.100.0`, Volume `lumen-release-target` (Cargo-Ziel Linux), `~/work/lumen-release-target-win` (Cargo-Ziel Windows), `~/work/lumen-release-cache` (gepinnte `vc14_runtime`). Installationstest Windows: `tb-win run lumen-n10-install …/desktop/.win-test-install` |
| Bench-Daten | `~/work/lumen-bench-data` (Katalog-Korpus ~2,7 GB, Lupen-Korpus), nie tmpfs |

Build-Hinweise für die Platte von testbox: `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
CARGO_PROFILE_TEST_DEBUG=0` für `make ci` und den Windows-Build. Die Teststrategie im Detail steht
in [Konzepte, Abschnitt Teststrategie](08-querschnittliche-konzepte.md#89-teststrategie), die
Grenzwerte in den [Qualitätsanforderungen](10-qualitaetsanforderungen.md).
