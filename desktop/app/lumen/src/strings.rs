//! Alle UI-Texte der App (Spec „Sprache“, „Schriften, Umlaute, Symbole“).
//!
//! Jeder sichtbare Text steht hier als Konstante, deutsch mit echten Umlauten
//! und typografischen Zeichen. Der Test `ui_texte_nur_in_strings` sorgt dafuer,
//! dass ausserhalb dieser Datei (und `ui/ids.rs`) keine Texte stehen; der Test
//! `alle_ui_texte_haben_glyphen` prueft jedes Zeichen gegen die eingebetteten
//! Schriften. Reglernamen und -tooltips kommen aus
//! `lumen_core::adjustments::AdjustmentDefinition`, Tastenbeschriftungen aus
//! `lumen_core::editor::keys` (Single Source), nicht von hier. Einzige
//! Ausnahme: `noiseReduction` heisst in der App „Luminanz“ mit eigenem
//! Tooltip (`NR_LUMA`, `NR_LUMA_TOOLTIP`, N5 Builder-Ruling 7), weil der
//! TS-Text („Rauschen“, Bilateral-Filter) das Desktop-Verfahren nicht
//! beschreibt; `PanelHost::value` nimmt sie von hier.
//!
//! Texte mit Platzhalter sind als Vorder- und Hinterteil abgelegt
//! (`*_PREFIX`/`*_SUFFIX`), die App setzt den Wert dazwischen.

/// Legt die Konstanten an und sammelt sie in `all()`, damit keine vergessen
/// wird.
macro_rules! ui_strings {
    ($($(#[$m:meta])* $name:ident = $value:expr;)*) => {
        $($(#[$m])* pub const $name: &str = $value;)*

        /// Jede Konstante dieses Moduls (fuer den Glyphentest).
        pub fn all() -> &'static [&'static str] {
            &[$($name),*]
        }
    };
}

ui_strings! {
    // ----- Fenster und Kommandozeile -----
    /// Fenstertitel ohne Bild und Programmname.
    APP_NAME = "Lumen";
    /// Fenstertitel mit Bild: `<Dateiname>` + dieser Text.
    WINDOW_TITLE_SUFFIX = " – Lumen";
    /// Ausgabe von `lumen --version`.
    VERSION_TEXT = concat!("lumen ", env!("CARGO_PKG_VERSION"));
    /// Ausgabe von `lumen --help`.
    HELP_TEXT = "Lumen – RAW-Entwickler\n\
        \n\
        Aufruf: lumen [PFAD]\n\
        \n\
        PFAD            Bild öffnen; bei einem Ordner das erste Bild darin\n\
        --selftest PFAD Selbsttest mit diesem Bild, Ergebnis in selftest.json\n\
        --selftest-catalog ORDNER\n\
        \x20               Katalog-Selbsttest (Import dieses Ordners, Karte,\n\
        \x20               XMP, Presets, Lupe, Batch, Watcher), Ergebnis in\n\
        \x20               catalog-selftest.json\n\
        --version       Version anzeigen\n\
        --help          Diese Hilfe anzeigen\n";
    /// stderr: mehrere Pfade, danach der geoeffnete Pfad.
    CLI_EXTRA_PATHS_PREFIX = "Mehrere Pfade angegeben, geöffnet wird nur der erste: ";
    /// stderr: zwischen geoeffnetem Pfad und der Liste der ignorierten.
    CLI_EXTRA_PATHS_IGNORED = ". Ignoriert: ";
    /// Trenner in Aufzaehlungen.
    LIST_SEPARATOR = ", ";
    CLI_SELFTEST_NEEDS_PATH = "--selftest braucht einen Pfad zu einem Bild.";
    CLI_SELFTEST_CATALOG_NEEDS_PATH = "--selftest-catalog braucht einen Ordner.";
    /// Unbekannte Option, danach die Option.
    CLI_UNKNOWN_OPTION_PREFIX = "Unbekannte Option: ";
    CLI_SEE_HELP = "Hilfe: lumen --help";

    // ----- Menueleiste -----
    MENU_FILE = "Datei";
    MENU_FILE_OPEN = "Öffnen …";
    MENU_FILE_QUIT = "Beenden";
    MENU_EDIT = "Bearbeiten";
    MENU_EDIT_UNDO = "Rückgängig";
    MENU_EDIT_REDO = "Wiederherstellen";
    MENU_EDIT_RESET_ALL = "Alles zurücksetzen";
    MENU_VIEW = "Ansicht";
    MENU_VIEW_RESET = "Ansicht zurücksetzen";
    MENU_VIEW_COMPARE = "Vergleich";
    MENU_PLUGINS = "Plugins";
    MENU_PLUGINS_NONE = "Keine Plugins installiert";
    MENU_HELP = "Hilfe";
    MENU_HELP_SHORTCUTS = "Tastenkürzel …";
    MENU_HELP_ABOUT = "Über Lumen";
    MENU_HELP_ONBOARDING = "Einführung anzeigen";
    MENU_HELP_CHECK_UPDATE = "Nach Updates suchen …";

    // ----- Befehlstitel (Befehlsbus, Hilfe-Dialog) -----
    // Befehle mit Menueeintrag tragen dessen Text (MENU_*) als Titel.
    CMD_ESCAPE = "Schließen";
    CMD_VIEW_LIBRARY = "Zur Bibliothek";
    CMD_VIEW_EDITOR = "Zum Editor";
    CMD_BYPASS_ON = "Original anzeigen";
    CMD_BYPASS_OFF = "Original ausblenden";
    CMD_ZOOM_IN = "Vergrößern";
    CMD_ZOOM_OUT = "Verkleinern";
    CMD_NAV_PREV = "Vorheriges Bild";
    CMD_NAV_NEXT = "Nächstes Bild";
    CMD_PAN_LEFT = "Nach links schwenken";
    CMD_PAN_RIGHT = "Nach rechts schwenken";
    CMD_PAN_UP = "Nach oben schwenken";
    CMD_PAN_DOWN = "Nach unten schwenken";
    CMD_WB_PICKER = "WB-Pipette";
    CMD_AUTO_TONE = "Auto-Ton";
    CMD_AUTO_WB = "Auto-WB";
    CMD_UPGRADE_PROCESS_VERSION = "Auf Version 2 aktualisieren";
    CMD_CROP_TOGGLE = "Beschneiden";
    CMD_AUTO_STRAIGHTEN = "Automatisch begradigen";
    CMD_GEOMETRY_RESET = "Geometrie zurücksetzen";
    CMD_ADD_LINEAR_MASK = "Verlauf hinzufügen";
    CMD_ADD_RADIAL_MASK = "Radialmaske hinzufügen";
    CMD_REMOVE_SELECTED_MASK = "Maske entfernen";
    /// Fehler beim Registrieren (Log, kein Dialog), danach die Befehls-ID.
    CMD_DUPLICATE_PREFIX = "Befehls-ID ist schon registriert: ";
    CMD_FOREIGN_ID_PREFIX = "Befehls-ID passt nicht zur Herkunft: ";
    CMD_BAD_EXPR_PREFIX = "Ungültige Bedingung enabled_when bei ";

    // ----- Werkzeugleiste -----
    TOOLBAR_BYPASS = "Original";
    TOOLBAR_BYPASS_TOOLTIP = "Original anzeigen (gedrückt halten, Taste \\)";
    TOOLBAR_AUTO_TONE = "Auto-Ton";
    TOOLBAR_AUTO_TONE_TOOLTIP = "Belichtung und Kontrast automatisch aus dem Histogramm setzen";
    TOOLBAR_AUTO_WB = "Auto-WB";
    TOOLBAR_AUTO_WB_TOOLTIP = "Automatischer Weißabgleich (Gray-World)";
    TOOLBAR_COMPARE = "Vorher/Nachher";
    TOOLBAR_COMPARE_TOOLTIP = "Vergleichsansicht ein/aus";
    TOOLBAR_WB_PICKER = "WB-Pipette";
    TOOLBAR_WB_PICKER_TOOLTIP = "Auf eine neutrale Bildstelle klicken, um den Weißabgleich zu setzen";
    /// Zoom-Knopf: Prozentzahl + dieser Text („100 %“).
    TOOLBAR_ZOOM_SUFFIX = " %";
    TOOLBAR_ZOOM_TOOLTIP = "Ansicht zurücksetzen";
    /// N7 Task 15 (Manuel O4 = a): Abzeichen `editor-zoom-preview` neben der
    /// Prozentzahl ab `full_scale` 1,0, wenn der Proxy kleiner als die
    /// Quelle ist.
    ZOOM_PREVIEW = "Vorschau";
    ZOOM_PREVIEW_TITLE = "Ab 100 % zeigt der Editor eine vergrößerte Vorschau. Echte 1:1-Ansicht: In der Lupe 1:1 prüfen.";
    /// AccessKit-Zusatz des Zoom-Knopfs, solange das Abzeichen steht
    /// („400 %, Vorschau“).
    TOOLBAR_ZOOM_PREVIEW_A11Y = ", Vorschau";
    /// Befehl `builtin.view.loupe_1to1`, Knopf `editor-loupe-1to1`.
    CMD_LOUPE_1TO1 = "In der Lupe 1:1 prüfen";
    /// Titel des ausgeschalteten Befehls bei einer losen Datei.
    LOUPE_1TO1_CATALOG_ONLY = "Nur für Bilder im Katalog";
    TOOLBAR_UNDO = "Rückgängig";
    TOOLBAR_UNDO_TOOLTIP = "Rückgängig (Strg+Z)";
    TOOLBAR_REDO = "Wiederherstellen";
    TOOLBAR_REDO_TOOLTIP = "Wiederherstellen (Strg+Umschalt+Z)";
    TOOLBAR_HELP = "?";
    TOOLBAR_HELP_TOOLTIP = "Tastenkürzel anzeigen (?)";
    TOOLBAR_HELP_LABEL = "Tastenkürzel anzeigen";
    /// Crop-Umschalter (`EditorToolbar.tsx:121`), Text je nach Modus.
    TOOLBAR_CROP = "Beschneiden";
    TOOLBAR_CROP_DONE = "Crop fertig";
    TOOLBAR_CROP_TOOLTIP = "Beschneiden (R)";
    /// Gruppe 2 (`EditorToolbar.tsx:218-228`).
    TOOLBAR_LINEAR_MASK = "+ Verlauf";
    TOOLBAR_LINEAR_MASK_TOOLTIP = "Linearen Verlaufsfilter hinzufügen";
    TOOLBAR_RADIAL_MASK = "+ Radial";
    TOOLBAR_RADIAL_MASK_TOOLTIP = "Elliptische Radialmaske hinzufügen";

    // ----- Masken und Ansagen -----
    /// Name einer Maske je Art (`maskTypeLabel`), danach die Nummer je Art.
    MASK_LINEAR_NAME = "Verlauf";
    MASK_RADIAL_NAME = "Radial";
    /// Ansagen (`Polite`, Spec „Barrierefreiheit und Test-IDs“).
    ANNOUNCE_CROP_ON = "Beschneiden aktiv";
    ANNOUNCE_CROP_OFF = "Beschneiden beendet";
    /// „Verlauf 2 hinzugefügt“: Name, Nummer, dieser Text.
    ANNOUNCE_MASK_ADDED_SUFFIX = " hinzugefügt";
    /// „Radial 1 entfernt“.
    ANNOUNCE_MASK_REMOVED_SUFFIX = " entfernt";
    /// Auto-Begradigen ohne Ergebnis (nur Ansage, Spec „Begradigen“ 6).
    STRAIGHTEN_NO_RESULT = "Keine eindeutige Neigung gefunden.";

    // ----- Crop-Overlay (`CropOverlay.tsx:28-35`, `:183-212`) -----
    /// Name der Overlay-Gruppe (Web ohne `aria-label`).
    CROP_OVERLAY_LABEL = "Zuschnitt";
    CROP_MOVE_LABEL = "Zuschnitt verschieben (Pfeiltasten, Shift für größere Schritte)";
    /// AccessKit-Rollenbeschreibung (Web `aria-roledescription`).
    CROP_MOVE_ROLE = "Zuschnittfläche";
    HANDLE_ROLE = "Ziehpunkt";
    /// Griffe in `CropHandle::ALL`-Reihenfolge.
    CROP_HANDLE_NW = "Zuschnitt-Ecke oben links verschieben (Pfeiltasten)";
    CROP_HANDLE_N = "Zuschnitt-Kante oben verschieben (Pfeiltasten)";
    CROP_HANDLE_NE = "Zuschnitt-Ecke oben rechts verschieben (Pfeiltasten)";
    CROP_HANDLE_E = "Zuschnitt-Kante rechts verschieben (Pfeiltasten)";
    CROP_HANDLE_SE = "Zuschnitt-Ecke unten rechts verschieben (Pfeiltasten)";
    CROP_HANDLE_S = "Zuschnitt-Kante unten verschieben (Pfeiltasten)";
    CROP_HANDLE_SW = "Zuschnitt-Ecke unten links verschieben (Pfeiltasten)";
    CROP_HANDLE_W = "Zuschnitt-Kante links verschieben (Pfeiltasten)";

    // ----- Masken-Overlays (`LinearMaskOverlay.tsx:129-150`,
    // `RadialMaskOverlay.tsx:162-199`) -----
    /// Name der Overlay-Gruppen (Web ohne `aria-label`).
    LINEAR_OVERLAY_LABEL = "Verlaufsfilter";
    RADIAL_OVERLAY_LABEL = "Radialmaske";
    LINEAR_HANDLE_P1 = "Verlaufsfilter Startpunkt verschieben (Pfeiltasten, Shift für größere Schritte)";
    LINEAR_HANDLE_P2 = "Verlaufsfilter Endpunkt verschieben (Pfeiltasten, Shift für größere Schritte)";
    RADIAL_HANDLE_CENTER = "Radialmaske Zentrum verschieben (Pfeiltasten, Shift für größere Schritte)";
    RADIAL_HANDLE_RX = "Radialmaske horizontaler Radius (Pfeiltasten, Shift für größere Schritte)";
    RADIAL_HANDLE_RY = "Radialmaske vertikaler Radius (Pfeiltasten, Shift für größere Schritte)";

    // ----- Seitenleiste -----
    SECTION_LIGHT = "Licht";
    SECTION_COLOR = "Farbe";
    SECTION_HSL = "Farben (HSL)";
    SECTION_CURVE = "Tonkurve";
    /// Detail (N5): Schaerfen, Klarheit, Entrauschen.
    SECTION_DETAIL = "Detail";
    /// Ueberschrift der drei Entrauschen-Regler im Panel Detail.
    DETAIL_NOISE_HEADING = "Entrauschen";
    /// App-Name des Reglers `noiseReduction` (statt TS „Rauschen“).
    NR_LUMA = "Luminanz";
    NR_LUMA_TOOLTIP = "Entrauscht die Helligkeit (Wavelet-Verfahren). Höher = glatter; mit „Detail“ feine Struktur zurückholen.";
    PV1_NOTICE = "Bearbeitet mit Prozessversion 1";
    PV1_UPGRADE = "Auf Version 2 aktualisieren";
    RESET_ALL = "Alles zurücksetzen";
    NOT_EDITABLE = "Dieses Bild kann nicht bearbeitet werden.";
    HISTOGRAM_LABEL = "RGB-Histogramm";
    /// Prozent-Anhang der Wertetexte („-70 %“).
    PERCENT_SUFFIX = " %";
    /// Bedeutung in Klammern hinter einem Wertetext.
    VALUE_NOTE_OPEN = " (";
    VALUE_NOTE_CLOSE = ")";

    // ----- Maskenliste und Lokal-Panel (`EditorSidebar.tsx:264-305`,
    // `LocalMaskPanel.tsx`) -----
    /// „Masken (2)“: Vorderteil + Anzahl + Hinterteil.
    MASK_LIST_PREFIX = "Masken (";
    MASK_LIST_SUFFIX = ")";
    /// Loeschknopf einer Zeile.
    MASK_DELETE = "✕";
    /// „Verlauf 1 löschen“: Name, Nummer, dieser Text.
    MASK_DELETE_SUFFIX = " löschen";
    /// Titel ohne gewaehlte Maske (wird nie gezeichnet).
    LOCAL_TITLE = "Lokal";
    /// „Lokal · Verlauf“: dieser Text + Name der Art.
    LOCAL_TITLE_PREFIX = "Lokal · ";
    LOCAL_EXPOSURE = "Belichtung";
    LOCAL_CONTRAST = "Kontrast";
    LOCAL_SATURATION = "Sättigung";
    LOCAL_TEMPERATURE = "Temperatur";
    LOCAL_FEATHER = "Übergang";
    LOCAL_REMOVE_LINEAR = "Verlauf entfernen";
    LOCAL_REMOVE_RADIAL = "Radial entfernen";

    // ----- Geometrie (`EditorSidebar.tsx:353-420`) -----
    SECTION_GEOMETRY = "Geometrie";
    ASPECT_LABEL = "Seitenverhältnis";
    ASPECT_FREE = "Frei";
    ASPECT_1_1 = "1:1";
    ASPECT_3_2 = "3:2";
    ASPECT_4_3 = "4:3";
    ASPECT_16_9 = "16:9";
    STRAIGHTEN = "Begradigen";
    /// Gradanzeige „2.5°“.
    DEGREE_SUFFIX = "°";
    AUTO_STRAIGHTEN = "Auto";
    AUTO_STRAIGHTEN_LABEL = "Automatisch begradigen";
    /// stderr bei einem Lesefehler des Auto-Begradigens + Fehlertext.
    AUTO_STRAIGHTEN_READBACK_FAILED_PREFIX = "Automatisch begradigen: Lesen fehlgeschlagen: ";
    RESET_GEOMETRY = "Geometrie zurücksetzen";

    // ----- Objektiv (`EditorSidebar.tsx:422-510`) -----
    SECTION_LENS = "Objektiv";
    LENS_NO_PROFILE = "Kein Profil";
    /// „nikon-d7100-dx-wide (auto)“: Profil-ID + dieser Text.
    LENS_AUTO_SUFFIX = " (auto)";
    LENS_MANUAL_SUFFIX = " (manuell überschrieben)";
    LENS_DISTORTION = "Verzeichnung";
    LENS_VIGNETTE = "Vignettierung";
    LENS_TCA_R = "CA Rot";
    LENS_TCA_B = "CA Blau";
    LENS_TCA_R_TOOLTIP = "Transverse Chromatic Aberration: roter Saum an Hochkontrastkanten korrigieren (Weitwinkel-Offen).";
    LENS_TCA_B_TOOLTIP = "Transverse Chromatic Aberration: blauer Saum an Hochkontrastkanten korrigieren.";
    /// Wertetext bei 0 (`lensValueText`).
    LENS_VALUE_ZERO = "0 % (keine Korrektur)";
    LENS_DISTORTION_NEG = "Tonnenverzeichnung ausgleichen";
    LENS_DISTORTION_POS = "Kissenverzeichnung ausgleichen";
    LENS_VIGNETTE_NEG = "Ränder abdunkeln";
    LENS_VIGNETTE_POS = "Ränder aufhellen";
    LENS_TCA_R_NOTE = "Korrektur roter Saum";
    LENS_TCA_B_NOTE = "Korrektur blauer Saum";

    // ----- Stufen-Abzeichen (Plugin-Spec „Abzeichen“) -----
    BADGE_SANDBOX = "Sandbox";
    BADGE_NATIVE = "Nativ";
    BADGE_DEVELOPER = "Entwickler";

    // ----- Farben (HSL) -----
    HSL_AXIS_HUE = "Farbton";
    HSL_AXIS_SATURATION = "Sättigung";
    HSL_AXIS_LUMINANCE = "Luminanz";
    HSL_RED = "Rot";
    HSL_ORANGE = "Orange";
    HSL_YELLOW = "Gelb";
    HSL_GREEN = "Grün";
    HSL_AQUA = "Aqua";
    HSL_BLUE = "Blau";
    HSL_VIOLET = "Violett";
    HSL_MAGENTA = "Magenta";
    HSL_RESET = "HSL zurücksetzen";

    // ----- Tonkurve -----
    /// „N Punkte (max 8)“: Anzahl + dieser Text + Hoechstzahl + `CURVE_POINTS_END`.
    CURVE_POINTS_MID = " Punkte (max ";
    CURVE_POINTS_END = ")";
    CURVE_ADD_POINT = "Punkt hinzufügen";
    CURVE_RESET = "Zurücksetzen";
    CURVE_HELP = "Klick auf die Fläche fügt einen Punkt hinzu, Doppelklick auf einen Punkt \
        entfernt ihn. Endpunkte lassen sich nur senkrecht bewegen. Per Tastatur: \
        Pfeiltasten verschieben (Umschalt = größerer Schritt), Entf entfernt.";
    CURVE_POINT_BLACK = "Kurvenpunkt Schwarzpunkt";
    CURVE_POINT_WHITE = "Kurvenpunkt Weißpunkt";
    /// Innerer Punkt: dieser Text + Index.
    CURVE_POINT_PREFIX = "Kurvenpunkt ";
    /// Wertetext „Eingang X, Ausgang Y“.
    CURVE_VALUE_IN = "Eingang ";
    CURVE_VALUE_OUT = ", Ausgang ";

    // ----- Vergleich -----
    COMPARE_BEFORE = "Vorher";
    COMPARE_AFTER = "Nachher";
    COMPARE_BAR_LABEL = "Vorher-Nachher-Trennlinie verschieben";
    /// Wertetext „N % Vorher“.
    COMPARE_BAR_VALUE_SUFFIX = " % Vorher";

    // ----- Leerzustand und Positionszeile -----
    EMPTY_DROP_HINT = "Bild hierhin ziehen";
    EMPTY_OPEN_FILE = "Datei öffnen …";
    EMPTY_CLI_HINT = "oder Lumen mit einer Datei starten: lumen DSC_0001.NEF";
    /// „DSC_0001.NEF · 12 von 148“
    POSITION_SEPARATOR = " · ";
    POSITION_OF = " von ";
    /// Ordner nicht lesbar: „– von –“.
    POSITION_UNKNOWN = "– von –";

    // ----- Banner -----
    BANNER_DISMISS = "✕";
    BANNER_DISMISS_LABEL = "Meldung schließen";
    /// Update-Hinweis (N10): „Lumen 1.2.0 ist verfügbar.“
    UPDATE_AVAILABLE_PREFIX = "Lumen ";
    UPDATE_AVAILABLE_SUFFIX = " ist verfügbar.";
    UPDATE_DOWNLOAD = "Zur Download-Seite";
    UPDATE_UP_TO_DATE = "Lumen ist aktuell.";
    UPDATE_FAILED_PREFIX = "Prüfen fehlgeschlagen: ";
    UPDATE_BROWSER_FAILED = "Der Browser konnte nicht geöffnet werden.";
    DECODING_RAW = "RAW wird dekodiert …";
    DECODING_IMAGE = "Bild wird geladen …";
    /// Wortgleich `lumen_raw::HE_UNSUPPORTED_MESSAGE`.
    HE_NOTICE = lumen_raw::HE_UNSUPPORTED_MESSAGE;
    RESTART_NOTICE = "Lumen wurde nach einem Grafikfehler neu gestartet.";
    SOFTWARE_NOTICE = "Lumen läuft ohne Grafikbeschleunigung (Software-Rendering). Regler können träge reagieren.";
    /// stderr beim Software-Adapter, danach der Adaptername.
    SOFTWARE_ADAPTER_PREFIX = "Software-Rendering über ";
    AUTOSAVE_FAILED = "Nicht gespeichert – erneuter Versuch …";

    // ----- Begleitdatei -----
    SIDECAR_OTHER_IMAGE = "Die Bearbeitungsdatei gehört zu einer anderen Bildversion (Inhalt geändert).";
    SIDECAR_APPLY_ANYWAY = "Trotzdem anwenden";
    SIDECAR_MAYBE_OTHER_FILE = "Die Bearbeitung gehört evtl. zu einer anderen Datei.";
    SIDECAR_KEEP_ANYWAY = "Trotzdem behalten";
    SIDECAR_DISCARD = "Verwerfen";
    SIDECAR_NEWER = "Diese Bearbeitung stammt aus einer neueren Lumen-Version. Änderungen an diesem Bild werden nicht gespeichert.";
    /// Defekt: Vorderteil + Bilddateiname + Hinterteil.
    SIDECAR_CORRUPT_PREFIX = "Die Bearbeitungsdatei ist beschädigt und wird bei der nächsten Änderung ersetzt (Sicherung: ";
    SIDECAR_CORRUPT_SUFFIX = ".lumen.bak).";
    SIDECAR_UNREADABLE = "Die Bearbeitungsdatei kann nicht gelesen werden. Änderungen an diesem Bild werden nicht gespeichert.";
    SIDECAR_INVALID = "Der Bearbeitungsstand ist ungültig und wurde nicht gespeichert. Die nächste Änderung wird wieder gespeichert.";
    SIDECAR_CHANGED_RELOADED = "Die Bearbeitung wurde außerhalb von Lumen geändert und neu geladen.";
    SIDECAR_CHANGED_KEPT = "Die Bearbeitung wurde auch außerhalb von Lumen geändert. Deine Version wurde gespeichert.";
    SIDECAR_TAKE_FOREIGN = "Fremde Version übernehmen";

    // ----- Fehler -----
    /// Angehaengte technische Details: Vorderteil + Details + Hinterteil.
    DETAILS_PREFIX = " (Details: ";
    DETAILS_SUFFIX = ")";
    ERR_IO = "Die Datei kann nicht gelesen werden.";
    ERR_UNSUPPORTED = "Dieses Dateiformat wird nicht unterstützt.";
    ERR_CORRUPT = "Die RAW-Datei ist beschädigt.";
    ERR_OUT_OF_MEMORY = "Zu wenig Arbeitsspeicher, um dieses Bild zu öffnen.";
    ERR_TOO_LARGE = "Das Bild ist zu groß (höchstens 16 384 Pixel je Kante).";
    ERR_COMPRESSION = "Diese Kompression wird nicht unterstützt.";
    ERR_WORKER_PANIC = "Interner Fehler beim Dekodieren.";
    /// Panik auf `lumen-loupe-prep`/`lumen-loupe-sharp` (Detail eines
    /// GPU-Fehlers, Abschluss-Review R1 N7).
    ERR_WORKER_PANIC_PREP = "Interner Fehler beim Aufbereiten.";
    ERR_TEXTURE_TOO_LARGE = "Das Bild ist zu groß für die Grafikkarte.";
    ERR_GPU = "Grafikfehler beim Verarbeiten des Bildes.";
    /// Neuanlage der Ausgabeziele (Zuschnitt, Undo eines Crops) scheiterte
    /// am Grafikspeicher; die letzten Ziele bleiben.
    CROP_OOM = "Zu wenig Grafikspeicher für diesen Ausschnitt.";
    NO_GPU = "Lumen braucht eine Grafikkarte mit Vulkan (Linux) oder DirectX 12 (Windows). Es wurde keine passende gefunden.";
    /// Danach der Pfad.
    ERR_FILE_NOT_FOUND_PREFIX = "Datei nicht gefunden: ";
    /// Danach der Pfad.
    ERR_FILE_GONE_PREFIX = "Datei nicht mehr vorhanden: ";
    /// Neu-Decode des Vollbilds (nach der Lupe) gescheitert, danach die
    /// Ursache (Abschluss-Review R2 app-data 3).
    ERR_FULL_RELOAD_PREFIX = "Das Bild konnte nicht erneut in voller Größe geladen werden: ";
    ERR_DIALOG_MISSING = "Dateiauswahl ist nicht verfügbar (XDG-Desktop-Portal fehlt). Bild per Kommandozeile öffnen: lumen DATEI";
    DEVICE_LOST_RESTARTING = "Grafikfehler – Lumen startet neu …";
    /// Fehlerseite, wenn der Neustart nicht moeglich war, danach die Ursache.
    DEVICE_LOST_NO_RESTART_PREFIX = "Lumen konnte nach einem Grafikfehler nicht neu starten. Ursache: ";
    /// Fehlerseite nach dem zweiten Neustart in 60 s, danach die Ursache.
    DEVICE_LOST_GIVE_UP_PREFIX = "Lumen ist nach einem Grafikfehler schon einmal neu gestartet und startet nicht erneut. Ursache: ";
    /// stderr bei unbehandeltem GPU-Speichermangel (kein Neustart), danach die Ursache.
    GPU_UNCAPTURED_OOM_PREFIX = "GPU-Speicher reichte für einen Auftrag nicht: ";
    /// stderr bei defekter settings.toml, danach die Ursache.
    SETTINGS_DEFECT_PREFIX = "Einstellungen sind beschädigt und werden beim nächsten Speichern ersetzt: ";
    /// stderr bei nicht lesbarer settings.toml (Rechte, E/A-Fehler), danach die Ursache.
    SETTINGS_UNREADABLE_PREFIX = "Einstellungen konnten nicht gelesen werden; in dieser Sitzung wird nichts gespeichert: ";
    /// stderr, wenn settings.toml nicht geschrieben werden kann, danach die Ursache.
    SETTINGS_WRITE_FAILED_PREFIX = "Einstellungen konnten nicht gespeichert werden: ";

    // ----- Dateidialog -----
    DIALOG_TITLE = "Bild öffnen";
    /// Ordnerwahl „Ordner hinzufügen …“ (N6 Task 15).
    DIALOG_FOLDER_TITLE = "Ordner zum Katalog hinzufügen";
    /// Ordnerwahl „Lumen-Ordner“ (N11: Onboarding, Wiederherstellen).
    DIALOG_LUMEN_FOLDER_TITLE = "Lumen-Ordner wählen";
    DIALOG_FILTER_IMAGES = "Bilder";
    DIALOG_FILTER_ALL = "Alle Dateien";

    // ----- Beenden -----
    /// „Bearbeitung von DSC_0001.NEF konnte nicht gespeichert werden.“
    QUIT_FAILED_PREFIX = "Bearbeitung von ";
    QUIT_FAILED_SUFFIX = " konnte nicht gespeichert werden.";
    QUIT_ANYWAY = "Trotzdem beenden";
    QUIT_CANCEL = "Abbrechen";
    /// Titel des Dialogs (AccessKit-Label).
    QUIT_DIALOG_TITLE = "Beenden";

    // ----- Viewport -----
    /// AccessKit-Label der Bildflaeche (`editor-canvas`).
    VIEWPORT_LABEL = "Bildfläche";

    // ----- Hilfe-Dialog -----
    HELP_TITLE = "Tastenkürzel";
    HELP_COL_KEYS = "Taste";
    HELP_COL_COMMAND = "Befehl";
    HELP_COL_CONDITION = "Wann";
    HELP_SINGLE_KEYS = "Einzeltasten-Kürzel aktiv";
    /// Abschnitte der Hilfe (N7): in der Bibliothek zuerst „Bibliothek“,
    /// im Editor zuerst „Editor“.
    HELP_SECTION_LIBRARY = "Bibliothek";
    HELP_SECTION_COMPARE = "Vergleich";
    HELP_SECTION_EDITOR = "Editor";
    /// Spalte der Bibliotheks- und Vergleichs-Abschnitte (Web: Tasten |
    /// Beschreibung).
    HELP_COL_DESCRIPTION = "Beschreibung";
    DIALOG_CLOSE = "Schließen";

    // ----- Ueber Lumen -----
    ABOUT_TITLE = "Über Lumen";
    // N10: Einfuehrung beim ersten Start (Spec „Onboarding“).
    ONBOARDING_TITLE = "Willkommen bei Lumen";
    ONBOARDING_PAGE_PREFIX = "Seite ";
    ONBOARDING_PAGE_OF = " von ";
    // N11: Seite „Lumen-Ordner“ (nur beim ersten Start ohne Katalog).
    ONBOARDING_P0_HEADING = "Lumen-Ordner";
    ONBOARDING_P0_HINT = "Hier liegen Katalog und Vorschaubilder. Wählen Sie eine lokale Platte; \
        Netzlaufwerke und Sync-Ordner (OneDrive, Dropbox) eignen sich nicht.";
    FOLDER_CHOOSE = "Anderen Ordner wählen …";
    /// Waehrend `lumen-dir-check` laeuft.
    FOLDER_CHECKING = "Ordner wird geprüft …";
    FOLDER_NOT_EMPTY = "Bitte einen leeren Ordner wählen.";
    FOLDER_ADOPT = "Vorhandenen Lumen-Katalog verwenden?";
    /// „Weiter“ auf der Ordnerseite, solange die Frage `FOLDER_ADOPT` steht.
    FOLDER_ADOPT_YES = "Ja, verwenden";
    FOLDER_REMOVABLE_HINT = "Lumen braucht diese Platte bei jedem Start.";
    FOLDER_NEW_CATALOG = "Neuen, leeren Katalog anlegen?";
    FOLDER_NEW_CATALOG_YES = "Anlegen";
    FOLDER_NEW_CATALOG_NO = "Abbrechen";
    // Ablehnungen der Ordnerpruefung (Claude-Entscheidung).
    FOLDER_CARD = "Speicherkarten eignen sich nicht als Lumen-Ordner.";
    FOLDER_NETWORK = "Netzlaufwerke eignen sich nicht als Lumen-Ordner.";
    /// Danach der Grund vom Betriebssystem.
    FOLDER_NOT_WRITABLE = "In diesen Ordner kann Lumen nicht schreiben: ";
    FOLDER_INSIDE_CURRENT = "Der Ordner liegt im aktuellen Lumen-Ordner.";
    FOLDER_NEWER_CATALOG = "Der Katalog in diesem Ordner stammt von einer neueren Lumen-Version.";
    /// Ziel liegt in einem Fotoordner des Katalogs (Final-Review storage-1).
    FOLDER_INSIDE_PHOTO_ROOT = "Der Ordner liegt in einem Fotoordner des Katalogs. Bitte einen Ordner außerhalb wählen.";
    /// `settings.toml` nicht lesbar/schreibbar: der Ort waere nach dem
    /// Neustart vergessen (Final-Review storage-2).
    FOLDER_SETTINGS_UNWRITABLE = "Lumen kann die Einstellungen nicht speichern und sich den Lumen-Ordner deshalb nicht merken. Bitte prüfen Sie die Datei settings.toml.";
    /// Pfad ist kein gueltiges UTF-8: `settings.toml` koennte ihn nicht
    /// speichern (Claude-Entscheidung).
    FOLDER_NOT_UTF8 = "Diesen Pfad kann Lumen sich nicht merken. Bitte einen Ordner ohne ungewöhnliche Zeichen im Namen wählen.";
    ONBOARDING_P1_HEADING = "Willkommen";
    ONBOARDING_P1_WHAT = "Lumen entwickelt RAW-Fotos. Ihre Originale bleiben unverändert: Bearbeitungen \
        liegen im Katalog und in .lumen-Begleitdateien neben dem Foto.";
    ONBOARDING_P1_CATALOG = "Der Katalog liegt hier:";
    ONBOARDING_P2_HEADING = "Fotos hinzufügen";
    ONBOARDING_P2_FOLDER_HINT = "Wählen Sie einen Ordner mit Fotos. Lumen liest die Bilder dort, ohne sie zu verschieben.";
    ONBOARDING_ADD_FOLDER = "Ordner hinzufügen …";
    ONBOARDING_P2_CARD_HINT = "Eine Speicherkarte erkennt Lumen automatisch und bietet den Kamera-Import an. \
        Der Import läuft im Hintergrund weiter, auch wenn Sie diese Einführung schließen.";
    ONBOARDING_P3_HEADING = "Neue Versionen";
    ONBOARDING_UPDATE_CHECK = "Beim Start nach neuen Versionen suchen";
    ONBOARDING_P3_PRIVACY = "Dabei ruft Lumen eine Datei von lumen.mr-development.de ab. \
        Es werden keine Daten über Ihre Fotos übertragen. Ohne Haken baut Lumen keine Verbindung auf.";
    ONBOARDING_P3_HELP = "Die Tastenkürzel zeigt die Hilfe (?). Diese Einführung finden Sie unter Hilfe.";
    ONBOARDING_NEXT = "Weiter";
    ONBOARDING_BACK = "Zurück";
    ONBOARDING_SKIP = "Überspringen";
    ONBOARDING_FINISH = "Fertig";
    ABOUT_TAGLINE = "RAW-Entwickler für Linux und Windows";
    /// „Version 0.1.0“, danach die Version aus Cargo.toml.
    ABOUT_VERSION_PREFIX = "Version ";
    ABOUT_LICENSE = "Lizenz: AGPL-3.0-or-later mit Lumen-Plugin-Ausnahme";
    ABOUT_LIBRAW = "LibRaw 0.22.3 (LGPL-2.1), statisch gelinkt.";
    /// „Quellcode: <Repo> (Tag v<Version>)“ als Link, Version aus Cargo.toml.
    ABOUT_SOURCE_PREFIX = "Quellcode: https://github.com/phash/lumen-light (Tag v";
    ABOUT_SOURCE_SUFFIX = ")";
    ABOUT_FONTS = "Schriften: Noto Sans, Noto Sans Mono, Noto Sans Symbols und Noto Sans Symbols 2 \
        (SIL Open Font License 1.1, Lizenztext in OFL.txt)";

    // ----- Hauptansicht und Katalog (N6) -----
    /// Umschalter oben (`view-library`/`view-editor`).
    VIEW_TAB_LIBRARY = "Bibliothek";
    VIEW_TAB_EDITOR = "Editor";
    /// Ueberschrift der Bibliothek (`library-heading`).
    LIBRARY_HEADING = "Bibliothek";
    /// Bis zur ersten Antwort des Katalogs (`library-loading`).
    LIBRARY_LOADING = "Lädt …";
    CATALOG_LOCKED = "Lumen läuft bereits mit diesem Katalog. Bitte das andere Fenster verwenden.";
    CATALOG_NEWER = "Der Katalog stammt aus einer neueren Lumen-Version und kann nicht geöffnet werden.";
    CATALOG_FOREIGN = "Die Datei ist kein Lumen-Katalog.";
    /// „… Sicherung: /pfad/catalog-v1-….sqlite“, danach der Pfad.
    CATALOG_MIGRATION_FAILED_PREFIX = "Die Aktualisierung des Katalogs ist gescheitert und wurde zurückgenommen. Sicherung: ";
    /// Andere Fehler beim Öffnen, danach der Grund.
    CATALOG_OPEN_FAILED_PREFIX = "Der Katalog konnte nicht geöffnet werden: ";
    CATALOG_CORRUPT = "Der Katalog ist beschädigt.";
    CATALOG_CORRUPT_HINT = "Bearbeitungen kommen beim erneuten Import aus den .lumen-Dateien zurück.";
    CATALOG_RESTORE_BACKUP = "Letzte Sicherung wiederherstellen";
    CATALOG_RECREATE = "Neuen Katalog anlegen";
    /// Seite „Lumen-Ordner nicht erreichbar“ (N11), danach der Pfad.
    CATALOG_MISSING = "Lumen-Ordner nicht erreichbar";
    CATALOG_MISSING_HINT = "Ist die Platte angeschlossen?";
    CATALOG_MISSING_RETRY = "Erneut versuchen";
    CATALOG_MISSING_CHOOSE = "Anderen Ordner wählen …";
    /// Platzhalter der Bibliothek, bis der Lumen-Ordner feststeht (N11).
    CATALOG_AWAIT_FOLDER = "Der Katalog wird geöffnet, sobald der Lumen-Ordner feststeht.";

    // ----- Lumen-Ordner verschieben (N11 Task 5) -----
    MENU_FILE_MOVE_LUMEN_FOLDER = "Lumen-Ordner verschieben …";
    MOVE_CONFIRM_TITLE = "Lumen-Ordner verschieben?";
    /// „Katalog und Vorschaubilder (<GB> GB) werden nach <Ziel> kopiert.“
    MOVE_CONFIRM_PREFIX = "Katalog und Vorschaubilder (";
    MOVE_CONFIRM_MIDDLE = " GB) werden nach ";
    MOVE_CONFIRM_SUFFIX = " kopiert.";
    MOVE_RESTART_HINT = "Lumen startet danach neu.";
    MOVE_CONFIRM_YES = "Verschieben";
    MOVE_CONFIRM_NO = "Abbrechen";
    MOVE_COPYING = "Lumen-Ordner wird kopiert …";
    MOVE_VERIFYING = "Kopie wird geprüft …";
    MOVE_CANCEL = "Abbrechen";
    MOVE_CANCELLING = "Wird abgebrochen …";
    /// Waehrend `lumen-dir-check` das Ziel des Verschiebens prueft
    /// (Final-Review cross-1).
    MOVE_CHECKING = "Ziel wird geprüft …";
    MOVE_BUSY =
        "Bitte erst laufende Importe, Exporte, Schärfe-Prüfungen und Speichervorgänge abwarten oder abbrechen.";
    MOVE_ERROR_TITLE = "Lumen-Ordner nicht verschoben";
    MOVE_NO_SPACE = "Auf dem Ziel ist nicht genug Platz.";
    /// Fehler beim Kopieren/Pruefen: dieser Text + Grund.
    MOVE_FAILED_PREFIX = "Das Verschieben ist fehlgeschlagen, der Lumen-Ordner bleibt am alten Ort. Grund: ";
    MOVE_CHECKSUM_PREFIX = "Die Kopie stimmt nicht mit dem Original überein: ";
    MOVE_SETTINGS_FAILED_PREFIX = "Der neue Ort ließ sich nicht in den Einstellungen speichern, der Lumen-Ordner bleibt am alten Ort. Grund: ";
    MOVE_RESTART_FAILED = "Der Lumen-Ordner ist verschoben. Lumen konnte nicht neu starten und öffnet den Katalog am neuen Ort.";
    MOVE_CLOSE = "Schließen";
    MOVE_THREAD_FAILED = "Der Kopiervorgang ist unerwartet beendet worden.";
    /// „Die alten Katalogdaten liegen noch unter <Pfad> (<GB> GB).“
    MOVE_OLD_DATA_PREFIX = "Die alten Katalogdaten liegen noch unter ";
    MOVE_OLD_DATA_MIDDLE = " (";
    MOVE_OLD_DATA_SUFFIX = " GB).";
    MOVE_OLD_DATA_DELETE = "Alte Daten löschen";
    MOVE_OLD_DATA_CLOSE = "Schließen";
    MOVE_OLD_DATA_DELETING = "Wird gelöscht …";
    MOVE_OLD_DATA_FAILED_PREFIX = "Die alten Daten ließen sich nicht ganz löschen: ";

    // ----- Meta-Steuerung der Bibliothek (N6 Task 13, `MetaControls.tsx`) -----
    /// Gruppe der Sterne.
    META_RATING_GROUP = "Bewertung";
    META_STAR_FILLED = "★";
    META_STAR_EMPTY = "☆";
    /// Tooltip am aktuellen Stern: „3 Sterne – erneut klicken entfernt“.
    META_STAR_AGAIN_SUFFIX = " – erneut klicken entfernt";
    /// Null-Knopf der Stapelleiste (`{prefix}-star-0`).
    META_STAR_CLEAR = "Keine Sterne";
    /// Name des Ausloesers „Farblabel: Rot“, danach der Labelname.
    META_LABEL_TRIGGER_PREFIX = "Farblabel: ";
    META_LABEL_TRIGGER_NONE = "Farblabel: keins";
    /// Tooltip „Farblabel Rot“, danach der Labelname.
    META_LABEL_TOOLTIP_PREFIX = "Farblabel ";
    /// Tooltip ohne Label und Name des Menues.
    META_LABEL_CHOOSE = "Farblabel wählen";
    META_LABEL_NONE = "Keins";
    /// Gruppe der Markierungs-Knoepfe.
    META_FLAG_GROUP = "Markierung";
    META_FLAG_GLYPH = "⚑";
    META_REJECT_GLYPH = "✖";
    META_PICK_TOOLTIP = "Als ausgewählt markieren";
    META_REJECT_TOOLTIP = "Als abgelehnt markieren";
    /// Knopf der Stapelleiste (`{prefix}-unflag`).
    META_UNFLAG = "Markierung entfernen";

    // ----- Raster und Liste (N6 Task 14, `LibraryGrid.tsx`, `LibraryList.tsx`) -----
    /// Name von `image-grid` und `image-list`.
    LIBRARY_GRID_LABEL = "Bilder";
    /// Dateiname in Anfuehrungszeichen: „ + Name + Suffix.
    QUOTE_OPEN = "„";
    /// „„name“ auswählen“ (Checkbox).
    IMAGE_SELECT_SUFFIX = "“ auswählen";
    /// Knopf der Kachel (`image-edit-{id}`, kompakt).
    IMAGE_EDIT_COMPACT = "Bearbeiten";
    /// Name des kompakten Knopfs: „„name“ im Editor öffnen“.
    IMAGE_EDIT_NAME_SUFFIX = "“ im Editor öffnen";
    /// Knopf der Listenzeile (`image-edit-{id}`).
    IMAGE_EDIT_FULL = "Im Editor öffnen";
    /// `image-delete-{id}` (O2 = a: nur aus dem Katalog).
    IMAGE_DELETE = "Entfernen";
    /// Name: „„name“ aus dem Katalog entfernen“.
    IMAGE_DELETE_NAME_SUFFIX = "“ aus dem Katalog entfernen";
    // Abzeichen der Kachel/Zeile.
    BADGE_MISSING = "Fehlt";
    BADGE_OFFLINE = "Offline";
    BADGE_STALE = "Vorschau veraltet";
    BADGE_SIDECAR_NEWER = "Bearbeitung aus neuerer Version";
    BADGE_SIDECAR_UNREADABLE = "Bearbeitung nicht lesbar";
    // N7 Task 4: `loupe-sidecar` bei `mismatch` (N6 zeigt dafuer kein Abzeichen).
    BADGE_SIDECAR_MISMATCH = "Begleitdatei gehört zu einer anderen Datei";
    BADGE_FORMAT_UNKNOWN = "Format nicht erkannt";
    BADGE_UNREADABLE = "Datei nicht lesbar";
    BADGE_META_PENDING = "Metadaten folgen";
    /// Kurztext bei Nikon HE/HE★, Name und Tooltip = `HE_NOTICE`.
    BADGE_HE = "HE nicht unterstützt";
    // Formatkuerzel des Platzhalters (`ImageThumb.tsx:4-11`).
    THUMB_RAW = "RAW";
    THUMB_JPG = "JPG";
    THUMB_PNG = "PNG";
    THUMB_TIFF = "TIFF";
    THUMB_OTHER = "BILD";
    /// „Änderung nicht gespeichert: <Grund>“ (`library-error`).
    META_SAVE_FAILED_PREFIX = "Änderung nicht gespeichert: ";
    REMOVE_FAILED_PREFIX = "Entfernen aus dem Katalog fehlgeschlagen: ";
    /// Positionsansage „Bild 312 von 10 412“: Teile.
    POSITION_PREFIX = "Bild ";
    POSITION_MIDDLE = " von ";
    /// Fehlender Wert in der Liste (`formatSize`).
    NO_VALUE = "—";
    /// Trenner der Listenangaben („25 MB · RAW“).
    LIST_SEP = " · ";
    LIST_ISO_PREFIX = "ISO ";
    LIST_APERTURE_PREFIX = "f/";
    LIST_EXPOSURE_SUFFIX = " s";
    // Kompression in der Liste (Plugin-Spec Anhang, Kamera-Menue).
    COMPRESSION_LOSSLESS = "Verlustfrei komprimiert";
    COMPRESSION_LOSSY = "Verlustbehaftet komprimiert";
    COMPRESSION_UNCOMPRESSED = "Unkomprimiert";
    COMPRESSION_HE = "High Efficiency";
    COMPRESSION_HE_STAR = "High Efficiency★";
    // Befehle der Bibliothek (Hilfe-Tabelle, Bus).
    CMD_LIBRARY_TOGGLE_SELECT = "Auswahl umschalten";
    CMD_LIBRARY_RATE = "Bewertung setzen";
    CMD_LIBRARY_LABEL = "Farblabel setzen";
    CMD_LIBRARY_FLAG_PICK = "Als ausgewählt markieren";
    CMD_LIBRARY_FLAG_REJECT = "Als abgelehnt markieren";
    CMD_LIBRARY_FLAG_NONE = "Markierung entfernen";
    CMD_LIBRARY_OPEN_EDITOR = "Im Editor öffnen";
    CMD_LIBRARY_SELECT_ALL = "Alle auswählen";

    // ----- Bibliothek: Leisten, Zustaende, Import (N6 Task 15) -----
    // Filterleiste (`FilterBar.tsx`, Texte exakt wie im Web).
    /// Name von `library-filter-bar`.
    FILTER_BAR_LABEL = "Filter";
    FILTER_RATING_CAPTION = "Bewertung";
    FILTER_RATING_ALL = "Alle";
    FILTER_RATING_1 = "ab 1 Stern";
    FILTER_RATING_2 = "ab 2 Sternen";
    FILTER_RATING_3 = "ab 3 Sternen";
    FILTER_RATING_4 = "ab 4 Sternen";
    FILTER_RATING_5 = "5 Sterne";
    FILTER_LABEL_CAPTION = "Farblabel";
    FILTER_LABEL_NONE = "Ohne Label";
    FILTER_LABEL_NONE_TOOLTIP = "Bilder ohne Farblabel";
    FILTER_FLAG_CAPTION = "Markierung";
    FILTER_FLAG_ALL = "Alle";
    FILTER_FLAG_PICK = "Ausgewählt";
    FILTER_FLAG_NONE = "Ohne Markierung";
    FILTER_FLAG_REJECT = "Abgelehnt";
    FILTER_SORT_CAPTION = "Sortierung";
    SORT_CREATED_DESC = "Neueste zuerst";
    SORT_CREATED_ASC = "Älteste zuerst";
    SORT_RATING_DESC = "Beste Bewertung";
    SORT_NAME_ASC = "Dateiname A–Z";
    FILTER_RESET = "Filter zurücksetzen";
    /// Gruppe Raster/Liste.
    VIEW_GROUP = "Ansicht";
    VIEW_GRID = "Raster";
    VIEW_LIST = "Liste";
    /// Regler `library-tile-size` (A33).
    TILE_SIZE = "Kachelgröße";
    // Kopf der Bibliothek.
    /// Zaehler: „1 Bild“ bzw. „10 412“ + „ Bilder“, gefiltert „37“ + „ von “ + „10 412“.
    COUNT_ONE = "1 Bild";
    COUNT_SUFFIX = " Bilder";
    COUNT_OF = " von ";
    /// Knopf `library-shortcuts-open` (`Library.tsx:394-407`).
    SHORTCUTS_OPEN = "Tastenkürzel";
    SHORTCUTS_KEY = "?";
    // Quellenleiste.
    SOURCES_TITLE = "Quellen";
    /// Name von `library-sources-toggle`.
    SOURCES_TOGGLE = "Quellen ein- oder ausblenden";
    SOURCE_ALL = "Alle Fotos";
    SOURCE_LAST_IMPORT = "Letzter Import";
    SOURCE_MISSING = "Fehlende Dateien";
    SOURCES_FOLDERS = "Ordner";
    /// Hinter dem Ordnernamen bei ausgehaengtem Laufwerk.
    FOLDER_OFFLINE_SUFFIX = " (offline)";
    FOLDER_EXPAND = "Aufklappen";
    FOLDER_COLLAPSE = "Zuklappen";
    /// Menueknopf je Ordner: Zeichen und Name „Aktionen für „Fotos““.
    FOLDER_MENU_GLYPH = "…";
    FOLDER_MENU_PREFIX = "Aktionen für „";
    QUOTE_CLOSE = "“";
    FOLDER_RESCAN = "Neu einlesen";
    FOLDER_REVEAL = "Im Dateimanager zeigen";
    FOLDER_REMOVE = "Aus Katalog entfernen …";
    /// Bestaetigung: „Ordner „Fotos“ mit 10 300 Bildern aus dem Katalog entfernen? …“.
    FOLDER_REMOVE_PREFIX = "Ordner „";
    FOLDER_REMOVE_MIDDLE = "“ mit ";
    FOLDER_REMOVE_ONE_IMAGE = "1 Bild";
    FOLDER_REMOVE_IMAGES_SUFFIX = " Bildern";
    FOLDER_REMOVE_SUFFIX = " aus dem Katalog entfernen? Dateien und Bearbeitungsdateien bleiben auf der Platte. Bewertungen gehen verloren, wenn sie nicht in XMP stehen.";
    REMOVE_CONFIRM = "Entfernen";
    REMOVE_CANCEL = "Abbrechen";
    IMPORT_FOLDER_OPEN = "Ordner hinzufügen …";
    CARD_IMPORT_OPEN = "Von Karte importieren …";
    // Stapelleiste (`Library.tsx`, `batch-meta`).
    /// Gruppe „Auswahl (12) bewerten“.
    BATCH_GROUP_PREFIX = "Auswahl (";
    BATCH_GROUP_SUFFIX = ") bewerten";
    BATCH_CAPTION = "Auswahl:";
    BATCH_LABEL_TRIGGER = "Farblabel für Auswahl";
    BATCH_CLEAR = "Auswahl aufheben";
    /// Ansage nach Esc bzw. „Auswahl aufheben“.
    SELECTION_CLEARED = "Auswahl aufgehoben";
    // Leer-, Lade- und Fehlerzustaende.
    LIBRARY_EMPTY = "Noch keine Bilder im Katalog.";
    LIBRARY_FILTER_EMPTY = "Keine Bilder passen zu diesem Filter.";
    LIBRARY_SOURCE_EMPTY = "In diesem Ordner sind keine Bilder.";
    LIBRARY_RETRY = "Erneut versuchen";
    /// Ladefehler (`library-error`), danach der Grund.
    LIBRARY_LOAD_FAILED_PREFIX = "Bilder konnten nicht geladen werden: ";
    HIDDEN_NOTICE_ONE = "1 importiertes Bild ist durch den Filter ausgeblendet.";
    /// „12“ + dieser Text.
    HIDDEN_NOTICE_SUFFIX = " importierte Bilder sind durch den Filter ausgeblendet.";
    // Jobleiste.
    /// Name von `job-bar`.
    JOB_BAR_LABEL = "Laufende Aufgaben";
    JOB_CANCEL = "Abbrechen";
    /// Fortschritt „312/1 000“: Trenner.
    JOB_PROGRESS_SEP = "/";
    /// Fortschritt ohne bekannte Gesamtzahl.
    JOB_PROGRESS_UNKNOWN = " …";
    // Entfernen (O2 = a, A55).
    IMAGE_DELETE_CONFIRM = "Aus Katalog entfernen?";
    IMAGE_DELETE_CANCEL = "Abbrechen";
    /// Menue „Bibliothek → Auswahl aus Katalog entfernen …“.
    CMD_LIBRARY_REMOVE_SELECTED = "Auswahl aus Katalog entfernen …";
    REMOVE_SELECTED_ONE = "1 Bild aus dem Katalog entfernen?";
    /// „12“ + dieser Text.
    REMOVE_SELECTED_SUFFIX = " Bilder aus dem Katalog entfernen?";
    REMOVE_SELECTED_HINT = "Dateien, .lumen- und .xmp-Dateien bleiben auf der Platte.";
    // Menue „Bibliothek“ und Import.
    MENU_LIBRARY = "Bibliothek";
    MENU_FILE_ADD_FOLDER = "Ordner hinzufügen …";
    CMD_LIBRARY_RESCAN = "Neu einlesen";
    /// Menue „Bibliothek → Vorschaubilder neu erzeugen“ (N6 Task 20).
    CMD_LIBRARY_REBUILD_THUMBS = "Vorschaubilder neu erzeugen";
    /// Menue-Haekchen (N6 Task 19, `import.xmp_write`).
    CMD_LIBRARY_TOGGLE_XMP_WRITE = "Bewertungen in XMP schreiben";
    /// Ablegen von Bilddateien: „1 Ordner wird …“ / „2“ + Suffix.
    IMPORT_FOLDERS_ONE = "1 Ordner wird in den Katalog aufgenommen.";
    IMPORT_FOLDERS_SUFFIX = " Ordner werden in den Katalog aufgenommen.";
    IMPORT_ALREADY = "Dieser Ordner ist schon im Katalog. Er wird neu eingelesen.";
    IMPORT_CARD_HINT = "Dateien auf der Karte werden nur verknüpft, nicht kopiert. Zum Kopieren „Von Karte importieren“ verwenden.";
    IMPORT_CARD_LINK = "Trotzdem verknüpfen";
    IMPORT_CARD_COPY = "Von Karte importieren";
    /// „Import fertig: 1 000 Bilder, 3 übersprungen, 1 Fehler.“ in Teilen.
    IMPORT_DONE_PREFIX = "Import fertig: ";
    IMPORT_DONE_SKIPPED_SUFFIX = " übersprungen";
    IMPORT_DONE_FAILED_SUFFIX = " Fehler";
    IMPORT_DONE_END = ".";
    IMPORT_UNSUPPORTED_ONE = "1 Datei mit nicht unterstütztem Namen übersprungen";
    /// „3“ + dieser Text.
    IMPORT_UNSUPPORTED_SUFFIX = " Dateien mit nicht unterstütztem Namen übersprungen";
    /// Dialog `import-result`.
    IMPORT_RESULT_TITLE = "Import: nicht alle Dateien gelesen";
    /// „… und 12“ + „ weitere“.
    IMPORT_RESULT_MORE_PREFIX = "… und ";
    IMPORT_RESULT_MORE_SUFFIX = " weitere";
    /// Trenner Pfad – Grund.
    IMPORT_RESULT_SEP = " – ";
    /// Ansage nach dem Entfernen: „1 Bild aus dem Katalog entfernt.“ / „12“ + Suffix.
    REMOVED_ONE = "1 Bild aus dem Katalog entfernt.";
    REMOVED_SUFFIX = " Bilder aus dem Katalog entfernt.";
    // Bibliothek <-> Editor (N6 Task 16).
    /// „Das Laufwerk „T7“ ist nicht verbunden.“ in Teilen.
    VOLUME_OFFLINE_PREFIX = "Das Laufwerk „";
    VOLUME_OFFLINE_SUFFIX = "“ ist nicht verbunden.";
    /// Laufwerk ohne bekannten Namen.
    VOLUME_UNKNOWN = "unbekannt";
    FILE_MISSING = "Die Datei fehlt.";
    /// Blaettern im Editor: „1 nicht verfügbares Bild übersprungen.“ /
    /// „2“ + Suffix (A65).
    NAV_SKIPPED_ONE = "1 nicht verfügbares Bild übersprungen.";
    /// Watcher (N6 Task 18): Banner `watch-limit`.
    WATCH_LIMIT = "Lumen kann nicht alle Ordner überwachen (Systemgrenze erreicht). Änderungen werden beim Zurückkehren ins Fenster abgeglichen.";
    /// Verschiebe-Erkennung: „1 verschobenes Bild wiedergefunden.“ / „2“ +
    /// Suffix.
    MOVED_ONE = "1 verschobenes Bild wiedergefunden.";
    MOVED_SUFFIX = " verschobene Bilder wiedergefunden.";
    NAV_SKIPPED_SUFFIX = " nicht verfügbare Bilder übersprungen.";
    CATALOG_ADD_FOLDER_NOTICE = "Dieses Bild ist nicht im Katalog.";
    CATALOG_ADD_FOLDER = "Ordner in den Katalog aufnehmen";
    // Kamera-Import (N6 Task 17).
    /// Menue „Datei → Von Karte importieren …“ (`builtin.import.card`).
    MENU_FILE_IMPORT_CARD = "Von Karte importieren …";
    /// Banner „Speicherkarte „NIKON Z6_3“ erkannt.“ in Teilen.
    CARD_DETECTED_PREFIX = "Speicherkarte „";
    CARD_DETECTED_SUFFIX = "“ erkannt.";
    CARD_DETECTED_IMPORT = "Importieren …";
    CARD_DISMISS = "Ignorieren";
    /// Quellenzeile „Karte (E:)“ / „Karte (NIKON Z6_3)“ in Teilen.
    CARD_SOURCE_PREFIX = "Karte (";
    CARD_SOURCE_SUFFIX = ")";
    /// Dialog `card-import-dialog`.
    CARD_DIALOG_TITLE = "Von Karte importieren";
    /// Kopf „Karte: NIKON Z6_3 (E:) · 1 234 Fotos · 41,2 GB“ in Teilen.
    CARD_HEADER_PREFIX = "Karte: ";
    CARD_PLACE_PREFIX = " (";
    CARD_PLACE_SUFFIX = ")";
    /// Trenner der Zeilen (Mittelpunkt).
    CARD_SEP = " · ";
    /// „1 Foto“ / „12“ + „ Fotos“.
    CARD_PHOTOS_ONE = "1 Foto";
    CARD_PHOTOS_SUFFIX = " Fotos";
    /// „41,2“ + „ GB“.
    CARD_GB_SUFFIX = " GB";
    CARD_TARGET_LABEL = "Ziel:";
    CARD_TARGET_CHANGE = "Ändern …";
    CARD_TARGET_NONE = "kein Zielordner";
    CARD_FOLDER_PATTERN = "Ordner: JJJJ/JJJJ-MM-TT (nach Aufnahmedatum)";
    CARD_GROUP_ALL = "Alle";
    CARD_LIKELY_PRESENT = "vermutlich schon da";
    CARD_FROM_MTIME = "Datum aus Dateizeit";
    /// „Ausgewählt: 1 210 Fotos · 39,9 GB · frei am Ziel: 412 GB“ in Teilen.
    CARD_SELECTED_PREFIX = "Ausgewählt: ";
    CARD_FREE_PREFIX = "frei am Ziel: ";
    /// Freier Platz noch unbekannt.
    CARD_FREE_PENDING = "…";
    CARD_FREE_UNKNOWN = "unbekannt";
    CARD_SPACE_WARNING = "Am Ziel ist nicht genug Platz frei.";
    CARD_TARGET_ON_CARD = "Der Zielordner liegt auf der Speicherkarte. Bitte einen Ordner auf einem anderen Laufwerk wählen.";
    CARD_TARGET_FAILED_PREFIX = "Zielordner nicht anlegbar: ";
    /// „Aufnahmedaten werden gelesen“ + „ … “ + „312“ + „ von “ + „1 234“.
    CARD_SCAN_LABEL = "Aufnahmedaten werden gelesen";
    CARD_SCAN_DOTS = " … ";
    /// „27“ + dieser Text; eine Datei: eigener Text.
    CARD_OTHER_ONE = "1 andere Datei wird nicht importiert.";
    CARD_OTHER_SUFFIX = " andere Dateien werden nicht importiert.";
    CARD_START = "Importieren";
    CARD_CANCEL = "Abbrechen";
    /// „Die Karte wurde entfernt. “ + „312“ + „ Fotos sind importiert.“
    CARD_REMOVED_PREFIX = "Die Karte wurde entfernt. ";
    CARD_REMOVED_ONE = "1 Foto ist importiert.";
    CARD_REMOVED_SUFFIX = " Fotos sind importiert.";
    /// „2“ + dieser Text (A59).
    CARD_DUP_UNCHECKED_ONE = "1 Foto kopiert, Duplikatprüfung nicht möglich (Laufwerk nicht verbunden).";
    CARD_DUP_UNCHECKED_SUFFIX = " Fotos kopiert, Duplikatprüfung nicht möglich (Laufwerk nicht verbunden).";

    // ----- Export (N8 Task 9, Spec N8 „Einstieg“, „Dialog“, „Fortschritt“) -----
    /// Menue „Datei → Exportieren …“ (`builtin.file.export`, Strg+E).
    MENU_FILE_EXPORT = "Exportieren …";
    /// Titel „Exportieren — 12 Bilder“ in Teilen; ein Bild: eigener Text.
    EXPORT_TITLE_PREFIX = "Exportieren — ";
    EXPORT_TITLE_SUFFIX = " Bilder";
    EXPORT_TITLE_ONE = "Exportieren — 1 Bild";
    EXPORT_PRESET = "Vorgabe";
    EXPORT_PRESET_WEB = "Web";
    EXPORT_PRESET_FULL = "Voll";
    EXPORT_PRESET_TIFF = "TIFF 16";
    EXPORT_FORMAT = "Format";
    EXPORT_FORMAT_JPEG = "JPEG";
    EXPORT_FORMAT_PNG = "PNG";
    EXPORT_FORMAT_TIFF = "TIFF";
    EXPORT_QUALITY = "Qualität";
    /// TIFF-Kompression (Name des Auswahlfelds) und ihre Werte.
    EXPORT_COMPRESSION = "Kompression";
    EXPORT_COMPRESSION_NONE = "Keine";
    EXPORT_COMPRESSION_DEFLATE = "Deflate";
    EXPORT_SIZE = "Größe";
    EXPORT_SIZE_ORIGINAL = "Original";
    EXPORT_SIZE_LONG_EDGE = "Lange Kante";
    EXPORT_PX = "px";
    EXPORT_META = "Metadaten";
    EXPORT_META_CAMERA = "Kamera und Objektiv";
    EXPORT_META_NONE = "Keine";
    EXPORT_TARGET = "Ziel";
    EXPORT_TARGET_BESIDE = "Ordner „Export“ neben dem Original";
    EXPORT_TARGET_FIXED = "Fester Ordner";
    /// Knopf neben dem festen Ordner (Ordnerdialog).
    EXPORT_TARGET_PICK = "…";
    /// Fester Ordner noch nicht gewaehlt.
    EXPORT_TARGET_NONE = "kein Ordner gewählt";
    /// „2“ + „ Bilder offline, werden übersprungen.“; ein Bild: eigener Text.
    EXPORT_OFFLINE_ONE = "1 Bild offline, wird übersprungen.";
    EXPORT_OFFLINE_SUFFIX = " Bilder offline, werden übersprungen.";
    EXPORT_CARD_TARGET = "Exportieren auf die Speicherkarte ist nicht möglich.";
    EXPORT_CANCEL = "Abbrechen";
    EXPORT_CONFIRM = "Exportieren";
    /// Jobleiste: „Export“ + „ 5/12“.
    EXPORT_JOB = "Export";
    /// Zusatz in der Jobleiste: Hintergrund bekommt kein GPU-Budget.
    EXPORT_GPU_BUDGET_WAIT = " – wartet auf GPU-Budget";
    /// Bestaetigter Stapel wartet (Vollbild, Katalogstand): „Export wartet“ +
    /// „ 0/12“.
    EXPORT_JOB_WAITING = "Export wartet";
    /// Abgebrochen: „Abgebrochen: “ + „3“ + „ von “ + „12“ + „ exportiert“
    /// (mit Fehlern „ exportiert, “ + „1“ + „ Fehler“).
    EXPORT_DONE_CANCELLED_PREFIX = "Abgebrochen: ";
    EXPORT_DONE_CANCELLED_MID = " von ";
    EXPORT_DONE_CANCELLED_SUFFIX = " exportiert";
    /// Ende: „12“ + „ Bilder exportiert“ bzw. „12“ + „ exportiert, “ + „1“ +
    /// „ Fehler“.
    EXPORT_DONE_ONE = "1 Bild exportiert";
    EXPORT_DONE_SUFFIX = " Bilder exportiert";
    EXPORT_DONE_FAILED_MID = " exportiert, ";
    EXPORT_DONE_FAILED_SUFFIX = " Fehler";
    EXPORT_OPEN_FOLDER = "Ordner öffnen";
    /// Dialog `export-errors` (Datei + Grund, danach Hinweise).
    EXPORT_RESULT_TITLE = "Export: Fehler und Hinweise";
    /// Beenden: „Export läuft (“ + „5“ + „ / “ + „12“ + „). Beenden bricht ihn ab.“
    EXPORT_QUIT_PREFIX = "Export läuft (";
    EXPORT_QUIT_SEP = " / ";
    EXPORT_QUIT_SUFFIX = "). Beenden bricht ihn ab.";
    /// Beenden mit gesendetem Veroeffentlichen (Final-Review N9).
    PUBLISH_QUIT =
        "Ein Preset wird gerade veröffentlicht. Beim Beenden erfährt Lumen nicht, ob es geklappt hat.";
    /// Hinweis je Bild (E14).
    EXPORT_HINT_SIDECAR_NEWER = "Begleitdatei neuer als Katalog, Katalogstand exportiert";
    EXPORT_HINT_SIDECAR_BROKEN_CATALOG = "Begleitdatei defekt oder unlesbar, Katalogstand exportiert";
    EXPORT_HINT_SIDECAR_BROKEN_DEFAULT =
        "Begleitdatei defekt oder unlesbar, Standardeinstellungen exportiert";
    /// Gruende je `ExportError`.
    EXPORT_ERR_IO = "Lese- oder Schreibfehler";
    EXPORT_ERR_DISK_FULL = "Kein Platz mehr am Ziel";
    EXPORT_ERR_NOT_WRITABLE = "Zielordner ist nicht beschreibbar";
    EXPORT_ERR_TARGET_MISSING = "Zielordner nicht gefunden (Laufwerk nicht verbunden?)";
    EXPORT_ERR_ENCODE = "Datei konnte nicht erzeugt werden";
    EXPORT_ERR_OFFLINE = "Laufwerk nicht verbunden";
    EXPORT_ERR_ON_CARD = "Ziel liegt auf der Speicherkarte";
    EXPORT_ERR_DECODE = "Bild konnte nicht gelesen werden";
    EXPORT_ERR_GPU = "Grafikfehler";
    EXPORT_ERR_CANCELLED = "Abgebrochen";
    EXPORT_ERR_INTERNAL = "Interner Fehler";
    /// Zielname zu lang oder auf dem Ziel-Dateisystem ungueltig (ENAMETOOLONG/EINVAL).
    EXPORT_ERR_BAD_NAME = "Dateiname ist für das Ziel zu lang oder ungültig";
    /// Detail zu `EXPORT_ERR_INTERNAL`, wenn der Export-Thread abstuerzt.
    EXPORT_ERR_THREAD_PANIC = "Export-Thread abgestürzt";

    // ----- N7 Lupe (Task 4) -----
    /// Unsichtbarer Titel der Lupe: „Lupe: “ + Dateiname (Name des Dialogs).
    LOUPE_TITLE_PREFIX = "Lupe: ";
    /// `loupe-close`.
    LOUPE_CLOSE = "Lupe schließen";
    /// Glyphe von `loupe-close`.
    LOUPE_CLOSE_GLYPH = "✕";
    /// `loupe-prev` / `loupe-next` (Name und Glyphe, `Loupe.tsx`).
    LOUPE_PREV = "Vorheriges Bild";
    LOUPE_NEXT = "Nächstes Bild";
    LOUPE_PREV_GLYPH = "‹";
    LOUPE_NEXT_GLYPH = "›";
    /// `loupe-auto-advance`.
    LOUPE_AUTO_ADVANCE = "Nach Bewertung automatisch weiter";
    /// Gruppe der Leiste unten.
    LOUPE_RATE_GROUP = "Bild bewerten";
    /// Titel von `loupe-stale` (Desktop-Text).
    LOUPE_STALE_TITLE = "Vorschau wird gerade erneuert";
    /// `loupe-placeholder` ohne Bild, Decode laeuft bzw. folgt.
    LOUPE_NO_PREVIEW = "Noch keine Vorschau – wird erzeugt …";
    /// `loupe-placeholder`, Datei fehlt und kein Cache-Bild.
    LOUPE_MISSING_NO_PREVIEW = "Datei fehlt – keine Vorschau vorhanden.";
    /// Hinweis und Titel von `loupe-edit`, Datei fehlt.
    LOUPE_FILE_MISSING = "Datei fehlt – Ordner wieder verbinden";
    /// Hinweis und Titel von `loupe-edit`, Laufwerk offline.
    LOUPE_OFFLINE = "Laufwerk nicht verbunden";
    /// `loupe-placeholder` nach Decode-Fehler ohne Cache-Bild; dahinter das
    /// Detail.
    LOUPE_UNREADABLE = "Bild kann nicht gelesen werden.";
    /// Knopf `image-loupe-{id}`.
    IMAGE_LOUPE = "Lupe";
    /// Name: „„name“ in der Lupe ansehen“.
    IMAGE_LOUPE_NAME_SUFFIX = "“ in der Lupe ansehen";
    /// Menue „Ansicht → Lupe“ (`builtin.library.loupe_open`).
    CMD_LIBRARY_LOUPE_OPEN = "Lupe";
    CMD_LOUPE_PREV = "Lupe: vorheriges Bild";
    CMD_LOUPE_NEXT = "Lupe: nächstes Bild";
    CMD_LOUPE_CLOSE = "Lupe schließen";
    CMD_LIBRARY_AUTO_ADVANCE = "Nach Bewertung automatisch weiter";

    // ----- N7 Lupe: 1:1-Zoom (Task 6) -----
    /// Beschriftung von `loupe-zoom-toggle`.
    LOUPE_ZOOM = "1:1";
    /// Titel von `loupe-zoom-toggle` und Name des Befehls.
    LOUPE_ZOOM_TITLE = "Zoom 1:1 (Z)";
    /// `loupe-zoom-toggle` aus: kein Bild sichtbar.
    LOUPE_ZOOM_NONE = "Keine Vorschau zum Zoomen";
    /// `loupe-zoom-loading`: Zoom vor `Full`.
    LOUPE_ZOOM_LOADING = "Original wird dekodiert …";
    /// `loupe-zoom-hint`: Kachel steht (Desktop zeigt die Entwicklung).
    LOUPE_ZOOM_EDITED = "1:1 – mit Bearbeitung";
    /// `loupe-zoom-hint`: Decode fehlgeschlagen bzw. Laufwerk offline.
    LOUPE_ZOOM_NO_ORIGINAL = "Original nicht verfügbar – 1:1 der Vorschau";
    /// `loupe-zoom-hint`: Datei fehlt.
    LOUPE_ZOOM_MISSING = "Datei fehlt – 1:1 der Vorschau";
    /// `loupe-zoom-hint`: auch die Kachel ohne Erweiterung passt nicht.
    LOUPE_ZOOM_OOM = "Zu wenig Grafikspeicher für 1:1 – Vorschau vergrößert";

    // ----- N7 Vergleich (Task 7, `CompareView.tsx`, `Library.tsx`) -----
    /// Knopf `compare-open` und Name des Befehls `builtin.library.compare_open`.
    COMPARE_OPEN = "Vergleichen";
    /// Titel von `compare-open` mit Paar.
    COMPARE_OPEN_TITLE = "Die zwei ausgewählten Bilder vergleichen (C)";
    /// Titel von `compare-open` ohne Paar (aus).
    COMPARE_OPEN_NEED_PAIR = "Genau zwei Bilder auswählen";
    /// Ansage, wenn der Befehl ohne Paar kommt (Taste C).
    COMPARE_NEED_TWO = "Zum Vergleichen genau zwei Bilder auswählen";
    /// `compare-title`.
    COMPARE_TITLE = "Vergleich";
    /// `compare-close` und Name des Befehls `builtin.compare.close`.
    COMPARE_CLOSE = "Vergleich schließen";
    /// Tooltip von `compare-close` (Web `title`).
    COMPARE_CLOSE_TOOLTIP = "Schließen (Esc)";
    // ----- N7 Schaerfe-Overlay (Task 7c, Spec „Schärfe-Overlay“) -----
    /// Name von `loupe-sharpness`/`compare-sharpness` und Radio-Eintrag
    /// `builtin.loupe.sharpness_set_off` je Zustand.
    SHARPNESS_OFF = "Schärfe: Aus";
    /// Dto. Kanten; auch die Ansage beim Einschalten.
    SHARPNESS_EDGES = "Schärfe: Kanten";
    /// Dto. Heatmap; auch die Ansage.
    SHARPNESS_HEATMAP = "Schärfe: Heatmap";
    /// Titel der Knoepfe und Name von `builtin.loupe.sharpness_cycle`.
    SHARPNESS_TOGGLE_TITLE = "Schärfe-Anzeige umschalten (S)";
    /// Untermenue „Ansicht → Schärfe-Anzeige“.
    SHARPNESS_MENU = "Schärfe-Anzeige";
    /// `loupe-sharpness-status`: Messung auf `Full` steht noch aus.
    SHARPNESS_MEASURING = "Schärfe wird gemessen …";
    /// `loupe-sharpness-status`: Original nicht dekodierbar bzw. Datei fehlt.
    SHARPNESS_UNAVAILABLE = "Schärfe nicht messbar – Original nicht verfügbar";
    /// `loupe-sharpness-status`: sigma-Schaetzung gescheitert (N7 Task 8).
    SHARPNESS_NOISE_FAILED = "Schärfe nicht messbar – Rauschschätzung fehlgeschlagen";
    /// `loupe-sharpness-status`: Messung (GPU) gescheitert (N7 Task 8).
    SHARPNESS_MEASURE_FAILED = "Schärfe nicht messbar – Messung fehlgeschlagen";
    /// Legende der Heatmap: linkes und rechtes Ende, graues Feld.
    SHARPNESS_LEGEND_LOW = "unscharf";
    SHARPNESS_LEGEND_HIGH = "scharf";
    SHARPNESS_LEGEND_NONE = "keine Struktur";
    /// Ansage beim Ausschalten.
    SHARPNESS_ANNOUNCE_OFF = "Schärfe aus";
    /// Slot „Weitere Aktionen“ in Auswahlleiste und Kachel-Kontextmenü
    /// (Plugin-Bibliotheksaktionen, leer bis N11).
    MORE_ACTIONS = "Weitere Aktionen";

    // ----- N7 Presets im Editor (Task 12, Spec „Presets im Editor (Dialog)“) -----
    /// Menue „Presets“.
    MENU_PRESETS = "Presets";
    /// Titel von `builtin.presets.open` (Menue „Presets → Presets verwalten …“).
    CMD_PRESETS_OPEN = "Presets verwalten …";
    /// Knopf `editor-presets` und Dialogtitel.
    PRESETS_TITLE = "Presets";
    /// Tooltip von `editor-presets` (`EditorToolbar.tsx`).
    PRESETS_TOOLTIP = "Presets verwalten (P)";
    /// Name von `preset-close`.
    PRESET_CLOSE = "Schließen";
    PRESET_LOADING = "Lädt …";
    PRESET_EMPTY = "Keine Presets gespeichert.";
    PRESET_NOT_EDITABLE = "Anwenden und Speichern geht erst, wenn das Bild bearbeitbar ist.";
    /// „1 Maske“ bzw. „N Masken“ (Zahl davor).
    PRESET_ONE_MASK = "1 Maske";
    PRESET_MASKS_SUFFIX = " Masken";
    PRESET_APPLY = "Anwenden";
    PRESET_EXPORT = "YAML";
    PRESET_DELETE = "Löschen";
    PRESET_DELETE_ASK = "Endgültig löschen?";
    /// Name von `preset-delete-<id>`: „„X“ löschen“.
    PRESET_DELETE_NAME_SUFFIX = "“ löschen";
    /// Name von `preset-delete-confirm-<id>`: „„X“ endgültig löschen“.
    PRESET_DELETE_CONFIRM_SUFFIX = "“ endgültig löschen";
    /// Titel des Anwenden-Panels: „„X“ anwenden“.
    PRESET_APPLY_TITLE_SUFFIX = "“ anwenden";
    /// Ueberschreiben: „„X“ überschreiben“.
    PRESET_UPDATE_SUFFIX = "“ überschreiben";
    /// Oeffnendes Anfuehrungszeichen der Namen oben.
    PRESET_QUOTE_OPEN = "„";
    /// Zusatz der bildspezifischen Gruppen (crop, lens).
    STEP_IMAGE_SPECIFIC = "(bildspezifisch)";
    PRESET_CANCEL = "Abbrechen";
    PRESET_SAVE = "Speichern";
    /// Platzhalter und Name von `preset-save-name`.
    PRESET_SAVE_NAME = "Name für neues Preset";
    /// Knopf `preset-import-input`.
    PRESET_IMPORT = "YAML importieren …";
    PRESET_DAMAGED = "Preset beschädigt – nur Löschen und YAML-Export möglich";
    PRESET_NEWER = "Preset stammt aus einer neueren Lumen-Version";
    /// Ansage nach dem Anwenden: „Preset „X“ angewendet“.
    PRESET_APPLIED_PREFIX = "Preset „";
    PRESET_APPLIED_SUFFIX = "“ angewendet";

    // ----- N7 YAML-Profile (Task 13, Spec „YAML“) -----
    /// Menue „Presets → Profil importieren …“ (`builtin.presets.import_yaml`).
    CMD_PRESETS_IMPORT_YAML = "Profil importieren …";
    /// Menue „Presets → Als YAML exportieren …“ (`builtin.presets.export_yaml`).
    CMD_PRESETS_EXPORT_YAML = "Als YAML exportieren …";
    /// Titel der Dateidialoge.
    DIALOG_PROFILE_IMPORT_TITLE = "Profil importieren";
    DIALOG_PROFILE_EXPORT_TITLE = "Profil exportieren";
    /// Dateifilter der YAML-Dialoge.
    DIALOG_FILTER_PROFILE = "YAML-Profil (*.yaml;*.yml)";
    /// Groesse > 262 144 Byte (Web-Text, vor dem Lesen).
    PROFILE_TOO_LARGE = "Datei zu groß (max. 256 KB für ein Profil).";
    /// „Profil konnte nicht gespeichert werden: <Grund>“.
    PROFILE_WRITE_FAILED_PREFIX = "Profil konnte nicht gespeichert werden: ";
    /// „Profil konnte nicht gelesen werden: <Grund>“ (Datei weg, Ordner,
    /// keine Leserechte).
    PROFILE_READ_FAILED_PREFIX = "Profil konnte nicht gelesen werden: ";
    /// Gruende fuer die beiden Texte oben.
    IO_REASON_NOT_FOUND = "Datei oder Ordner nicht gefunden.";
    IO_REASON_NOT_A_FILE = "Keine reguläre Datei.";
    IO_REASON_NO_PERMISSION = "Keine Berechtigung.";
    IO_REASON_READ_ONLY = "Datenträger ist schreibgeschützt.";
    IO_REASON_DISK_FULL = "Kein Platz auf dem Datenträger.";
    IO_REASON_OTHER = "Ein-/Ausgabefehler.";
    /// Ziel auf einer erkannten Speicherkarte (A47).
    IO_REASON_ON_CARD = "Ziel liegt auf der Speicherkarte.";
    /// Ansage nach dem Import: „Preset „X“ importiert“.
    PRESET_IMPORTED_PREFIX = "Preset „";
    PRESET_IMPORTED_SUFFIX = "“ importiert";

    // ----- N7 Smart-Suggestion (Task 12, `EditorBanners.tsx:51-75`) -----
    /// „Sieht aus wie <Genre> — Preset anwenden?“
    SUGGESTION_PREFIX = "Sieht aus wie ";
    SUGGESTION_SUFFIX = " — Preset anwenden?";
    SUGGESTION_APPLY = "Anwenden";
    SUGGESTION_DISMISS = "Vorschlag ausblenden";
    /// „Vorgeschlagenes Preset „<Genre>" nicht gefunden — …“ (Web-Text mit
    /// geradem Schlusszeichen, `Editor.tsx:940`).
    SUGGESTION_MISSING_PREFIX = "Vorgeschlagenes Preset „";
    SUGGESTION_MISSING_SUFFIX = "\" nicht gefunden — vermutlich umbenannt oder gelöscht.";
    /// Genre-Namen (= Namen der Default-Presets, `genreLabel`).
    GENRE_PORTRAIT = "Portrait";
    GENRE_LANDSCAPE = "Landschaft";
    GENRE_CITY = "Stadt";
    GENRE_NATURE = "Natur";
    GENRE_ANIMALS = "Tiere";
    GENRE_SPORT = "Sport";

    // ----- N7 Batch-Apply (Task 14, Spec „Batch-Apply“, `BatchApplyModal.tsx`) -----
    /// Knopf `batch-apply-open`: „Preset anwenden (n)“.
    BATCH_APPLY_OPEN_PREFIX = "Preset anwenden (";
    BATCH_APPLY_OPEN_SUFFIX = ")";
    /// Menue „Bibliothek → Preset auf Auswahl anwenden …“.
    CMD_PRESETS_BATCH_APPLY = "Preset auf Auswahl anwenden …";
    /// Menue „Bearbeiten → Preset-Anwendung rückgängig“.
    CMD_PRESETS_BATCH_UNDO = "Preset-Anwendung rückgängig";
    /// Titel des Menueeintrags: „„<Preset>“ auf N Bilder rückgängig machen“.
    BATCH_UNDO_TITLE_MIDDLE = "“ auf ";
    BATCH_UNDO_TITLE_SUFFIX_ONE = " Bild rückgängig machen";
    BATCH_UNDO_TITLE_SUFFIX = " Bilder rückgängig machen";
    /// Dialogtitel.
    BATCH_TITLE_ONE = "Preset auf 1 Bild anwenden";
    BATCH_TITLE_PREFIX = "Preset auf ";
    BATCH_TITLE_SUFFIX = " Bilder anwenden";
    /// Erster Eintrag von `batch-preset-select`.
    BATCH_PRESET_PLACEHOLDER = "Preset wählen …";
    /// Name von `batch-preset-select`.
    BATCH_PRESET_LABEL = "Preset";
    BATCH_APPLY_CONFIRM = "Anwenden";
    BATCH_CANCEL = "Abbrechen";
    /// Fortschritt (`batch-progress`, ab 300 ms).
    BATCH_PROGRESS = "Wird angewendet …";
    /// Toast und Ansage: „N von N angewendet“.
    BATCH_APPLIED_MIDDLE = " von ";
    BATCH_APPLIED_SUFFIX = " angewendet";
    /// Knopf `batch-toast-undo`.
    BATCH_TOAST_UNDO = "Rückgängig";
    /// „Preset-Anwendung rückgängig gemacht (N Bilder)“.
    BATCH_UNDONE_PREFIX = "Preset-Anwendung rückgängig gemacht (";
    BATCH_UNDONE_SUFFIX_ONE = " Bild)";
    BATCH_UNDONE_SUFFIX = " Bilder)";
    /// Banner nach Neuladen des Katalogstands (Konflikt, Spec
    /// „Editor-Sitzung und Revision“).
    EDIT_RELOADED_CONFLICT = "Bearbeitung wurde in der Bibliothek geändert – neu geladen (Rückgängig stellt deine Version wieder her).";
    /// Undo-Schritt bzw. Ansage beim Neuladen nach einem Batch.
    HISTORY_PRESET_FROM_LIBRARY = "Preset aus der Bibliothek";
    /// Katalog-Schreibfehler beim Speichern einer Bearbeitung (`EditFailed`,
    /// Spec „Fehlerbehandlung“: Katalog gesperrt / Schreibfehler).
    EDIT_CATALOG_WRITE_FAILED = "Katalog ist gerade nicht beschreibbar – bitte erneut versuchen.";

    // ----- N9 Task 12: Marketplace-Bereich -----
    /// Reiter und Menue „Ansicht → Marketplace“.
    VIEW_TAB_MARKETPLACE = "Marketplace";
    CMD_VIEW_MARKETPLACE = "Zum Marketplace";
    MARKETPLACE_UNREACHABLE = "Marketplace nicht erreichbar.";
    MARKETPLACE_RETRY = "Erneut versuchen";
    MARKETPLACE_ALREADY_PRESENT = "Schon in deinen Presets.";
    MARKETPLACE_TOO_OLD = "Bitte Lumen aktualisieren.";
    MARKETPLACE_NEWER = "Mit einer neueren Lumen-Version erstellt.";
    MARKETPLACE_LOADING = "Wird geladen …";
    MARKETPLACE_EMPTY = "Keine Presets gefunden.";
    MARKETPLACE_GRID_LABEL = "Presets im Marketplace";
    MARKETPLACE_SORT_NEW = "Neu";
    MARKETPLACE_SORT_POPULAR = "Beliebt";
    MARKETPLACE_GENRE_LABEL = "Genre";
    MARKETPLACE_GENRE_ALL = "Alle Genres";
    MARKETPLACE_MORE = "Mehr laden";
    MARKETPLACE_LOADING_MORE = "Lädt …";
    MARKETPLACE_DOWNLOAD = "Herunterladen";
    MARKETPLACE_DOWNLOADING = "Wird heruntergeladen …";
    /// Ohne Katalog kein Herunterladen (Tooltip).
    MARKETPLACE_DOWNLOAD_NO_CATALOG = "Herunterladen braucht die Bibliothek.";
    MARKETPLACE_DETAIL_CLOSE = "Schließen";
    MARKETPLACE_NOTICE_CLOSE = "Meldung schließen";
    /// „„<Name>“ ist jetzt in deinen Presets.“
    MARKETPLACE_ADDED_PREFIX = "„";
    MARKETPLACE_ADDED_SUFFIX = "“ ist jetzt in deinen Presets.";
    MARKETPLACE_ADD_FAILED = "Preset konnte nicht angelegt werden.";
    /// „von <Anzeigename>“
    MARKETPLACE_AUTHOR_PREFIX = "von ";
    MARKETPLACE_PUBLISHED_PREFIX = "Veröffentlicht am ";
    MARKETPLACE_DOWNLOADS_PREFIX = "Downloads: ";
    MARKETPLACE_GROUPS_PREFIX = "Setzt: ";
    MARKETPLACE_NO_PREVIEW = "Keine Vorschau";

    // ----- N9 Task 13: Konto, eigene Presets, Melden -----
    CMD_ACCOUNT_LOGIN = "Anmelden";
    CMD_ACCOUNT_LOGOUT = "Abmelden";
    ACCOUNT_LOGIN = "Anmelden";
    ACCOUNT_LOGOUT = "Abmelden";
    /// Konto-Leiste ohne Handle (nie E-Mail).
    ACCOUNT_LOGGED_IN = "Angemeldet";
    /// Kein Schluesselbund: Token nur im Speicher (M7.1).
    ACCOUNT_NOT_PERSISTENT = "Anmeldung wird nicht gespeichert.";
    ACCOUNT_LOGGING_IN = "Anmeldung im Browser …";
    ACCOUNT_LOGIN_CANCEL = "Anmeldung abbrechen";
    MY_PUBLISHED_TITLE = "Meine veröffentlichten Presets";
    MY_PUBLISHED_EMPTY = "Noch keine veröffentlichten Presets.";
    MY_PUBLISHED_LOADING = "Wird geladen …";
    /// Hinter dem Namen eines automatisch versteckten Presets.
    MY_PUBLISHED_HIDDEN = " (versteckt)";
    MY_PUBLISHED_WITHDRAW = "Zurückziehen";
    /// Zweiter Schritt: `withdrawn` ist endgueltig.
    MY_PUBLISHED_WITHDRAW_CONFIRM = "Endgültig zurückziehen";
    MY_PUBLISHED_WITHDRAWING = "Wird zurückgezogen …";
    MY_PUBLISHED_WITHDRAWN = "Zurückgezogen.";
    MARKETPLACE_REPORT = "Melden";
    MARKETPLACE_REPORT_REASON = "Grund der Meldung";
    MARKETPLACE_REPORT_CHOOSE = "Grund wählen …";
    MARKETPLACE_REPORT_SEND = "Meldung senden";
    MARKETPLACE_REPORT_SENDING = "Wird gesendet …";
    MARKETPLACE_REPORT_CANCEL = "Melden abbrechen";
    REPORT_SENT = "Meldung gesendet. Danke.";
    /// Feste Gruende (Ruling R7: der Text geht als `reason` an den Server).
    REPORT_REASON_SPAM = "Spam oder Werbung";
    REPORT_REASON_COPY = "Kopie eines fremden Presets";
    REPORT_REASON_PREVIEW = "Unangemessenes Vorschaubild";
    REPORT_REASON_MISLEADING = "Irreführender Name oder Beschreibung";
    REPORT_REASON_OTHER = "Anderer Grund";
    GENRE_BLACKANDWHITE = "Schwarzweiß";
    GENRE_OTHER = "Sonstiges";

    // N9 Task 14: Veroeffentlichen aus dem Preset-Dialog.
    PRESET_PUBLISH_OPEN = "Im Marketplace veröffentlichen…";
    PRESET_PUBLISH_TITLE_SUFFIX = "“ veröffentlichen";
    PRESET_PUBLISH_NAME = "Name des Presets";
    PRESET_PUBLISH_GENRE = "Genre";
    PRESET_PUBLISH_GENRE_CHOOSE = "Genre wählen …";
    PRESET_PUBLISH_DESCRIPTION = "Beschreibung (mindestens 10 Zeichen)";
    PRESET_PUBLISH_HANDLE = "Name im Marketplace";
    PRESET_PUBLISH_HANDLE_RULE = "3–40 Zeichen: Kleinbuchstaben a–z, Ziffern 0–9 und Bindestrich.";
    PRESET_PUBLISH_CONSENT =
        "Das Vorschaubild wird öffentlich. Achte darauf, wer darauf zu sehen ist.";
    PRESET_PUBLISH_NO_IMAGE = "Wähle ein Bild für die Vorschau.";
    PRESET_PUBLISH_LOGIN = "Zum Veröffentlichen bitte anmelden.";
    PRESET_PUBLISH_SEND = "Veröffentlichen";
    PRESET_PUBLISH_SENDING = "Wird veröffentlicht …";
    PRESET_PUBLISH_CANCEL = "Abbrechen";
    PRESET_PUBLISH_TOO_BIG = "Vorschaubild zu groß.";
    PRESET_PUBLISH_LOCKED =
        "Das Preset wird gerade veröffentlicht und lässt sich nicht mehr abbrechen.";
    PRESET_PUBLISH_FAILED = "Veröffentlichen ging nicht. Bitte erneut versuchen.";
    PRESET_PUBLISH_FULL_FAILED =
        "Das Bild für die Vorschau ließ sich nicht laden. Wähle ein anderes Bild.";
    PRESET_PUBLISHED_AT_PREFIX = "Veröffentlicht am ";
    PRESET_PUBLISHED_DONE = "Im Marketplace veröffentlicht.";
    PRESET_DELETE_PUBLIC_WARNING =
        "Die veröffentlichte Fassung bleibt im Marketplace. Zum Entfernen dort zurückziehen.";
    PRESET_SELECT = "Auswählen";
    MARKETPLACE_SHOW_IN_PRESETS = "In Presets anzeigen";

    // ----- N11 Schaerfe pruefen (Task 10) -----
    /// Menue „Bibliothek → Schärfe prüfen“ (`builtin.library.sharpness_check`).
    CMD_LIBRARY_SHARPNESS_CHECK = "Schärfe prüfen";
    /// Rueckfrage: Titel, „480“ + „ Bilder“ bzw. „1 Bild“, „, “, Dauer.
    SHARP_CONFIRM_TITLE = "Schärfe prüfen";
    SHARP_ONE_IMAGE = "1 Bild";
    SHARP_IMAGES_SUFFIX = " Bilder";
    SHARP_CONFIRM_SEP = ", ";
    SHARP_CONFIRM_UNDER_MINUTE = "unter einer Minute";
    SHARP_CONFIRM_ONE_MINUTE = "etwa eine Minute";
    /// „etwa “ + „16“ + „ Minuten“.
    SHARP_CONFIRM_MINUTES_PREFIX = "etwa ";
    SHARP_CONFIRM_MINUTES_SUFFIX = " Minuten";
    /// Ab 120 Minuten: „etwa “ + „4“ + „ Stunden“ (gerundet).
    SHARP_CONFIRM_HOURS_SUFFIX = " Stunden";
    SHARP_CONFIRM_HINT =
        "Lumen prüft die Bilder im Hintergrund. Bewertungen und Markierungen bleiben unverändert.";
    SHARP_CONFIRM_START = "Starten";
    SHARP_CONFIRM_CANCEL = "Abbrechen";
    /// Ansagen nach der Kandidaten-Abfrage.
    SHARP_ALL_VALID = "Alle Bilder sind schon geprüft.";
    SHARP_FAILED = "Die Schärfe-Prüfung konnte nicht starten.";
    /// Jobleiste: „Schärfe “ + „12/480“ (+ „ · pausiert“).
    SHARP_JOB_PREFIX = "Schärfe ";
    SHARP_PAUSED = " · pausiert";
    /// Abschluss: „Schärfe geprüft: “ + „480 Bilder“ + „.“; abgebrochen
    /// „Schärfe-Prüfung abgebrochen: “ + „12“ + „ von “ + „480“ + „ geprüft.“;
    /// dahinter ggf. „ 1 Bild ließ sich nicht prüfen.“ bzw. „ “ + „3“ +
    /// „ Bilder ließen sich nicht prüfen.“
    SHARP_DONE_PREFIX = "Schärfe geprüft: ";
    SHARP_DONE_END = ".";
    SHARP_DONE_CANCELLED_PREFIX = "Schärfe-Prüfung abgebrochen: ";
    SHARP_DONE_CANCELLED_MID = " von ";
    SHARP_DONE_CANCELLED_SUFFIX = " geprüft.";
    SHARP_DONE_FAILED_ONE = " 1 Bild ließ sich nicht prüfen.";
    SHARP_DONE_FAILED_PREFIX = " ";
    SHARP_DONE_FAILED_SUFFIX = " Bilder ließen sich nicht prüfen.";
    /// Beenden: „Schärfe-Prüfung läuft (“ + „12“ + „ / “ + „480“ +
    /// „). Beenden bricht sie ab.“
    SHARP_QUIT_PREFIX = "Schärfe-Prüfung läuft (";
    SHARP_QUIT_SEP = " / ";
    SHARP_QUIT_SUFFIX = "). Beenden bricht sie ab.";

    // ----- N11 Schaerfe-Rahmen und Filter (Task 11) -----
    /// Name des Symbols an Kachel/Zeile und Teil der Kachel-Beschreibung.
    SHARPNESS_SHARP = "scharf";
    SHARPNESS_UNSHARP = "unscharf";
    /// Filter „Schärfe: alle / scharf / unscharf / ungeprüft“.
    FILTER_SHARPNESS_CAPTION = "Schärfe";
    FILTER_SHARPNESS_ALL = "alle";
    FILTER_SHARPNESS_UNCHECKED = "ungeprüft";
}
