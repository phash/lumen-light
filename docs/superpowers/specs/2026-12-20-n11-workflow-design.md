# N11 · Installer-Wahl, Lumen-Ordner, Lupe mit Menüleiste, Schärfe-Check

Stand 2026-12-20. Meilenstein N11 der Desktop-Phase. Baut auf N7 (Lupe, Schärfemessung), N6 (Katalog,
Bibliothek) und N10 (Installer, Onboarding) auf.

## Absicht

Manuel hat 0.1.0 (Stand `main` `a5c4bc7`) auf CachyTop gestartet und für Windows getestet. Daraus kamen
vier Wünsche, alle aus der Sicht eines Fotografen, der Lumen täglich benutzt:

1. **Windows-Installer mit Wahl** „Nur für mich“ (ohne Adminrechte, wie heute) oder „Für alle Benutzer“
   (fragt dann nach Adminrechten). Am Ende des Setups „Lumen starten“ als Option.
2. **Der Lumen-Ordner ist wählbar.** Manuel will nicht alles auf `C:\` haben; Katalog und Cache sollen
   auf einer anderen Platte liegen.
3. **Lupe mit Menüleiste.** Doppelklick auf ein Bild öffnet weiter die Lupe, aber die obere Leiste
   (Menü und Ansichtswechsel) bleibt sichtbar und bedienbar, damit man direkt in den Editor kommt.
   Heute verdeckt die Lupe das ganze Fenster.
4. **Schärfe-Check über die angezeigten Bilder.** Er zeigt in den Vorschaubildern, welche Bilder scharfe
   Elemente haben: grüner Rahmen = scharf, roter Rahmen = unscharf. Zweck ist das Aussortieren
   (Manuel: „aussortieren reicht“).

Dazu kommt ein Testfehler, der auf `main` den tb-ci-Lauf rot gemacht hat (`export_ui`, siehe unten).

Was in diesem Dokument nicht aus Manuels Worten stammt, ist als **Claude-Entscheidung** markiert.

## Ziele

1. Ein Windows-Setup mit Seite „Installationsart“: „Nur für mich“ (Standard) oder „Für alle Benutzer“.
   Die Admin-Rückfrage (UAC) kommt nur bei „Für alle Benutzer“. Abschlussseite mit Häkchen
   „Lumen starten“ (gesetzt); Lumen startet immer als der angemeldete Benutzer, nie mit Adminrechten.
2. Ein **Lumen-Ordner**: Katalog, Sicherungen, Vorschaubild-Cache und Ausweich-Begleitdateien liegen
   gemeinsam in einem Ordner, den man beim ersten Start wählt und später über das Menü verschieben kann.
3. Die Lupe und der Vergleich zeichnen unter der Menüleiste und den Ansichts-Reitern; beide bleiben
   mit der Maus bedienbar. Der Reiter „Editor“ öffnet das Bild, das die Lupe gerade zeigt.
4. **Schärfe prüfen** misst alle gerade angezeigten Bilder im Hintergrund, speichert je Bild das Urteil
   im Katalog und zeigt es als Rahmen an der Kachel. Ein Filter zeigt nur die unscharfen.
5. Der unzuverlässige Test ist behoben; tb-ci auf `main` ist wieder grün.

## Nicht-Ziele

- Selbst-Update (Manuel: „A reicht erstmal“). Der Update-Hinweis aus N10 bleibt unverändert.
- Mehrere Kataloge zum Wechseln (wie Lightroom). Es gibt genau einen Lumen-Ordner.
- AUR-Veröffentlichung und Publish 0.1.0: eigener Schritt (N10 Task 14), nur mit Manuels Go, nicht Teil
  dieses Meilensteins.
- Schärfe-Wert als Zahl, Sortieren nach Schärfe, Schärfe ins XMP. Nur ja/nein.
- Schärfe-Urteil abhängig von der Bearbeitung (Crop usw.). Das Urteil gilt für die Quelldatei.

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es technisch läuft)

- Lumen legt still einen neuen, leeren Katalog an, weil das Laufwerk des Lumen-Ordners fehlt.
- Ein Verschieben des Lumen-Ordners, das bei Abbruch oder vollem Ziel einen halben Katalog hinterlässt
  oder den alten Ordner verändert.
- Das Setup startet Lumen mit Adminrechten (Katalog und Einstellungen gehörten dann dem Admin).
- Die Deinstallation löscht Benutzerdaten (Lumen-Ordner, `%LOCALAPPDATA%\Lumen`).
- Ein Schärfe-Lauf macht die App zäh, sprengt den Speicher oder ändert Bewertung/Markierung/XMP.
- Der Schärfe-Rahmen ist mit der roten/grünen Farbmarkierung oder der Auswahl verwechselbar, oder
  nur über die Farbe lesbar.

## Randbedingungen (fest)

- Alle bestehenden Regeln aus CLAUDE.md: Arbeit nur in `logic()`, jede Aktion als `builtin.*`-Befehl,
  UI-Texte in `strings.rs`, Test-IDs in `ui/ids.rs`, neue `Catalog`-Methode/`CatalogEvent` im selben
  Commit in `catalog_bridge.rs` und `tests/common/fake_catalog.rs`, `lumen-catalog` nie an
  `lumen-gpu`/egui, Katalog nie von älterer Version migriert und nie ohne Sicherung.
- Gate-Grenzen werden nicht gelockert.
- `LUMEN_DATA_DIR`, `LUMEN_CACHE_DIR`, `LUMEN_CONFIG_DIR` behalten Vorrang vor jeder Einstellung
  (Tests, Diagnose, Bench, Windows-Selbsttest hängen daran).
- NSIS ohne Fremd-Plugins (testbox-Paket `nsis`, `makensis -WX`).
- Nichts auf erkannte Speicherkarten schreiben (A47).

## Ansätze

**Installer-Wahl** (Manuel hat 1 gewählt):
1. NSIS-Bordmittel (`MultiUser.nsh`-Logik bzw. eigene Seite mit Standard-NSIS-Befehlen), ein Setup.
2. Zwei getrennte Setups (je Art eins): einfach, aber zwei Downloads und zwei `releases.json`-Einträge.
3. Eigene Auswahlseite ohne Bordmittel: kein Vorteil, mehr eigener Code.

**Lumen-Ordner** (Manuel hat B gewählt):
- A: Ort nur beim ersten Start wählen.
- **B: wie A, plus „Lumen-Ordner verschieben …“** im Menü (kopieren, prüfen, umstellen, neu starten).
  Nötig für bestehende Installationen (Manuels eigene).
- C: mehrere Kataloge zum Wechseln: deutlich mehr Arbeit, für den Zweck nicht nötig.

**Lupe** (Manuel hat B gewählt): Doppelklick bleibt Lupe, obere Leiste bleibt sichtbar. Verworfen:
Doppelklick öffnet direkt den Editor.

**Schärfe-Check** (Manuel: Aussortieren, roter/grüner Rahmen). Messweg (Claude-Entscheidung):
- **Voller RAW-Decode wie die Lupe** (gewählt): genau, ~2 s je Bild auf testbox, Hintergrundjob.
- Eingebettete Kamera-Vorschau: viel schneller, aber von der Kamera nachgeschärft; leicht unscharfe
  Bilder würden als scharf durchgehen. Das verfehlt den Zweck.

## Entwurf

### 1. Windows-Installer

**Seiten** (Installer): Installationsart → Lizenz → Zielordner → Komponenten → Installieren →
Abschluss. Deinstaller unverändert (Bestätigen, Entfernen).

- **Installationsart** (neue Seite, nur Deutsch wie bisher): Radioknöpfe „Nur für mich (empfohlen,
  keine Adminrechte nötig)“ und „Für alle Benutzer dieses PCs (Adminrechte nötig)“. Vorauswahl:
  „Nur für mich“; ist schon eine Installation vorhanden, deren Art.
- **Nur für mich** = Verhalten von N10: `%LOCALAPPDATA%\Programs\Lumen`, `HKCU\…\Uninstall\Lumen`,
  Startmenü/Desktop des Benutzers.
- **Für alle Benutzer**: `$PROGRAMFILES64\Lumen`, `HKLM\…\Uninstall\Lumen` in der 64-Bit-Ansicht
  (`SetRegView 64`), `SetShellVarContext all` (gemeinsames Startmenü/Desktop).
- **Rechte (Claude-Entscheidung, im Plan per Spike bestätigen):** Das Setup startet ohne Adminrechte
  (`RequestExecutionLevel user`). Bei „Für alle“ startet es sich selbst per `ExecShellWait "runas"`
  mit Kommandozeile `/AllUsers /S /D=<Ordner>` (plus Komponentenwahl) erhöht neu und wartet; die
  Abschlussseite zeigt der nicht erhöhte Elternprozess. „Lumen starten“ läuft damit immer im Kontext
  des angemeldeten Benutzers. Bricht der Benutzer die UAC-Rückfrage ab, kehrt das Setup zur Seite
  Installationsart zurück. Falls `ExecShellWait`/`-WX` das nicht trägt, gilt als Rückfall ein anderer
  Weg ohne Fremd-Plugin; das Ziel (UAC nur bei „Für alle“, Lumen nie erhöht starten) bleibt bindend.
- **Vorhandene Installation:** Das Setup liest beide Schlüssel (HKCU, HKLM 64-Bit). Gleiche Art =
  Aktualisieren am vorhandenen Ort (`InstallLocation`). Andere Art gewählt, während die alte noch da
  ist: Rückfrage „Die vorhandene Installation (… ) wird zuerst entfernt.“ und Aufruf ihres
  Deinstallers (bei HKLM erhöht); erst danach installieren. Nie zwei Kopien.
  Sonderfall (Claude-Entscheidung): Ist Lumen „für alle“ installiert und wird „Nur für mich“ gewählt,
  sagt die Rückfrage ausdrücklich „Lumen wird damit für alle Benutzer dieses PCs entfernt.“ und braucht
  die Admin-Rückfrage. Wird sie abgelehnt oder fehlen die Rechte, installiert das Setup nichts und
  empfiehlt, die vorhandene Installation „für alle“ zu aktualisieren.
- **Läuft Lumen noch:** Prüfung wie N10 (Schreib-Öffnen der exe), für beide vorhandenen Orte.
- **Abschluss:** `MUI_FINISHPAGE_RUN` „Lumen starten“, gesetzt. Bei `/S` startet nichts.
- **Kommandozeile:** `/S` ohne Schalter = „Nur für mich“ (VM-Test und N10-Verhalten bleiben gültig),
  `/AllUsers`, `/CurrentUser`, `/D=` wie bisher.
- **Deinstaller:** erkennt seine Art an seinem eigenen Ort bzw. Schlüssel, entfernt genau die
  bekannten Dateien, Verknüpfungen im passenden Kontext und seinen Schlüssel. Er fasst nie
  `%LOCALAPPDATA%\Lumen` oder einen Lumen-Ordner an.
- **Datenablage** bleibt pro Benutzer, auch bei „Für alle“.

### 2. Lumen-Ordner

**Inhalt** (Claude-Entscheidung): `<Lumen-Ordner>/catalog.sqlite` (+ `-wal`/`-shm`), `catalog.lock`,
`backups/`, `sidecars/` (Ausweich-Begleitdateien), `cache/thumbs.sqlite`, `cache/thumbs/`. Nicht darin:
`settings.toml` (bleibt im Konfigordner, denn dort steht, wo der Lumen-Ordner liegt), Schlüsselbund.

**Einstellung:** `settings.toml` `[storage] dir = "<absoluter Pfad>"`. Fehlt sie, gilt das heutige
Verhalten (`data_dir()`/`cache_dir()` der Plattform), bestehende Installationen ändern sich also nicht.
Ist sie gesetzt, sind `data_dir = dir` und `cache_dir = dir/cache`. `LUMEN_DATA_DIR`/`LUMEN_CACHE_DIR`
gewinnen über die Einstellung. Eine einzige Funktion löst die Wurzeln auf; alle heutigen Nutzer von
`app_dirs::data_dir()`/`cache_dir()` in der App (Katalog, `IoWorker`, Export-Worker, `SidecarStore`,
Onboarding-Text, Sicherungs-Suche) bekommen ihre Pfade von dort.

**Erster Start** (keine Einstellung, kein Katalog am Standardort, kein Env):
- Der Katalog wird erst geöffnet, wenn der Ort feststeht. Das Onboarding bekommt eine neue **erste
  Seite „Lumen-Ordner“**: zeigt den vorgeschlagenen Ort (Plattform-Standard), Knopf „Anderen Ordner
  wählen …“ (rfd über `FileDialogPort`), Hinweis „Hier liegen Katalog und Vorschaubilder. Wählen Sie
  eine lokale Platte; Netzlaufwerke und Sync-Ordner (OneDrive, Dropbox) eignen sich nicht.“
- „Weiter“ legt den Ordner fest, schreibt `[storage] dir` (nur wenn nicht Standard) und öffnet den
  Katalog. Überspringen/Esc auf dieser Seite = Standardort (Katalog öffnet, Onboarding läuft weiter
  bzw. endet wie heute). Die Bibliothek zeigt bis dahin einen Platzhalter, keine Fehlerseite.
- Bestehende Installation (Katalog am Standardort vorhanden, auch ohne `onboarding.done`): kein
  Ordner-Schritt, Katalog öffnet sofort wie heute; Umziehen über das Menü.
- Diagnose, Selbsttest, Bench und kittests (`settings_path = None`) öffnen wie heute sofort.

**Prüfung eines gewählten Ordners** (gilt für Onboarding und Verschieben):
- muss leer sein oder nicht existieren (dann wird er angelegt); ein Ordner mit fremden Dateien wird
  abgelehnt mit „Bitte einen leeren Ordner wählen.“ Ausnahme beim ersten Start: enthält er einen
  Lumen-Katalog (`application_id`, Version ≤ bekannt), fragt Lumen „Vorhandenen Lumen-Katalog
  verwenden?“ (Ja = übernehmen).
- abgelehnt: erkannte Speicherkarte (A47), Netzlaufwerk (`VolumeKind::Network`), nicht beschreibbar
  (Probedatei anlegen und löschen), Ordner innerhalb des aktuellen Lumen-Ordners.
- Wechseldatenträger (externe Platte) ist erlaubt, mit Hinweis „Lumen braucht diese Platte bei jedem
  Start.“

**Start mit gesetzter Einstellung:** Fehlt der Ordner oder `catalog.sqlite` darin, legt Lumen **nichts**
an. Die Bibliothek zeigt die Seite „Lumen-Ordner nicht erreichbar“ mit Pfad und den Knöpfen
„Erneut versuchen“, „Anderen Ordner wählen …“ (nur ein Ordner mit vorhandenem Lumen-Katalog oder ein
neuer leerer = neuer Katalog nach Rückfrage „Neuen, leeren Katalog anlegen?“) und „Beenden“. Dafür
braucht `lumen-catalog` einen Öffnen-Modus, der einen fehlenden Katalog als eigenen Fehler meldet
statt ihn anzulegen (nur der erste Start und eine ausdrückliche Rückfrage dürfen anlegen).

**Verschieben** (`Datei › Lumen-Ordner verschieben …`, Befehl `builtin.file.move_lumen_folder`):
1. Ziel wählen und prüfen (siehe oben). Platzbedarf = Größe des aktuellen Ordners (+10 %); reicht
   der freie Platz nicht, abbrechen mit Meldung.
2. Rückfrage mit Größe und Hinweis „Lumen startet danach neu.“
3. Laufende Jobs/Exporte müssen fertig oder abgebrochen sein (gleiche Regel wie Beenden).
4. Katalog sauber schließen (Sperre frei, WAL eingecheckt).
5. Kopieren in einen Temp-Unterordner im Ziel mit Fortschritt (Dialog, Abbrechen möglich), Dateien
   per Temp-Name + `fsync` + `rename`. Kopiert werden alle oben genannten Teile; der Cache darf fehlen
   (wird neu gebaut).
6. Prüfen: SHA-256 jeder kopierten Datei gegen die Quelle, danach `PRAGMA integrity_check` auf der Kopie.
7. Erst dann: Temp-Unterordner an den Endnamen, `[storage] dir` schreiben, Neustart (vorhandener
   Neustart-Weg `lifecycle.rs`).
8. Fehler/Abbruch vor Schritt 7: Kopie im Ziel löschen, alten Katalog wieder öffnen, nichts geändert.
9. Der alte Ort bleibt zunächst unverändert. Nach dem ersten erfolgreichen Start am neuen Ort zeigt
   Lumen einmal den Hinweis „Die alten Katalogdaten liegen noch unter … (… GB).“ mit Knopf „Alte Daten
   löschen“ (Claude-Entscheidung). Der Knopf löscht genau die verschobenen Teile am alten Ort
   (`catalog.sqlite*`, `catalog.lock`, `backups/`, `sidecars/`, Cache-Dateien), nie `settings.toml`
   und nie andere Dateien. Grund: Unter Windows ist der alte Standardort `%LOCALAPPDATA%\Lumen`
   zugleich der Konfigordner mit `settings.toml`, in der jetzt `[storage] dir` steht. Den ganzen Ordner
   zu löschen hieße, die Einstellung zu verlieren. Deshalb gibt es keinen Knopf „Ordner anzeigen“ und
   keine Aufforderung, den Ordner von Hand zu löschen.

### 3. Lupe und Vergleich unter der Menüleiste

- Lupe und Vergleich sind keine fensterfüllenden Modale mehr, sondern belegen die Fläche unter den
  beiden oberen Leisten (`lumen-menu`, `lumen-view-tabs`). Für die Bedienhilfe (AccessKit) bleiben sie
  ein eigener Bereich mit Test-ID `loupe` bzw. `compare`, aber nicht `modal`.
- Menüleiste und Reiter sind mit der Maus bedienbar. **Tasten** bleiben wie in N7: in der Lupe gelten
  nur ihre eigenen Bindungen (Claude-Entscheidung; sonst kollidieren Einzeltasten mit Menü-Kürzeln).
  Tab-Reihenfolge: Menüleiste → Reiter → Lupe; der Fokus startet weiter auf dem Schließen-Knopf der Lupe.
  Esc: ein offenes Menü schließt zuerst, dann wie bisher.
- **Reiter „Editor“** bei offener Lupe öffnet das Bild der Lupe (wie `loupe-edit`), auch ohne
  bisherige Editor-Sitzung. Bei offenem Vergleich ist er aus (kein eindeutiges Bild).
- **Reiter „Bibliothek“** schließt die Lupe (zurück zur Bibliothek, Fokus wie beim Schließen).
  **Reiter „Marketplace“** schließt Lupe/Vergleich zuerst.
- Menübefehle, die ein anderes Bild/eine andere Ansicht öffnen (Datei öffnen, Import, Export,
  Kamera-Import, Batch), schließen Lupe/Vergleich zuerst oder sind dort aus; welcher Befehl was tut,
  legt der Plan je Befehl fest. Kein Befehl darf unter einer offenen, unsichtbaren Lupe laufen.
- Die Lupe über dem Editor (`OpenedFrom::Editor`) bekommt dasselbe Layout.

### 4. Schärfe prüfen

**Urteil** (Claude-Entscheidung; Manuel: „welche Bilder scharfe Elemente haben“): Ein Bild ist
**scharf**, wenn ein zusammenhängender Bereich scharf ist, nicht das ganze Bild. Regel als Startwert:
mindestens `SHARP_MIN_BLOCKS` benachbarte 64-px-Blöcke mit `heat ≥ HEAT_HI`. Blöcke ohne Struktur
(`HEAT_NO_STRUCTURE`) zählen nicht. Hat das Bild gar keine strukturierten Blöcke: **nicht beurteilbar**
(kein Rahmen). `SHARP_MIN_BLOCKS` und die Schwelle werden im Plan per Kalibrierung festgelegt: der
Korpus plus eine kleine Menge von Manuel als scharf/unscharf markierter Bilder. Die Konstanten bekommen
eine Messversion; ändert sie sich, gelten alte Urteile als veraltet.

**Ablauf:**
- Menü `Bibliothek › Schärfe prüfen` (`builtin.library.sharpness_check`) prüft alle Bilder der aktuellen
  Ansicht (Quelle + Filter), ohne die, deren Urteil gültig ist (gleiche Datei, gleiche Messversion).
- Lauf auf einem App-Thread `lumen-sharp-batch` (Messcode liegt in `lumen-gpu`, `lumen-catalog` darf
  nicht daran): je Bild voller Decode (`lumen_raw`, Lesemodus wie der Katalog: kein mmap auf
  Wechseldatenträger/Netz), `estimate_noise`, `sharpness::measure`, Urteil. Immer nur **ein** Bild
  gleichzeitig im Speicher; `measure` bekommt eine Thread-Obergrenze aus `CpuBudget`
  (`background_workers()`, bei Interaktion 1). `alloc::trim()` nach jedem Bild.
- Umfang: genau die Bilder der aktuellen Ansicht (Manuel: „über den ganzen Ordner“; ist ein Ordner als
  Quelle gewählt, ist das der Ordner). Vor dem Start eine Rückfrage mit Anzahl und geschätzter Dauer
  („480 Bilder, etwa 16 Minuten“); bei „Alle Fotos“ mit vielen Bildern also kein Überraschungslauf.
- Zusammenspiel (Claude-Entscheidung): Solange Lupe/Vergleich offen sind oder ein Export läuft, pausiert
  der Lauf nach dem aktuellen Bild (diese halten selbst volle Decodes) und läuft danach von selbst weiter.
  Neben dem Editor läuft er weiter. Damit gilt die Speichergrenze für den Lauf plus Editor, nicht plus
  Lupe oder Export.
- Fortschritt in der Jobleiste („Schärfe 12/480“, Abbrechen, „pausiert“), zählt für die
  Beenden-Rückfrage wie Export. Ergebnisse werden je Bild sofort gespeichert; Abbruch behält die fertigen.
- Gespeichert über eine neue Katalog-API (Writer) in Migration `004`: je Bild Urteil
  (`sharp`/`unsharp`/`unknown`), Messversion, Schlüssel der Datei (Inhalts-Hash, solange keiner da ist
  Größe + mtime), Zeit. Ändert sich die Datei, gilt das Urteil nicht mehr.
- Nicht messbar (Datei fehlt/offline, Decode-Fehler, Nikon HE): kein Urteil, kein Rahmen, Zähler im
  Abschluss-Hinweis („3 Bilder ließen sich nicht prüfen.“). JPEG/TIFF werden wie RAW gemessen.
- Bewertung, Markierung, Farbmarkierung, Begleitdatei und XMP bleiben unberührt.

**Anzeige** (Manuel: rot/grün; Ausführung Claude-Entscheidung):
- Rahmen um das Vorschaubild: **doppelte Linie** (zwei 2-px-Striche mit 2 px Abstand) in Grün
  (scharf) bzw. Rot (unscharf), innen; Auswahl (Amber) und Fokusring bleiben davon unterscheidbar.
- Zusätzlich ein gezeichnetes Symbol in der rechten oberen Ecke (Haken bzw. Kreuz als Pfad, nicht
  als Schriftzeichen), damit das Urteil auch ohne Farbsehen lesbar ist.
- AccessKit-Beschreibung der Kachel enthält „scharf“ bzw. „unscharf“. Listenansicht: Spalte bzw.
  Symbol mit derselben Bedeutung.
- Lupe: kein Rahmen (dort gibt es das Schärfe-Overlay).

**Filter:** neues Merkmal im Bibliotheksfilter „Schärfe: alle / scharf / unscharf / ungeprüft“,
persistiert wie die anderen Filter (`[library.filter]`, Schlüssel `sharpness`), SQL-Gegenstück in
`query.rs` mit demselben Vergleichstest. Aussortieren = Filter „unscharf“, alles markieren, `X`.

### 5. Unzuverlässiger Test

`export_ui::wechsel_vor_vollbild_exportiert_stand_im_speicher` scheitert etwa 1 von 10 Mal, wenn die
ganze Datei parallel läuft: Der echte Decode liefert `Full` nach `__forget_full_image()` nach, der
Export startet sofort. Behebung: Testhaken und Tests warten vor dem Vergessen auf `Full`
(`session.full_available`), und der Haken setzt den Zustand so wie der echte `__reload_full`-Weg.
Dasselbe Muster in `export_ui.rs` (`wartender_export_im_editor_sichtbar`) und
`marketplace_publish.rs` mitprüfen. Beleg: 50 Läufe der ganzen Datei ohne Fehler.

## Tests und Abnahme

- **Installer** (VM über `tb-win`): bestehender Durchlauf „Nur für mich“ bleibt; neu: „Für alle“
  (`/AllUsers /S`, Pfad `C:\Program Files\Lumen`, HKLM 64-Bit, gemeinsames Startmenü), Aktualisieren
  über eine vorhandene Installation, Wechsel der Art (alte wird entfernt), Deinstallation beider Arten,
  Benutzerdaten bleiben. Die UAC-Rückfrage und „Lumen starten“ prüft Manuel von Hand.
- **Lumen-Ordner**: Unit-Tests für die Pfadauflösung (Einstellung, Env-Vorrang, Standard), kittests
  für die Onboarding-Seite und die Seite „nicht erreichbar“, Integrationstest Verschieben (Erfolg,
  Abbruch mitten im Kopieren, Ziel voll, Prüfsummenfehler, Ziel nicht leer), Test „fehlender Ordner
  legt nichts an“. Windows-Selbsttest unverändert grün.
- **Lupe**: kittests „Menüleiste bei offener Lupe sichtbar und klickbar“, „Reiter Editor öffnet
  Lupenbild“, „Reiter Bibliothek/Marketplace schließen Lupe“, angepasste Fokus-/Tab-Tests.
- **Schärfe**: Unit-Test der Urteilsregel (synthetische Heat-Gitter), Kalibrierungsbericht im Ledger,
  Katalog-Migration 004 (vorwärts, Sicherung), Filter-Vektor `query` ↔ SQL, kittest Rahmen und Symbol,
  Job-Abbruch. Neues Gate nur als Bericht: Zeit je Bild und Spitzenspeicher des Laufs auf testbox
  (Z6III), Ziel Spitzenspeicher < 850 MB wie die Lupe.
- Voller `ci.sh` auf testbox und Windows-VM-Suite grün; bestehende Gates unverändert.

## Was dem Plan überlassen bleibt

- Wie die Installationsart-Seite technisch gebaut wird (Bordmittel `MultiUser.nsh` oder eigene
  `nsDialogs`-Seite), solange die Rechte-Regel oben hält.
- Aufteilung von `measure` (Thread-Obergrenze als Parameter oder Hilfsfunktion).
- Konkreter Name und Layout der Katalog-Tabelle bzw. -Spalten in `004`.
- Welche Menübefehle unter der Lupe schließen und welche aus sind (Liste im Plan).
- Reihenfolge der Tasks.

## Offene Punkte für Manuel

- Kalibrierung: Manuel markiert einmal etwa 20–40 eigene Bilder als scharf/unscharf (oder bestätigt,
  dass der Korpus reicht).
- Abnahme von Hand auf Windows: UAC-Rückfrage, „Lumen starten“, Wahl des Lumen-Ordners auf `D:`.

## Nachtrag „Umsetzung“

- **Kartenwurzeln der Ordnerprüfung (Pre-Flight F5, Task 4):** Onboarding und „Anderen Ordner wählen …“
  auf der Seite „nicht erreichbar“ haben noch keinen Katalog. Der Kurzläufer `lumen-dir-check` bestimmt
  die Kartenwurzeln dort selbst mit derselben Logik wie der Katalog
  (`card::guard_roots(card_roots_override(LUMEN_CARD_ROOTS), cards_from_volumes(vols), vols)`). Für das
  Verschieben (Task 5) kommen sie aus dem offenen Katalog.
- **Ordnerseite (Task 4):** Steht nach der Prüfung die Frage „Vorhandenen Lumen-Katalog verwenden?“,
  heißt „Weiter“ „Ja, verwenden“; „Anderen Ordner wählen …“ ist das Nein. Nach „Weiter“ steht der Ordner
  fest, „Zurück“ führt nicht mehr auf die Ordnerseite. Ein Pfad, den `settings.toml` nicht speichern kann
  (kein UTF-8), wird mit eigener Meldung abgelehnt.
- **Rückfrage „Neuen, leeren Katalog anlegen?“ (Task 4):** Dialog mit „Anlegen“/„Abbrechen“
  (Test-IDs `catalog-new-confirm`/`catalog-new-cancel`); eine Ablehnung des gewählten Ordners steht als
  `library-error` auf der Seite „nicht erreichbar“.
- **Verschieben (Task 5):** Laufende Arbeit (Katalog-Jobs, Export, Veröffentlichen, Schreibaufträge) wird schon beim
  Befehl geprüft und vor dem Kopieren noch einmal (Pre-Flight F6); dann erscheint „bitte warten“ statt des Dialogs.
  Die Zielprüfung (`check_move_target`) lehnt Ziele im aktuellen Daten- und im aktuellen Cache-Ordner ab (Linux-Standard
  `~/.cache/lumen` liegt außerhalb des Datenordners) und bekommt die Kartenwurzeln des offenen Katalogs
  (`card_guard_roots`, Pre-Flight F5). Beenden während des Kopierens bricht das Verschieben ab; der alte Katalog
  öffnet wieder. Größe und Löschen der alten Daten laufen auf dem Kurzläufer `lumen-dir-clean` (Pre-Flight F7);
  der Hinweis erscheint nach dem ersten `Opened` mit `[storage] moved_from`, „Alte Daten löschen“ und „Schließen“
  leeren `moved_from`/`moved_from_cache`. Ist eine alte Wurzel mit einer aktuellen verschachtelt
  (gleich, darüber oder darunter), bietet Lumen nichts an; Größe und Löschen überspringen zusätzlich alles unter
  einer aktuellen Wurzel (`delete_moved_parts_except`).
  `MovePlan.created_root` merkt den obersten beim Planen fehlenden Ordner, damit ein Abbruch auch angelegte
  Vorfahren des Ziels wieder entfernt (nur wenn leer). `finish_move` holt bei einem Fehler schon geholte Einträge
  in den Temp-Unterordner zurück. Zusätzliche Test-IDs `move-confirm-yes`/`move-confirm-no` und `move-close`
  (Schließen bei Fehler und „bitte warten“).
- **Fenster zwischen `finish_move` und dem Schreiben von `[storage] dir` (Task 5):** Ein Absturz dort oder ein
  Fehler beim Schreiben der Einstellung lässt einen vollständigen Katalog im Ziel und den alten aktiv (bei einem
  Schreibfehler öffnet der alte Katalog wieder, Meldung). Ein erneutes Verschieben dorthin lehnt die Prüfung als
  „nicht leer“ ab. Kein Sondercode; das Fenster ist kurz. Kann Lumen nach dem Verschieben nicht neu starten
  (kein Neustart-Weg), öffnet es den Katalog am neuen Ort ohne Neustart.
- **Schärfe-Urteil, Kalibrierung (Task 8, vorläufig):** Schwelle bleibt `HEAT_HI` (5,0), `SHARP_MIN_BLOCKS`
  bleibt 4, `SHARPNESS_VERDICT_VERSION` 1. Kalibriert nur auf dem Testkorpus (9 dekodierbare Dateien, testbox,
  `lumen-bench sharpness-calib`, Schwelle `HEAT_LO..=HEAT_HI` in 0,5er-Schritten × `min_blocks` 1..=32, Pre-Flight
  F11): bei 5,0 hat das unscharfe Referenzbild `Nikon_1_S2_portrait` einen größten scharfen Bereich von 0 Blöcken,
  die übrigen 26 bis 2 567; jedes `min_blocks` 1..=26 trennt. Niedrigere Schwellen trennen schlechter (bei 3,1 hat
  S2 schon 6 Blöcke). Manuels markierte Menge steht aus (`--labels`, TSV `dateiname<TAB>scharf|unscharf`);
  danach neu kalibrieren und bei geänderter Regel die Messversion erhöhen. `judge_file` misst mit
  `RawSource::open_read`, Kanten-Maske 1600 px, `measure_with_threads` (Deckel `background_workers()`).
- **Installer-Wechsel „Nur für mich“ → „Für alle“ (Task 12, Pre-Flight F17):** Die Spec verlangt „erst
  entfernen, dann installieren“. Umgesetzt: Der erhöhte Kindprozess (`/AllUsers /S`) entfernt in `SecMain` die
  Installation „Nur für mich“ seines eigenen HKCU vor dem Kopieren (gleiches Konto = Spec-Reihenfolge). Meldet
  sich zur UAC ein anderes Admin-Konto an, findet er dort keine; dann entfernt der nicht erhöhte Elternprozess
  seine Installation „Nur für mich“ erst, nachdem der Erfolg bestätigt ist (HKLM `DisplayVersion` = Version,
  `lumen.exe` im Ziel). Eine abgelehnte oder fehlgeschlagene UAC lässt die alte Installation unberührt; am Ende
  gibt es immer genau eine Kopie, zwei nur kurz zwischen Installieren und Entfernen. Gehört in Manuels
  Handabnahme.
- **Installationsart-Seite (Task 12):** Spike: `MultiUser.nsh` bietet die Seite nur mit
  `MULTIUSER_EXECUTIONLEVEL` Admin/Power/Highest an (`makensis` bricht bei `Standard` mit „A mixed-mode
  installation requires …“ ab); deshalb eigene nsDialogs-Seite, `ExecShellWait "runas"`,
  `UserInfo::GetAccountType`. `/S` ohne `/D=` belegt das Ziel in `.onInit` mit derselben Regel wie die Seite
  (`SetDefaultDir`, Pre-Flight F16). Eine eigene Änderung auf der Zielordner-Seite bleibt beim Zurückblättern
  erhalten, solange die Art nicht wechselt.
- **Installer, Review-Runde 1 (Task 12, Controller-Rulings):**
  - **M4:** `/S` ohne `/AllUsers`/`/CurrentUser` behält die Art der einzigen vorhandenen Installation; ohne
    Installation oder bei beiden gilt „Nur für mich“. Ein ausdrücklicher Schalter gewinnt immer. Damit macht ein
    `/S` eines Admins (Intune, winget) aus „für alle“ nicht „nur für mich“. Das ersetzt „`/S` ohne Schalter = Nur
    für mich“ aus Abschnitt 1 für den Fall einer vorhandenen Installation „für alle“.
  - **M2:** Entfernt wird die andere Art erst im Abschnitt Install (nach „Installieren“), nie beim Verlassen
    einer Seite; die Seite Installationsart prüft nur, ob Lumen läuft, und fragt nach. Abbrechen im Assistenten
    lässt die alte Installation stehen. Innerhalb des Abschnitts gilt weiter „erst entfernen, dann
    installieren“.
  - **I1:** Der Exit-Code des alten Deinstallers zählt, und dessen Schlüssel muss danach weg sein. Erst dann wird
    `uninstall.exe` gelöscht. Scheitert das Entfernen, installiert das Setup nichts (Exit 3, Meldung „… wurde
    nicht entfernt. Es wurde nichts installiert.“). Liegt die Installation „Nur für mich“ im Zielordner der neuen
    Installation „für alle“, wird sie nicht deinstalliert; nur ihr HKCU-Schlüssel und ihre Verknüpfungen fallen
    weg.
  - **M3:** Ob der Kindprozess erfolgreich war, prüft das Setup zusätzlich über HKLM-`InstallLocation` ==
    Zielordner.
- **Wurzeln und Startmodus (Task 2/3, Pre-Flight F1/F2):** Eine Wurzel aus einer Umgebungsvariable schaltet
  `AwaitFolder` ab; kommt nur der Cache aus der Einstellung und fehlt deren Ordner, gilt `MustExist`. Den Datenordner
  bekommen `lumen-io` und der Export nur bei `MustExist`/`AwaitFolder` erst nach `Opened`, sonst wie bisher sofort
  (Ausweich-Begleitdateien bei gesperrtem Katalog bleiben möglich). `moved_from`/`moved_from_cache` müssen wie `dir`
  absolut sein; ein leerer Wert gilt als nicht gesetzt.
- **„Lumen-Ordner verschieben“ aus bei Wurzeln aus der Umgebung (Task 5, Claude-Entscheidung):** Mit gesetztem
  `LUMEN_DATA_DIR` oder `LUMEN_CACHE_DIR` würde die Einstellung `[storage] dir` nach dem Neustart nicht gelten; der
  Befehl ist dann aus (`CommandEnv::move_lumen_folder`), ebenso ohne offenen Katalog. Ein Neustart nach dem
  Verschieben setzt nur `LUMEN_RESTART_VIEW=library` und nimmt `LUMEN_RESTARTS`/`LUMEN_RESTART_AT` aus der Umgebung,
  damit er nie als Grafikfehler-Neustart zählt.
- **Seitenzähler im Onboarding (Task 4):** Der Zähler zählt nur gezeigte Seiten („Seite 1 von 4“ mit Ordnerseite,
  „Seite 1 von 3“ ohne); die Ordnerseite erscheint bei `AwaitFolder` auch nach einem früher abgeschlossenen
  Onboarding, `[onboarding] done` bleibt dabei unverändert.
- **Lupe als Bereich, Befehlstabelle (Task 6/7):** Lupe und Vergleich sind `CentralPanel`-Bereiche (AccessKit
  `Region`). Unter ihnen gilt die Positivliste `MENU_UNDER_OVERLAY` mit 11 Befehlen (Reiter Bibliothek/Marketplace/
  Editor, Beenden, Schärfe-Overlay aus/Kanten/Heatmap, Tastenkürzel, Über, XMP schreiben, Auto-Weiter); alle übrigen
  der heute 38 Menübefehle und jeder Plugin-Befehl sind aus. Abweichung: Steht eine Bibliotheks-Lupe auf dem Bild der
  ruhenden Editor-Sitzung, führt der Reiter Editor in diese Sitzung zurück (Verlauf und `Full` bleiben), statt das
  Bild neu zu öffnen. Der frühe Ausstieg beim Zeichnen überspringt unter der Lupe Stapel-Toast, Hinweisbanner und
  Fokuswunsch der Bibliothek; sie kommen nach dem Schließen.
- **Schärfe-Lauf (Task 10/11):** `SHARP_EST_MS_PER_IMAGE` = 1 500 (Z6III p50 1 495 ms auf testbox, Pre-Flight F10);
  die Rückfrage sagt deshalb „480 Bilder, etwa 12 Minuten“ (das Spec-Beispiel „etwa 16 Minuten“ gilt bei 2 000 ms und
  ist als Test festgehalten), ab 120 Minuten „etwa N Stunden“, Anzahl mit Leerzeichen als Tausendertrenner („10 000
  Bilder“) wie in der Jobleiste. Offline- und fehlende Kandidaten zählen sofort als „ließ sich nicht prüfen“; sind es
  alle, erscheint nur der Abschluss-Hinweis. Das Urteil trägt Größe, mtime und Hash der Kandidatenzeile. Gültigkeit:
  haben Urteil und Bild einen Hash, zählt nur dieser, sonst Größe + mtime (Pre-Flight F12); ein Urteil ohne
  `sharp_size`/`sharp_mtime_ns` ist ungültig. Ein laufender Schärfe-Lauf blockiert das Verschieben des Lumen-Ordners.
- **Rahmen und Symbol (Task 11, Pre-Flight F14/F15):** Der Farblabel-Balken ist 4 px hoch am unteren Bildrand; der
  Schärfe-Rahmen endet 2 px darüber, damit Rot (Label) und Rot (unscharf) nie ineinanderlaufen. Abzeichen enden 24 px
  vor dem rechten Rand, die Markierung ⚑ rückt bei Symbol nach links. Die Liste zeigt nur das Symbol, keinen Rahmen.
- **Exit-Codes des Setups (Task 12/13):** 0 ok, 2 Lumen läuft, 3 die vorhandene Installation der anderen Art wurde
  nicht entfernt (fehlende Rechte bei `/S /CurrentUser` gegen „für alle“, fehlender oder scheiternder alter
  Deinstaller), es wurde nichts installiert; 4 Adminrechte fehlen bei `/S` für „für alle“ (auch `/S` ohne Schalter mit
  nur einer Installation „für alle“, Ruling M4) und bei der stillen Deinstallation „für alle“. Kein Schalter hebt die
  Rechte still an.
- **VM-Test und Zeilenenden (Task 13/14):** Die golden-Platte der Windows-VM hat UAC aus (`EnableLUA=0`), der
  VM-Benutzer läuft erhöht; die Abläufe „für alle“ sind damit geprüft, die UAC-Rückfrage nicht. `install.bat` braucht
  CRLF (mit LF springt `cmd.exe` Sprungmarken still nicht an); `.gitattributes` erzwingt CRLF für `desktop/**/*.bat`
  und `*.cmd`, `win_check_crlf` prüft vor jedem VM-Lauf.
- **Windows-VM-Suite (Task 14):** Die erste VM-Suite seit N9 fand Testfehler, keine Produktfehler: Tests schrieben
  Windows-Pfade unmaskiert in `settings.toml` (jetzt `common::toml_pfad`), drei N10-Tests fanden ihre Repo-Dateien im
  VM-Spiegel nicht. Danach `GESAMT FAILED=0` mit 196 Testbinaries; die Installer-VM ebenso.
