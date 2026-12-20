# N10 · Paketierung, Download, Onboarding, Update-Hinweis

Stand 2026-12-19. Meilenstein N10 der Desktop-Phase (Roadmap `docs/06-roadmap.md`, Desktop-Spec
`2026-11-27-desktop-native-rust-design.md`, Abschnitte „Paketierung und Verteilung“, „lumen-net“
Update-Check, „app/lumen“ Onboarding-Tour, Entscheidungen 6 und 7).

## Absicht

Lumen soll sich über `https://lumen.mr-development.de/download` herunterladen und installieren lassen,
unter Linux und Windows, ohne Rust-Toolchain und ohne Kenntnis des Repos. Die Download-Seite und die
Ablage stehen seit N9 (Format `releases.json` bindend, `/srv/lumen/releases` flach, nginx liefert
`/downloads/`). Es fehlen die Pakete selbst, ein wiederholbarer Weg, sie zu bauen und abzulegen,
und das, was eine neue Nutzerin beim ersten Start braucht.

Auslöser: Manuel wollte nach dem N9-Deploy Download und Installation auf seinem PC (CachyOS) und auf
testbox (Ubuntu 26.04) testen; das ging nicht, weil es kein Paket gibt. Manuel hat die Entscheidungen
in diesem Dokument an Claude übergeben („ok“ auf das Angebot, ohne Fragen loszulegen). Alles unten,
was nicht aus der Desktop-Spec oder N9 stammt, ist deshalb als **Claude-Entscheidung** markiert und
von Manuel bei der Durchsicht zu prüfen.

## Ziele

1. **Linux-Pakete**: AppImage (x86-64) und `.deb` (amd64) aus demselben Binary; dazu ein
   `PKGBUILD` für `lumen-bin` im Repo (Arch/CachyOS), lokal mit `makepkg` getestet.
2. **Windows-Installer**: NSIS-Setup (x86-64, unsigniert), Installation ohne Adminrechte.
3. **Release-Skript**: baut alle Pakete reproduzierbar auf testbox, schreibt `releases.json` nach dem
   N9-Format und legt auf ausdrückliche Freigabe alles auf dem VPS ab.
4. **Onboarding** beim ersten Start (Dialog, jederzeit wieder aufrufbar).
5. **Update-Hinweis** (Opt-in): liest `releases.json`, zeigt bei neuerer Version einen Hinweis mit Link
   zur Download-Seite. Kein Selbst-Update (Desktop-Spec Entscheidung 6).
6. **Erste veröffentlichte Version `0.1.0`** auf der Download-Seite, heruntergeladen und installiert auf
   CachyTop, testbox und in der Windows-VM.

## Nicht-Ziele

- Code-Signatur (Windows unsigniert, Desktop-Spec Entscheidung 7; die SmartScreen-Erklärung steht seit
  N9 auf der Download-Seite).
- Selbst-Update, Delta-Updates, Hintergrund-Downloads.
- macOS, arm64, Flatpak, Snap, RPM.
- Veröffentlichung des `PKGBUILD` im AUR (öffentlich, eigener Schritt mit Manuels Freigabe).
- Telemetrie jeder Art; Absturzberichte.
- `minClientVersion` beim Veröffentlichen erzwingen (N9 Ruling R17 bleibt offen).
- Einstellungsseite in der App (bleibt `settings.toml` plus die Schalter, die N10 braucht).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es technisch läuft)

- Deinstallieren löscht Katalog, Einstellungen, Vorschaubild-Cache, Begleitdateien oder Fotos.
- Die App baut ohne Zustimmung eine Netzverbindung auf (Update-Check nur nach Opt-in oder auf
  ausdrücklichen Klick).
- Eine abgelegte `releases.json`, die die Download-Seite nicht annimmt (Seite zeigt dann „Noch keine
  Version verfügbar.“), oder eine `releases.json`, die auf eine Datei zeigt, die noch nicht
  vollständig auf dem Server liegt.
- Ablage auf dem VPS ohne Manuels ausdrückliche Freigabe je Version.
- Ein Linux-Paket, das nur auf der Build-Maschine startet (zu neue glibc).

## Randbedingungen (fest)

- Ablage flach in `/srv/lumen/releases/`, `releases.json` daneben; Format und Regeln im Kopfkommentar
  von `frontend/src/download/releases.ts` (N9, R22). Dateinamen tragen die Version als eigenes
  Segment; `sha256` kleingeschrieben. Installer werden mit langem `immutable`-Cache ausgeliefert,
  `releases.json` mit `no-cache`: **eine einmal abgelegte Datei wird nie überschrieben**, neue Inhalte
  bekommen eine neue Version.
- Der Ordner gehört `musikersuche:musikersuche` (seit 2026-12-19), Ablage per `rsync`/`ssh` ohne sudo.
- Builds auf testbox über `tb-run` (CLAUDE.md), Windows-Funktionstest über `tb-win`. Build-Umgebung
  `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` gilt für Test-Builds;
  Release-Builds nutzen das Release-Profil.
- Windows-Build mit `cargo-xwin` und `LUMEN_LIBOMP_DIR` (wie `build-windows.sh`); `libomp.dll` muss
  neben `lumen.exe` liegen.
- Laufzeit-Abhängigkeiten Linux: `libdbus-1.so.3` (Schlüsselbund, arc42 desktop/07), Vulkan-Loader
  `libvulkan.so.1`, `libgomp.so.1` (OpenMP, LibRaw), Wayland/X11 über winit (`libxkbcommon`,
  `libwayland-client` bzw. X11-Bibliotheken, per `dlopen`).
- Version: einzige Quelle ist `version` von `desktop/app/lumen/Cargo.toml` (heute `0.1.0`); `lumen
  --version` (`strings::VERSION_TEXT`) und `lumen-net` (`minClientVersion`-Vergleich) lesen sie schon.
- UI-Texte deutsch mit echten Umlauten, alle in `strings.rs`; Test-IDs in `ui/ids.rs`; Befehle über
  den `CommandBus`.

## Ansätze

**A · Eigene Skripte je Format, Build auf testbox (gewählt).** `appimagetool` (statische
Typ-2-Laufzeit), `dpkg-deb`, `makensis`; ein Treiber-Skript `desktop/scripts/release.sh`. Volle
Kontrolle über Inhalt, Pfade und Abhängigkeiten; wenig neue Werkzeuge; passt zu `build-windows.sh`.
Kostet etwas mehr eigenen Shell-Code.

**B · `cargo-packager`.** Ein Werkzeug für AppImage/deb/NSIS aus `Cargo.toml`-Metadaten. Weniger
eigener Code, aber das AppImage-Bündeln (linuxdeploy) zieht Bibliotheken nach Heuristik mit (u. a.
Vulkan/Mesa-Teile, die nicht ins Paket gehören), der NSIS-Teil braucht unter Linux trotzdem
`makensis`, und Cross-Builds mit `cargo-xwin` plus eigener `libomp.dll` sind dort nicht vorgesehen.

**C · Nur Archive (`.tar.gz`/`.zip`).** Am billigsten, aber kein Startmenü/Desktop-Eintrag, keine
Deinstallation; widerspricht der Desktop-Spec (AppImage, `.deb`, NSIS).

Claude-Entscheidung: **A**, weil die Desktop-Spec die Formate festlegt, `build-windows.sh` den
Windows-Teil schon zur Hälfte kann und B gerade an den zwei schwierigen Stellen (Bibliotheken im
AppImage, Cross-NSIS) nicht hilft.

## Entwurf

### Linux-Build: alte glibc als Untergrenze (Claude-Entscheidung)

testbox hat glibc 2.43, CachyTop 2.44. Ein dort gebautes Binary startet auf Ubuntu 24.04 (2.39) oder
Debian 12 (2.36) nicht. Deshalb baut `release.sh` das Linux-Binary in einem Container
`ubuntu:22.04` (glibc 2.35) mit der gepinnten Toolchain aus `rust-toolchain.toml` und den
Build-Abhängigkeiten (libclang für bindgen, C/C++-Compiler für LibRaw). Der Container läuft über
`tb-run` auf testbox, `target/` liegt in einem eigenen Ordner (nicht im Test-`target/`). Ein Test im
Skript prüft mit `objdump -T`, dass kein Symbol eine glibc > 2.35 verlangt.

### AppImage

- Name `Lumen-<v>-x86_64.AppImage`, `kind` `appimage`.
- Statische Typ-2-Laufzeit (`appimagetool` mit eingebauter Laufzeit): braucht kein `libfuse2`
  (fehlt auf aktuellem Ubuntu).
- Inhalt (`AppDir`): `usr/bin/lumen`, `lumen.desktop`, Icon (`lumen.png` 256 px + `usr/share/icons/
  hicolor/*/apps/lumen.png`), `AppRun`, Lizenzen unter `usr/share/doc/lumen/`.
- Mitgebündelt nur `libgomp.so.1` (nicht überall installiert). Nicht gebündelt: glibc, Vulkan-Loader
  und Treiber, D-Bus, Wayland/X11, Fontconfig (Systembibliotheken; ein gebündelter Vulkan-Loader
  oder Mesa bricht GPU-Treiber).
- `AppRun` setzt nichts außer `LD_LIBRARY_PATH` auf den Bibliotheksordner des AppDir.

### `.deb`

- Name `lumen_<v>_amd64.deb`, `kind` `deb`. Gleiches Binary wie das AppImage.
- Pfade: `/usr/bin/lumen`, `/usr/share/applications/lumen.desktop`,
  `/usr/share/icons/hicolor/<n>x<n>/apps/lumen.png`, `/usr/share/doc/lumen/copyright` (+ Lizenzen).
- `Depends: libc6 (>= 2.35), libgomp1, libdbus-1-3, libvulkan1, libxkbcommon0` als Ausgangspunkt;
  die genaue Liste legt der Plan fest, geprüft mit `dpkg-shlibdeps` im Container. Grafiktreiber
  (Mesa/NVIDIA) sind keine Abhängigkeit.
- Keine Maintainer-Skripte (`postinst` usw.); Deinstallation entfernt nur Paketdateien.
- Installation laut Download-Seite: `sudo apt install ./lumen_<v>_amd64.deb`.

### `PKGBUILD` (`lumen-bin`, nur im Repo)

`desktop/packaging/aur/PKGBUILD`: Quelle ist das `.deb` von `/downloads/` mit `sha256sums` aus dem
Release; entpackt `data.tar` nach `$pkgdir`. `depends=(gcc-libs dbus vulkan-icd-loader libxkbcommon)`.
Das Release-Skript füllt Version und Prüfsumme aus. Test: `makepkg -si` auf CachyTop gegen die
veröffentlichte Datei. Kein Upload ins AUR in N10.

### Windows-Installer (NSIS)

- Name `Lumen-<v>-setup.exe`, `kind` `nsis` (Beispiel im N9-Format).
- Build: `lumen.exe` per `cargo-xwin` Release-Profil, wie `build-windows.sh` (Control Flow Guard,
  `LUMEN_LIBOMP_DIR`), dann `makensis` auf testbox (`apt install nsis`, NOPASSWD-sudo vorhanden).
- **Installation pro Benutzer ohne Adminrechte** (Claude-Entscheidung): Ziel
  `%LOCALAPPDATA%\Programs\Lumen`, `RequestExecutionLevel user`, Startmenü-Eintrag, optional
  Desktop-Verknüpfung (Checkbox, Standard aus), Eintrag in „Apps“ unter `HKCU\...\Uninstall`
  (Name, Version, Herausgeber, Icon, Größe, `UninstallString`, `QuietUninstallString`).
- Inhalt: `lumen.exe`, `libomp.dll`, Lizenzen, `uninstall.exe`.
- **C-/C++-Laufzeit**: statisch (`+crt-static`) für Rust und das LibRaw-C++, damit kein
  VC++-Redistributable nötig ist. Geht das mit LibRaw/`cc` nicht sauber, legt der Installer die
  benötigten `vcruntime140*.dll`/`msvcp140.dll` app-lokal neben `lumen.exe` (Plan entscheidet nach
  Prüfung mit `dumpbin /dependents` bzw. `llvm-readobj --coff-imports`; Ergebnis ins Ledger).
- Läuft Lumen beim Installieren/Deinstallieren noch, bittet das Setup, es zu schließen: Prüfung, ob
  sich `lumen.exe` im Zielordner umbenennen lässt (gesperrt, solange es läuft), dann „Wiederholen/
  Abbrechen“; kein Abschießen, keine Änderung an der App.
- Deinstallieren entfernt nur Programmdateien, Verknüpfungen und den Registry-Eintrag; nie
  `%LOCALAPPDATA%\Lumen` (Katalog, Einstellungen, Cache).
- Stille Installation `/S` und `/D=<Ziel>` für die VM.

### Icon und Desktop-Integration

Quelle `frontend/public/lumen-icon.svg` (Claude-Entscheidung: gleiches Zeichen wie die Website). Ein
Skript erzeugt daraus einmalig PNGs (16, 32, 48, 64, 128, 256, 512) und `lumen.ico`
(16–256) unter `desktop/packaging/icons/`; die Ergebnisse werden eingecheckt (kein SVG-Renderer im
Build). Die App setzt das Fenster-Icon über `ViewportBuilder::with_icon` (256er PNG per
`include_bytes!`), Windows bekommt das `.ico` als Ressource in `lumen.exe` (`winresource` im
`build.rs` von `app/lumen`, nur für `target_os = "windows"`), zusammen mit Versionsinfo.

`lumen.desktop`: `Name=Lumen`, `GenericName=RAW-Entwickler`, `Comment=Fotos entwickeln und
verwalten`, `Exec=lumen %f`, `Icon=lumen`, `Categories=Graphics;Photography;`, `MimeType` für
gängige RAW-Typen und JPEG/PNG/TIFF (Liste aus `lumen_core::formats::SUPPORTED_EXT`, vom Skript
erzeugt, Test hält Gleichstand), `StartupWMClass=lumen` (passend zu eframe `app_id`).

`.deb` und `PKGBUILD` empfehlen (`Recommends` bzw. `optdepends`) `xdg-desktop-portal` oder `zenity`
(Dateidialog über `rfd` ohne GTK) und `xdg-utils` (`xdg-open` für Login und Download-Seite); ohne
sie tut „Ordner hinzufügen …“ nichts.

Öffnen mit Dateiargument: `cli.rs` nimmt Pfade an, öffnet aber nur den ersten (`cli.rs` `warn_extra`,
`open_ui.rs`). Deshalb `Exec=lumen %f` (eine Datei je Aufruf). Läuft Lumen schon, landet ein zweiter
Prozess auf der Fehlerseite „Katalog gesperrt“; für 0.1.0 bewusst so (bekannte Einschränkung in den
Release-Notizen), Weiterreichen an die laufende Instanz ist ein späterer Schritt.

### Lizenzen

Jedes Paket enthält `THIRD-PARTY-LICENSES` (Rust-Abhängigkeiten per `cargo about generate` oder
gleichwertig aus `cargo metadata` + Lizenztexten), LibRaw-Lizenz, LLVM-OpenMP-Lizenz (Windows),
Noto-Schrift (OFL) und die Lumen-Lizenz: `LICENSE` (voller AGPL-3.0-Text) plus
`LICENSES/AdditionRef-Lumen-Plugin-Exception.txt`. LibRaw wird statisch gelinkt und ist dual LGPL-2.1 / CDDL-1.0.
**Claude-Entscheidung, von Manuel zu prüfen**: Auslieferung unter **LGPL-2.1**, weil Lumen
AGPL-3.0-or-later ist und CDDL nach Lesart der FSF mit der GPL-Familie unverträglich ist; LGPL-2.1 lässt
sich mit (A)GPL-3.0 kombinieren. Der Hinweis nennt LibRaw 0.22.3 (unverändert, vendored unter
`desktop/crates/libraw-sys/vendor/`).

**Quellcode-Angebot (AGPL)**: Das Repo `phash/lumen-light` ist öffentlich. Jedes Paket nennt in
`usr/share/doc/lumen/SOURCE` bzw. im Installer-Ordner `SOURCE.txt` die URL des Repos und den Tag
`v<v>`; die App zeigt den Link im Hilfe-Dialog („Über Lumen“). Deshalb gehört das Pushen des Tags
zum Publish (eine Freigabe für beides).

### Release-Skript

`desktop/scripts/release.sh` mit zwei Schritten:

- `release.sh build` (auf testbox über `tb-run`): Version aus `Cargo.toml`, sauberer Git-Stand
  (kein Bauen aus geänderten Dateien), Linux-Build im Container, Windows-Build per `cargo-xwin`,
  Pakete erzeugen, Prüfungen (glibc-Untergrenze, `lumen --version` aus AppImage und aus entpacktem
  `.deb` gleich Version, `dpkg-deb --info`, NSIS-Build ohne Warnung), dann
  `dist/release-<v>/{Dateien, releases.json, SHA256SUMS}`. `releases.json` hat `version`, `date`
  (UTC heute) und alle drei Dateien mit `size` und kleingeschriebenem `sha256`.
- `release.sh publish <v>` (läuft auf dem Rechner mit SSH-Zugang zum VPS, **nur nach Manuels
  Freigabe**): bricht ab, wenn eine Datei gleichen Namens mit anderem Inhalt schon auf dem VPS liegt;
  lädt zuerst die Pakete hoch (Temp-Name, dann `mv`), prüft auf dem VPS `sha256sum`, legt dann
  `releases.json` als Temp-Datei ab und benennt sie atomar um. Danach Abruf über
  `https://lumen.mr-development.de/downloads/…` und Prüfsummenvergleich.

**Prüfung von `releases.json`**: Die Regeln stehen heute nur in TypeScript. Claude-Entscheidung: ein
kleines Node-Skript `frontend/scripts/check-releases.mjs` (ohne Abhängigkeiten, importiert die
Regeln nicht doppelt, sondern nutzt den kompilierten Parser aus `src/download/releases.ts` über
`tsx`/`vite-node`, was im Frontend schon vorhanden ist) prüft die Datei vor dem Publish; der Plan
wählt den konkreten Weg. Abweichung = Abbruch.

Alte Versionen bleiben auf dem VPS liegen (Links in alten Foren/Chats bleiben gültig); Aufräumen ist
Handarbeit. `releases.json` nennt nur die neueste Version.

Git: `release.sh build` setzt keinen Tag, baut aber nur von einem Commit, der auf `origin/main` liegt.
`release.sh publish` legt den Tag `v<v>` auf diesen Commit und pusht ihn vor dem Hochladen der Pakete
(Quellcode-Angebot muss stimmen, sobald die Pakete abrufbar sind).

### Onboarding (Claude-Entscheidung: Dialog statt Coach-Marks)

Beim ersten Start (in `settings.toml` fehlt `[onboarding] done = true`) zeigt die App über der
Bibliothek einen modalen Dialog mit drei Seiten, Knöpfe „Weiter“/„Zurück“/„Überspringen“, Esc =
Überspringen:

1. **Willkommen**: was Lumen ist (RAW-Entwickler, nicht destruktiv: Originale bleiben unverändert,
   Bearbeitungen im Katalog und in `.lumen`-Begleitdateien neben dem Foto), wo der Katalog liegt
   (Pfad anzeigen).
2. **Fotos hinzufügen**: Knopf „Ordner hinzufügen …“ (bestehender Befehl des Referenz-Imports) und
   Hinweis auf den Kamera-Import (Speicherkarte wird automatisch erkannt). Die Seite schließt den
   Dialog nicht; der Import läuft im Hintergrund weiter.
3. **Update-Hinweis**: Checkbox „Beim Start nach neuen Versionen suchen“ (Standard **aus**), ein Satz,
   was dabei übertragen wird (Abruf einer Datei von `lumen.mr-development.de`, keine Daten über
   Fotos), Hinweis auf Hilfe/Tastenkürzel (`?`).

„Fertig“ oder „Überspringen“ schreibt `done = true` (Überspringen setzt den Update-Schalter nicht).
Menü „Hilfe → Einführung anzeigen“ (`builtin.help.onboarding`) öffnet den Dialog wieder. Der Dialog
läuft über den bestehenden Esc-Stapel (`Overlay::Dialog`) und blockiert Tastenkürzel wie andere
Dialoge. Test-IDs `onboarding-*`. Diagnose-/Selbsttest-/Bench-Modi zeigen ihn nie.

### Update-Hinweis

- Einstellung `[update] check = true|false` (fehlt = nicht gefragt = aus), `last_check_at`
  (UTC, Sekunden), `dismissed = "<version>"`.
- Ist `check` an: höchstens einmal je 24 h, frühestens 10 s nach dem Start (nicht im ersten Frame,
  stört Katalog-Öffnen nicht), Auftrag an den Netz-Thread `lumen-net` (`LazyNet`, startet erst dann).
  Abruf `GET <server>/downloads/releases.json` ohne Anmeldung, ohne Cookies, mit denselben
  Zeitlimits wie andere Aufrufe. Die Regeln der Download-Seite gelten auch hier (Rust-Parser mit
  denselben Prüfungen, Testvektoren gemeinsam mit dem TS-Parser in
  `schemas/fixtures/releases/`); ungültige Datei = kein Hinweis.
- Ist `version` neuer als die eigene (SemVer, Vorabversionen zählen nur, wenn die eigene auch eine
  Vorabversion ist) und nicht `dismissed`: unaufdringlicher Hinweis in der Statuszeile/als Banner
  „Lumen <v> ist verfügbar.“ mit Knöpfen „Zur Download-Seite“ (öffnet `<server>/download` im
  System-Browser, gleicher Weg wie der Login) und „Ausblenden“ (setzt `dismissed`).
- Menü „Hilfe → Nach Updates suchen“ (`builtin.help.check_update`) prüft sofort, auch wenn `check`
  aus ist (ausdrücklicher Klick), und meldet auch „Lumen ist aktuell.“ bzw. „Prüfen fehlgeschlagen:
  …“.
- Fehler beim automatischen Prüfen bleiben still (nur Log), kein Wiederholen vor Ablauf der 24 h.
- Datenschutzerklärung der Website (`Datenschutz.tsx`): Absatz zum Update-Check (Abruf einer
  öffentlichen Datei, IP landet in Server-Logs wie bei jedem Seitenaufruf, keine Kennung).

### Download-Seite

- `KIND_NOTE` um `deb` ergänzen („Paket für Debian/Ubuntu (amd64).“) und Installationshinweis
  `sudo apt install ./<name>`.
- Reihenfolge je Plattform folgt `releases.json` (AppImage zuerst).
- Hinweis für Arch/CachyOS erst, wenn das AUR-Paket öffentlich ist (nicht in N10).

## Tests und Abnahme

- **Unit/kittest** (in `make -C desktop ci`): `releases.json`-Parser (Rust) gegen gemeinsame Vektoren,
  auch im TS-Test; Versionsvergleich; Update-Zustand (24-h-Regel, `dismissed`, Fehler still);
  Onboarding (erste Anzeige, Überspringen, Fertig, Wiederöffnen, Esc, keine Anzeige im
  Selbsttest); `.desktop`-MIME-Liste = `SUPPORTED_EXT`.
- **`lumen-net`-Test gegen den E2E-Stack** (`n9-e2e.sh`, nginx liefert dort eine Test-`releases.json`
  unter `/downloads/`): Update-Abruf echt über HTTP.
- **Paket-Prüfungen** in `release.sh build` (oben).
- **Installationstest** (Skript `desktop/scripts/n10-install-test.sh`, je Rechner):
  - testbox: `.deb` per `sudo apt install ./…`, `lumen --version`, Selbsttest
    `LUMEN_SELFTEST_HEADLESS=1 lumen --selftest-catalog <ordner>` aus `/usr/bin/lumen`, `.desktop` per
    `desktop-file-validate`, Deinstallation (`apt remove`), Datenordner unverändert; AppImage
    `--version` und Selbsttest.
  - CachyTop: AppImage `--version`, echter Fensterstart (Sichtprüfung durch Manuel), `PKGBUILD`
    `makepkg -si`, Start aus dem Menü.
  - Windows-VM (`tb-win`): `install.bat` installiert `Lumen-<v>-setup.exe /S`, prüft Startmenü- und
    Uninstall-Eintrag, startet das installierte `lumen.exe --selftest`, deinstalliert still, prüft,
    dass `%LOCALAPPDATA%\Lumen` bleibt.
- **Abnahme mit echtem Download**: nach Manuels Freigabe `release.sh publish 0.1.0`, dann auf allen drei
  Rechnern Download über die echte Seite (`curl` bzw. Browser), Prüfsumme wie auf der Seite angegeben,
  Installation wie oben.
- Kein neues Gate in `ci.sh` für das Paketbauen (zu teuer je Commit); `ci.sh` bekommt nur die
  Unit-/kittests und den TS-Test der Vektoren.

## Was dem Plan überlassen bleibt

- Genaue `Depends`-Liste des `.deb` (aus `dpkg-shlibdeps` im Container).
- Statische CRT unter Windows oder app-lokale Laufzeit-DLLs (nach Prüfung der Importe).
- Werkzeug für `THIRD-PARTY-LICENSES` (`cargo-about` ist in `deny.toml`-Nähe naheliegend).
- Weg, den TS-Parser im Publish-Check zu nutzen.
- Container-Image für den Linux-Build (eigenes Dockerfile unter `desktop/packaging/linux/`, gepinnt).

## Offene Punkte für Manuel

- LibRaw unter LGPL-2.1 ausliefern (statisch gelinkt), Quellcode-Angebot über das öffentliche Repo
  (Repo bleibt öffentlich, Manuel 2026-12-20).
- Installation pro Benutzer ohne Admin unter Windows.
- Update-Check Standard aus, Frage im Onboarding.
- glibc-Untergrenze 2.35 (läuft damit ab Ubuntu 22.04 und Debian 12).
- `Exec=lumen %f` und Fehlerseite bei laufender Instanz als bekannte Einschränkung von 0.1.0.
- Freigabe zum Publish von `0.1.0` (inklusive Push des Tags `v0.1.0`).

## Nachtrag „Umsetzung“ (2026-12-20)

Umgesetzt auf Branch `feat/n10-packaging` (Plan `docs/superpowers/plans/2026-12-20-n10-packaging.md`, Tasks 1–13,
Messwerte und Rulings im Ledger `docs/superpowers/plans/2026-12-20-n10-ledger.md`). Nicht umgesetzt: Task 14
(Publish von `0.1.0`, Tag `v0.1.0`, Abnahme mit echtem Download); das läuft nur mit Manuels Freigabe.

### Abweichungen und Festlegungen

- **`Depends` des `.deb`**: Liste aus `dpkg-shlibdeps` (`libc6 (>= 2.35), libdbus-1-3 (>= 1.9.14), libgcc-s1 (>= 4.2),
  libgomp1 (>= 6), libstdc++6 (>= 5.2)`) plus `libvulkan1` und `libxkbcommon0`, die per `dlopen` geladen werden und
  für `dpkg-shlibdeps` unsichtbar sind. `libgcc-s1` und `libstdc++6` kommen über das C++ von LibRaw dazu.
  Wayland-/X11-Client-Bibliotheken stehen bewusst nicht drin.
- **C-/C++-Laufzeit unter Windows**: app-lokale `vcruntime140.dll`, `vcruntime140_1.dll` und `msvcp140.dll`
  (conda-forge `vc14_runtime` 14.52.37029, SHA-256 gepinnt, Lizenz als `licenses/vcruntime-LICENSE.txt`) statt
  `+crt-static`. Grund: `+crt-static` zusammen mit Control Flow Guard stürzt unter `cargo-xwin` in `ntdll` mit
  `0xC0000409` ab, auch bei einem Hallo-Welt-Programm. CFG hat Vorrang. Die Spec lässt beide Wege zu.
- **Laufprüfung im Setup**: Schreib-Öffnen von `lumen.exe` statt Umbenennen. Windows erlaubt das Umbenennen einer
  laufenden EXE, die Prüfung hätte ein laufendes Lumen nicht erkannt (Beleg in der VM).
- **Selbsttest in der Windows-VM**: `lumen.exe --selftest-catalog` auf einem leeren Ordner, gewertet wird nur
  `katalog_anlegen`. `--selftest` braucht Repo-Fixtures (Goldens), die neben dem installierten Programm fehlen.
- **Linux-Installationstest**: stärker als geplant. Mit `N10_RAW_DIR` (Korpus) läuft der volle Katalog-Selbsttest
  samt Lupe, Batch und Watcher; ohne ihn nur `katalog_anlegen`.
- **PKGBUILD-Test**: `makepkg -f` auf CachyTop mit dem lokalen `.deb` aus dem Release-Lauf statt `makepkg -si` gegen
  die veröffentlichte Datei (`sudo` braucht dort ein Passwort, Publish steht aus). Die Installation per `pacman`
  bleibt offen bis zur Abnahme.
- **Prüfung von `releases.json`**: `frontend/scripts/check-releases.mjs` importiert `src/download/releases.ts` direkt
  über das Type-Stripping von Node (kein `tsx`/`vite-node`). Der Rust-Parser ist bei SemVer strenger (führende Nullen
  wie `01.2.3` lehnt nur Rust ab).
- **`release.sh build`** baut in einem Temp-Ordner und benennt erst nach allen Prüfungen in `dist/release-<v>/` um.
  `RELEASE_ALLOW_BRANCH=1` baut auch abseits von `origin/main`, schreibt aber `PARTIAL`, und `publish` lehnt solche
  Ordner ab. `publish` nimmt die Dateiliste aus `releases.json` und gleicht sie mit `SHA256SUMS` ab. Pakete werden
  nie überschrieben (`mv -n`), `releases.json` wird mit `mv -f` ersetzt.
- **cargo-about** (0.9.3) läuft auf dem Bau-Host (testbox), nicht im Container; das Lizenzbündel geht read-only in
  den Container. Die Typ-2-Laufzeit des AppImage ist per Datei und SHA-256 gepinnt (`appimagetool` lüde sonst
  `continuous`). Zusätzlich liegt eine DEP-5-Datei `copyright` im `.deb`.
- **App**: Der Quellcode-Link im Über-Dialog und der Knopf „Zur Download-Seite“ öffnen den Browser über einen
  injizierbaren Port (`AppDeps.browser`) und laufen als bereichsinterne Aktion, nicht über den `CommandBus`. Der
  Update-Hinweis tritt in der Bibliothek hinter einen anderen Bibliothekshinweis zurück (nur ein Banner).
  `Releases`-Antworten überleben `cancel_all` des Netz-Threads.
- **Icon**: Das „L“ aus dem Web-Icon ist als Pfad nachgezeichnet (kein Text im SVG); die ICO-Größen 16–128 sind aus
  dem 256er skaliert.
- **Datenschutzerklärung**: Abschnitt 5c (Update-Check), Stand im ISO-Format. Dass die App sich mit User-Agent
  `Lumen/<v>` meldet, nennt der Abschnitt noch nicht (Befund aus dem Review von Task 6, offen).

### Offen bei Manuel

- Maintainer-Adresse `lumen@mr-development.de` im `.deb` prüfen.
- CRT app-lokal statt `+crt-static` bestätigen, ebenso das Mitliefern der conda-vcruntime samt Lizenz.
- Kein Beleg auf einem Windows ohne System-vcruntime (die VM hat eine in `System32`).
- testbox: `xdg-utils` und rund 47 Recommends aus dem `.deb`-Test bleiben installiert.
- PKGBUILD-Installation per `pacman` offen.
- Publish von `0.1.0` (Task 14) nur mit Go.
- Die übrigen Punkte oben aus „Offene Punkte für Manuel“ (LGPL-2.1, Installation pro Benutzer, Update-Check
  standardmäßig aus, glibc 2.35, `Exec=lumen %f`).
