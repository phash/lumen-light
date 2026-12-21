//! Stabile Test-IDs (Spec „Barrierefreiheit“, Manuel R6): exakt die Namen der
//! Web-`data-testid`, gesetzt als AccessKit `author_id` (`a11y::set_test_id`).
//! IDs ohne Web-Gegenstueck haben neue Namen im selben Stil.

use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};
use lumen_core::editor::EditorState;
use lumen_core::mask::{LocalAdjKey, MaskKind};
use lumen_core::transform::CropHandle;

/// Legt die statischen IDs an und sammelt sie in `all_static()`.
macro_rules! test_ids {
    ($($(#[$m:meta])* $name:ident = $value:literal;)*) => {
        $($(#[$m])* pub const $name: &str = $value;)*

        /// Alle statischen IDs (ohne die erzeugten je Regler/Kanal/Punkt).
        pub fn all_static() -> &'static [&'static str] {
            &[$($name),*]
        }
    };
}

test_ids! {
    /// Viewport (`Canvas.tsx:444`).
    EDITOR_CANVAS = "editor-canvas";

    // Werkzeugleiste (`EditorToolbar.tsx:98-238`).
    EDITOR_BYPASS = "editor-bypass";
    EDITOR_AUTO_TONE = "editor-auto-tone";
    EDITOR_AUTO_WB = "editor-auto-wb";
    EDITOR_COMPARE_TOGGLE = "editor-compare-toggle";
    EDITOR_WB_PICKER = "editor-wb-picker";
    EDITOR_RESET_VIEW = "editor-reset-view";
    /// N7 Task 15 (Desktop-ID): Abzeichen „Vorschau“ neben der Zoom-Anzeige.
    EDITOR_ZOOM_PREVIEW = "editor-zoom-preview";
    /// N7 Task 15 (Desktop-ID): Knopf „In der Lupe 1:1 prüfen“.
    EDITOR_LOUPE_1TO1 = "editor-loupe-1to1";
    EDITOR_UNDO = "editor-undo";
    EDITOR_REDO = "editor-redo";
    EDITOR_HELP = "editor-help";
    /// N7 Task 12: Preset-Dialog (`EditorToolbar.tsx`, nach der Hilfe).
    EDITOR_PRESETS = "editor-presets";
    // N4 (`EditorToolbar.tsx:121`, `:218-228`).
    EDITOR_CROP_TOGGLE = "editor-crop-toggle";
    EDITOR_LINEAR_MASK_TOGGLE = "editor-linear-mask-toggle";
    EDITOR_RADIAL_MASK_TOGGLE = "editor-radial-mask-toggle";

    // Sektionskoepfe (`EditorSidebar.tsx:227`, `:323`, `:336`).
    SECTION_LIGHT_TOGGLE = "editor-section-licht-toggle";
    SECTION_COLOR_TOGGLE = "editor-section-farbe-toggle";
    SECTION_HSL_TOGGLE = "editor-section-hsl-toggle";
    SECTION_CURVE_TOGGLE = "editor-section-tone-curve-toggle";
    /// Detail (N5, Web-Muster `editor-section-${group.toLowerCase()}`).
    SECTION_DETAIL_TOGGLE = "editor-section-detail-toggle";

    // HSL (`HslPanel.tsx`).
    HSL_PANEL = "hsl-panel";
    HSL_RESET = "hsl-reset";

    // Tonkurve (`ToneCurvePanel.tsx`).
    TONE_CURVE_PANEL = "tone-curve-panel";
    /// Kurvenflaeche.
    TONE_CURVE_SVG = "tone-curve-svg";
    TONE_CURVE_ADD_POINT = "tone-curve-add-point";
    TONE_CURVE_RESET = "tone-curve-reset";

    // Seitenleiste.
    EDITOR_RESET_ALL = "editor-reset-all";
    PROCESS_VERSION_NOTICE = "process-version-notice";
    PROCESS_VERSION_UPGRADE = "process-version-upgrade";
    HISTOGRAM = "histogram";

    // Vergleich (`CompareSplitOverlay.tsx`).
    COMPARE_OVERLAY = "compare-overlay";
    COMPARE_BAR = "compare-bar";

    // Banner (`EditorBanners.tsx`) und Speicherstatus (`Editor.tsx:438`).
    EDITOR_ERROR = "editor-error";
    EDITOR_ERROR_DISMISS = "editor-error-dismiss";
    EDITOR_DECODING = "editor-decoding";
    EDITOR_CAMERA_INFO = "editor-camera-info";
    AUTOSAVE_STATUS = "autosave-status";

    // Ohne Web-Gegenstueck (Entscheidung des Builders).
    EDITOR_HE_NOTICE = "editor-he-notice";
    /// Ansage-Region (`Polite`) fuer Crop-Modus und Masken, im Stil von
    /// `library-announce` (`Library.tsx:374`).
    EDITOR_ANNOUNCE = "editor-announce";
    EDITOR_SIDECAR_NOTICE = "editor-sidecar-notice";
    /// Knopf „Trotzdem anwenden“ im Begleitdatei-Banner.
    SIDECAR_APPLY_ANYWAY = "editor-sidecar-apply-anyway";
    /// Knopf „Trotzdem behalten“.
    SIDECAR_KEEP_ANYWAY = "editor-sidecar-keep-anyway";
    /// Knopf „Verwerfen“.
    SIDECAR_DISCARD = "editor-sidecar-discard";
    /// Knopf „Fremde Version übernehmen“.
    SIDECAR_TAKE_FOREIGN = "editor-sidecar-take-foreign";
    EDITOR_RESTART_NOTICE = "editor-restart-notice";
    EDITOR_SOFTWARE_NOTICE = "editor-software-notice";
    /// Desktop: `settings.toml` nicht lesbar (Review r2 APPEDITOR-3).
    EDITOR_SETTINGS_NOTICE = "editor-settings-notice";
    /// Knopf „Datei öffnen …“ im Leerzustand.
    EDITOR_OPEN_FILE = "editor-open-file";
    EDITOR_FOLDER_POSITION = "editor-folder-position";
    /// Hervorhebung des Viewports beim Ziehen von Dateien (Spec „Öffnen“).
    EDITOR_DROP_ZONE = "editor-drop-zone";
    MENU_FILE = "editor-menu-datei";
    MENU_EDIT = "editor-menu-bearbeiten";
    MENU_VIEW = "editor-menu-ansicht";
    /// N7 Task 12: Menue „Presets“.
    MENU_PRESETS = "editor-menu-presets";
    MENU_PLUGINS = "editor-menu-plugins";
    MENU_HELP = "editor-menu-hilfe";

    // Dialoge (`ShortcutCheatsheet.tsx:100`, `:109`; Schalter und „Über
    // Lumen“ ohne Web-Gegenstueck).
    /// Hilfe-Dialog „Tastenkürzel“.
    HELP_DIALOG = "shortcut-cheatsheet";
    /// Knopf „Schließen“ im Hilfe-Dialog.
    HELP_CLOSE = "shortcut-close";
    /// Schalter „Einzeltasten-Kürzel aktiv“.
    HELP_SINGLE_KEYS = "shortcut-single-keys";
    /// Abschnitte der Hilfe (N7, Desktop): Bibliothek, Vergleich, Editor.
    HELP_SECTION_LIBRARY = "shortcut-section-library";
    HELP_SECTION_COMPARE = "shortcut-section-compare";
    HELP_SECTION_EDITOR = "shortcut-section-editor";
    ABOUT_DIALOG = "about-dialog";
    /// Knopf „Schließen“ im Dialog „Über Lumen“.
    ABOUT_CLOSE = "about-close";
    /// Quellcode-Link im Dialog „Über Lumen“ (N10).
    ABOUT_SOURCE = "about-source";
    /// Einfuehrung beim ersten Start (N10).
    ONBOARDING_DIALOG = "onboarding-dialog";
    ONBOARDING_NEXT = "onboarding-next";
    ONBOARDING_BACK = "onboarding-back";
    ONBOARDING_SKIP = "onboarding-skip";
    ONBOARDING_FINISH = "onboarding-finish";
    ONBOARDING_ADD_FOLDER = "onboarding-add-folder";
    ONBOARDING_UPDATE_CHECK = "onboarding-update-check";
    ONBOARDING_CATALOG_PATH = "onboarding-catalog-path";
    /// Seite „Lumen-Ordner“ (N11, Desktop-neu): Pfad, „Anderen Ordner wählen …“,
    /// Ablehnung, Frage „Vorhandenen Lumen-Katalog verwenden?“.
    ONBOARDING_FOLDER_PATH = "onboarding-folder-path";
    ONBOARDING_FOLDER_CHOOSE = "onboarding-folder-choose";
    ONBOARDING_FOLDER_ERROR = "onboarding-folder-error";
    ONBOARDING_FOLDER_ADOPT = "onboarding-folder-adopt";
    /// Dialog „Bearbeitung von … konnte nicht gespeichert werden.“ beim Beenden.
    QUIT_DIALOG = "quit-dialog";
    /// Knopf „Trotzdem beenden“.
    QUIT_ANYWAY = "quit-anyway";
    /// Knopf „Abbrechen“.
    QUIT_CANCEL = "quit-cancel";

    // N4 Seitenleiste (`EditorSidebar.tsx:264-510`, `LocalMaskPanel.tsx`).
    /// Geometrie-Sektion (`CollapsibleSection`).
    GEOMETRY_SECTION = "geometry-section";
    GEOMETRY_SECTION_TOGGLE = "geometry-section-toggle";
    ASPECT_SELECT = "aspect-select";
    STRAIGHTEN_SLIDER = "straighten-slider";
    AUTO_STRAIGHTEN = "auto-straighten";
    EDITOR_RESET_GEOMETRY = "editor-reset-geometry";
    /// Objektiv-Sektion.
    LENS_SECTION = "lens-section";
    LENS_SECTION_TOGGLE = "lens-section-toggle";
    LENS_PROFILE_STATUS = "lens-profile-status";
    LENS_DISTORTION_SLIDER = "lens-distortion-slider";
    LENS_VIGNETTE_SLIDER = "lens-vignette-slider";
    LENS_TCA_R_SLIDER = "lens-tca-r-slider";
    LENS_TCA_B_SLIDER = "lens-tca-b-slider";
    /// Maskenliste und Lokal-Panel.
    MASK_LIST = "mask-list";
    LOCAL_MASK_SECTION = "local-mask-section";
    RADIAL_MASK_SECTION = "radial-mask-section";
    EDITOR_RESET_MASK = "editor-reset-mask";
    EDITOR_RESET_RADIAL = "editor-reset-radial";

    // Crop-Overlay (`CropOverlay.tsx`, N4 Task 15).
    CROP_OVERLAY = "crop-overlay";
    /// Verschiebeflaeche des Zuschnitts.
    CROP_MOVE = "crop-move";

    // Masken-Overlays (`LinearMaskOverlay.tsx`, `RadialMaskOverlay.tsx`,
    // N4 Task 16).
    LINEAR_MASK_OVERLAY = "linear-mask-overlay";
    LINEAR_MASK_HANDLE_P1 = "linear-mask-handle-p1";
    LINEAR_MASK_HANDLE_P2 = "linear-mask-handle-p2";
    RADIAL_MASK_OVERLAY = "radial-mask-overlay";
    RADIAL_MASK_HANDLE_CENTER = "radial-mask-handle-center";
    RADIAL_MASK_HANDLE_RX = "radial-mask-handle-rx";
    RADIAL_MASK_HANDLE_RY = "radial-mask-handle-ry";

    // Hauptansicht (N6, Desktop-neu, Spec „Barrierefreiheit und Test-IDs“).
    VIEW_LIBRARY = "view-library";
    VIEW_EDITOR = "view-editor";
    // Bibliothek (`pages/Library.tsx`).
    LIBRARY_HEADING = "library-heading";
    LIBRARY_LOADING = "library-loading";
    // Raster und Liste (`LibraryGrid.tsx`, `LibraryList.tsx`, Task 14).
    IMAGE_GRID = "image-grid";
    IMAGE_LIST = "image-list";
    /// Live-Region der Bibliothek (`Library.tsx:374`).
    LIBRARY_ANNOUNCE = "library-announce";
    /// Fehler (Rolle Alert, `Library.tsx`).
    LIBRARY_ERROR = "library-error";
    // Katalog-Seiten (N6, Desktop-neu; `catalog-foreign`,
    // `catalog-migration-failed`, `catalog-open-failed`, `catalog-quit`,
    // `catalog-restore-backup`, `catalog-recreate` ergaenzt Task 12).
    CATALOG_LOCKED = "catalog-locked";
    CATALOG_QUIT = "catalog-quit";
    CATALOG_NEWER = "catalog-newer";
    CATALOG_FOREIGN = "catalog-foreign";
    CATALOG_MIGRATION_FAILED = "catalog-migration-failed";
    CATALOG_OPEN_FAILED = "catalog-open-failed";
    CATALOG_CORRUPT = "catalog-corrupt";
    CATALOG_RESTORE_BACKUP = "catalog-restore-backup";
    CATALOG_RECREATE = "catalog-recreate";
    // Lumen-Ordner nicht erreichbar (N11, Desktop-neu).
    CATALOG_MISSING = "catalog-missing";
    CATALOG_MISSING_RETRY = "catalog-missing-retry";
    CATALOG_MISSING_CHOOSE = "catalog-missing-choose";
    /// Rueckfrage „Neuen, leeren Katalog anlegen?“ (N11): Anlegen, Abbrechen.
    CATALOG_NEW_CONFIRM = "catalog-new-confirm";
    CATALOG_NEW_CANCEL = "catalog-new-cancel";
    /// Platzhalter der Bibliothek, bis der Lumen-Ordner feststeht (N11).
    CATALOG_AWAIT_FOLDER = "catalog-await-folder";
    // Lumen-Ordner verschieben (N11 Task 5, Desktop-neu): Rueckfrage mit
    // Verschieben/Abbrechen, Fortschritt mit Abbrechen, Fehler und „bitte
    // warten“ mit Schliessen, Hinweis auf die alten Daten.
    MOVE_CONFIRM = "move-confirm";
    MOVE_CONFIRM_YES = "move-confirm-yes";
    MOVE_CONFIRM_NO = "move-confirm-no";
    MOVE_PROGRESS = "move-progress";
    MOVE_CANCEL = "move-cancel";
    MOVE_ERROR = "move-error";
    MOVE_BUSY = "move-busy";
    MOVE_CLOSE = "move-close";
    MOVE_OLD_DATA = "move-old-data";
    MOVE_OLD_DATA_DELETE = "move-old-data-delete";
    MOVE_OLD_DATA_CLOSE = "move-old-data-close";
    MENU_LIBRARY = "editor-menu-bibliothek";
    // Filterleiste (`FilterBar.tsx`, Web-IDs; `library-tile-size` Desktop-neu).
    LIBRARY_FILTER_BAR = "library-filter-bar";
    FILTER_MIN_RATING = "filter-min-rating";
    FILTER_LABEL_NONE = "filter-label-none";
    FILTER_FLAG = "filter-flag";
    /// N11: Filter „Schärfe“.
    FILTER_SHARPNESS = "filter-sharpness";
    FILTER_SORT = "filter-sort";
    FILTER_RESET = "filter-reset";
    LIBRARY_VIEW_GRID = "library-view-grid";
    LIBRARY_VIEW_LIST = "library-view-list";
    LIBRARY_TILE_SIZE = "library-tile-size";
    LIBRARY_SHORTCUTS_OPEN = "library-shortcuts-open";
    // Quellenleiste (Desktop-neu).
    LIBRARY_SOURCES = "library-sources";
    LIBRARY_SOURCES_TOGGLE = "library-sources-toggle";
    SOURCE_ALL = "source-all";
    SOURCE_LAST_IMPORT = "source-last-import";
    SOURCE_MISSING = "source-missing";
    IMPORT_FOLDER_OPEN = "import-folder-open";
    /// Nur der Quellenleisten-Knopf (Ruling 14; Banner: `card-detected-import`).
    CARD_IMPORT_OPEN = "card-import-open";
    // Stapelleiste (`Library.tsx`, Web-IDs).
    BATCH_META = "batch-meta";
    BATCH_CLEAR_SELECTION = "batch-clear-selection";
    /// Builder-ID: „Exportieren …“ in der Stapelleiste (N8).
    BATCH_EXPORT = "batch-export";
    // Zustaende (`library-*` Web, Rest Desktop-neu).
    LIBRARY_EMPTY = "library-empty";
    LIBRARY_EMPTY_ADD_FOLDER = "library-empty-add-folder";
    LIBRARY_EMPTY_CARD = "library-empty-card";
    LIBRARY_FILTER_EMPTY = "library-filter-empty";
    LIBRARY_FILTER_EMPTY_RESET = "library-filter-empty-reset";
    LIBRARY_SOURCE_EMPTY = "library-source-empty";
    LIBRARY_RETRY = "library-retry";
    IMPORT_HIDDEN_NOTICE = "import-hidden-notice";
    // Jobleiste und Import (Desktop-neu).
    JOB_BAR = "job-bar";
    IMPORT_RESULT = "import-result";
    /// „Schließen“ im Dialog `import-result` (Builder-ID).
    IMPORT_RESULT_CLOSE = "import-result-close";
    /// Hinweis „Dateien auf der Karte werden nur verknüpft …“ (A23, Builder-IDs).
    IMPORT_CARD_HINT = "import-card-hint";
    IMPORT_CARD_HINT_LINK = "import-card-hint-link";
    IMPORT_CARD_HINT_COPY = "import-card-hint-copy";
    /// Stapel-Entfernen „n Bilder aus dem Katalog entfernen?“ (Builder-IDs).
    REMOVE_SELECTED_DIALOG = "remove-selected-dialog";
    REMOVE_SELECTED_CONFIRM = "remove-selected-confirm";
    REMOVE_SELECTED_CANCEL = "remove-selected-cancel";
    /// Menue-Haekchen „Bewertungen in XMP schreiben“ (N6 Task 19, O1 = b).
    SETTINGS_XMP_WRITE = "settings-xmp-write";
    // Bibliothek <-> Editor (N6 Task 16, Spec „Begleitdatei“ / A22).
    /// Banner „Dieses Bild ist nicht im Katalog.“ (lose Datei).
    CATALOG_ADD_FOLDER_BANNER = "catalog-add-folder-banner";
    /// Knopf „Ordner in den Katalog aufnehmen“ darin.
    CATALOG_ADD_FOLDER = "catalog-add-folder";
    /// Hinweis in der Bibliothek „Das Laufwerk „T7“ ist nicht verbunden.“
    /// bzw. „Die Datei fehlt.“ (Builder-ID, Oeffnen im Editor ging nicht).
    LIBRARY_BANNER = "library-banner";
    /// Banner „Lumen kann nicht alle Ordner überwachen …“ (N6 Task 18,
    /// Spec-ID).
    WATCH_LIMIT = "watch-limit";
    // Kamera-Import (N6 Task 17, Builder-IDs).
    /// Banner „Speicherkarte „…“ erkannt.“ samt Knoepfen.
    CARD_DETECTED = "card-detected";
    CARD_DETECTED_IMPORT = "card-detected-import";
    CARD_DISMISS = "card-dismiss";
    /// Dialog „Von Karte importieren“.
    CARD_IMPORT_DIALOG = "card-import-dialog";
    CARD_HEADER = "card-header";
    CARD_TARGET = "card-target";
    CARD_TARGET_CHANGE = "card-target-change";
    CARD_GROUP_ALL = "card-group-all";
    CARD_SELECTION = "card-selection";
    CARD_SPACE_WARNING = "card-space-warning";
    /// Desktop-ID: Problem mit dem Ziel (liegt auf der Karte, A47, bzw.
    /// Ordner nicht anlegbar).
    CARD_TARGET_PROBLEM = "card-target-problem";
    CARD_SCAN_PROGRESS = "card-scan-progress";
    CARD_OTHER_FILES = "card-other-files";
    CARD_IMPORT_START = "card-import-start";
    CARD_IMPORT_CANCEL = "card-import-cancel";
    // Export (N8 Task 9): Web-IDs (`ExportDialog.tsx`) plus Spec-IDs.
    EXPORT_DIALOG = "export-dialog";
    EXPORT_FORMAT = "export-format";
    EXPORT_QUALITY = "export-quality";
    /// Lange Kante (Web: Breite).
    EXPORT_WIDTH = "export-width";
    EXPORT_CONFIRM = "export-confirm";
    EXPORT_CANCEL = "export-cancel";
    EXPORT_PRESET_WEB = "export-preset-web";
    EXPORT_PRESET_FULL = "export-preset-full";
    EXPORT_PRESET_TIFF = "export-preset-tiff";
    EXPORT_SIZE_ORIGINAL = "export-size-original";
    /// Builder-ID: Auswahl „Lange Kante“.
    EXPORT_SIZE_LONG_EDGE = "export-size-long-edge";
    EXPORT_META_CAMERA = "export-meta-camera";
    EXPORT_META_NONE = "export-meta-none";
    EXPORT_TARGET_BESIDE = "export-target-beside";
    EXPORT_TARGET_FIXED = "export-target-fixed";
    EXPORT_TARGET_FOLDER = "export-target-folder";
    /// Builder-ID: Knopf „…“ (Ordnerdialog).
    EXPORT_TARGET_PICK = "export-target-pick";
    EXPORT_TIFF_COMPRESSION = "export-tiff-compression";
    /// Builder-IDs: Hinweise im Dialog.
    EXPORT_OFFLINE = "export-offline";
    EXPORT_CARD_TARGET = "export-card-target";
    /// Builder-IDs: Ende-Meldung in der Jobleiste.
    EXPORT_DONE = "export-done";
    EXPORT_DONE_CLOSE = "export-done-close";
    EXPORT_OPEN_FOLDER = "export-open-folder";
    /// Liste Datei + Grund (Spec-ID) und ihr „Schließen“.
    EXPORT_ERRORS = "export-errors";
    EXPORT_ERRORS_CLOSE = "export-errors-close";
    /// Builder-IDs: Rueckfrage beim Beenden mit laufendem Export.
    EXPORT_QUIT_DIALOG = "export-quit-dialog";
    EXPORT_QUIT_ANYWAY = "export-quit-anyway";
    EXPORT_QUIT_CANCEL = "export-quit-cancel";

    // N11 Schaerfe pruefen (Task 10, Desktop-neu): Rueckfrage, Jobleiste,
    // Abschluss-Hinweis.
    SHARP_CONFIRM = "sharp-confirm";
    SHARP_CONFIRM_START = "sharp-confirm-start";
    SHARP_CONFIRM_CANCEL = "sharp-confirm-cancel";
    SHARP_JOB = "sharp-job";
    SHARP_JOB_CANCEL = "sharp-job-cancel";
    SHARP_DONE = "sharp-done";
    SHARP_DONE_CLOSE = "sharp-done-close";

    // N7 Lupe (`Loupe.tsx`).
    LOUPE = "loupe";
    LOUPE_DIALOG = "loupe-dialog";
    LOUPE_TITLE = "loupe-title";
    LOUPE_STALE = "loupe-stale";
    LOUPE_POSITION = "loupe-position";
    LOUPE_CLOSE = "loupe-close";
    LOUPE_PREV = "loupe-prev";
    LOUPE_NEXT = "loupe-next";
    LOUPE_IMAGE = "loupe-image";
    LOUPE_PLACEHOLDER = "loupe-placeholder";
    LOUPE_EDIT = "loupe-edit";
    LOUPE_AUTO_ADVANCE = "loupe-auto-advance";
    /// Desktop-ID: Begleitdatei-Hinweis in der Kopfzeile.
    LOUPE_SIDECAR = "loupe-sidecar";
    /// N7 Task 6: 1:1-Zoom (Knopf, Flaeche, Bild, Hinweis, Status).
    LOUPE_ZOOM_TOGGLE = "loupe-zoom-toggle";
    LOUPE_ZOOM_VIEWPORT = "loupe-zoom-viewport";
    LOUPE_ZOOM_IMAGE = "loupe-zoom-image";
    LOUPE_ZOOM_HINT = "loupe-zoom-hint";
    LOUPE_ZOOM_LOADING = "loupe-zoom-loading";

    // N7 Vergleich (`CompareView.tsx`, `Library.tsx`).
    COMPARE = "compare";
    COMPARE_DIALOG = "compare-dialog";
    COMPARE_TITLE = "compare-title";
    COMPARE_CLOSE = "compare-close";
    /// Knopf „Vergleichen“ in der Auswahlleiste.
    COMPARE_OPEN = "compare-open";

    // N7 Task 7c: Schaerfe-Overlay (Knopf, Status, Legende).
    LOUPE_SHARPNESS = "loupe-sharpness";
    LOUPE_SHARPNESS_STATUS = "loupe-sharpness-status";
    LOUPE_SHARPNESS_LEGEND = "loupe-sharpness-legend";
    COMPARE_SHARPNESS = "compare-sharpness";
    COMPARE_SHARPNESS_LEGEND = "compare-sharpness-legend";

    // N7 Task 12: Preset-Dialog (`PresetDialog.tsx`), Schritt-Checkboxen
    // (`StepCheckboxes.tsx`), Smart-Suggestion (`EditorBanners.tsx:51-75`).
    PRESET_DIALOG = "preset-dialog";
    PRESET_DIALOG_TITLE = "preset-dialog-title";
    PRESET_CLOSE = "preset-close";
    PRESET_LOADING = "preset-loading";
    PRESET_LIST = "preset-list";
    PRESET_ERROR = "preset-error";
    PRESET_UPDATE = "preset-update";
    PRESET_IMPORT_INPUT = "preset-import-input";
    PRESET_SAVE_NAME = "preset-save-name";
    PRESET_SAVE_CONFIRM = "preset-save-confirm";
    APPLY_STEP_PANEL = "apply-step-panel";
    /// Titel des Anwenden-Panels (Web `id="apply-step-title"`).
    APPLY_STEP_TITLE = "apply-step-title";
    APPLY_CANCEL = "apply-cancel";
    APPLY_CONFIRM = "apply-confirm";
    STEP_CHECKBOXES = "step-checkboxes";
    PRESET_SUGGESTION = "preset-suggestion";
    PRESET_SUGGESTION_APPLY = "preset-suggestion-apply";
    PRESET_SUGGESTION_DISMISS = "preset-suggestion-dismiss";

    // N7 Task 14: Batch-Apply (`BatchApplyModal.tsx`, `Library.tsx`).
    BATCH_APPLY_OPEN = "batch-apply-open";
    BATCH_APPLY_MODAL = "batch-apply-modal";
    BATCH_PRESET_SELECT = "batch-preset-select";
    BATCH_APPLY_CONFIRM = "batch-apply-confirm";
    BATCH_ERROR = "batch-error";
    BATCH_TOAST = "batch-toast";
    /// Desktop-ID (ohne Web-Vorbild): „Abbrechen“ im Batch-Dialog.
    BATCH_CANCEL = "batch-cancel";
    /// Desktop-ID: Fortschritt ab 300 ms.
    BATCH_PROGRESS = "batch-progress";
    /// Desktop-ID: „Rückgängig“ im Toast.
    BATCH_TOAST_UNDO = "batch-toast-undo";
    /// Desktop-ID: Banner „Bearbeitung wurde in der Bibliothek geändert –
    /// neu geladen …“ (Konflikt, Spec „Editor-Sitzung und Revision“).
    EDITOR_CONFLICT_NOTICE = "editor-conflict-notice";
    /// N10 Task 5 (Desktop-ID): Hinweis auf eine neue Version bzw. Ergebnis
    /// der manuellen Pruefung.
    UPDATE_BANNER = "update-banner";
    /// N10 Task 5: Knopf „Zur Download-Seite“ im Update-Hinweis.
    UPDATE_BANNER_DOWNLOAD = "update-banner-download";

    // ----- N9 Task 12: Marketplace-Bereich (Desktop-IDs) -----
    /// Reiter „Marketplace“ neben Bibliothek und Editor.
    MARKETPLACE_OPEN = "marketplace-open";
    MARKETPLACE_GRID = "marketplace-grid";
    MARKETPLACE_DETAIL = "marketplace-detail";
    MARKETPLACE_DETAIL_CLOSE = "marketplace-detail-close";
    MARKETPLACE_DOWNLOAD = "marketplace-download";
    MARKETPLACE_SORT_NEW = "marketplace-sort-new";
    MARKETPLACE_SORT_POPULAR = "marketplace-sort-popular";
    MARKETPLACE_GENRE = "marketplace-genre";
    MARKETPLACE_MORE = "marketplace-more";
    /// „Marketplace nicht erreichbar.“ bzw. Server-Text.
    MARKETPLACE_ERROR = "marketplace-error";
    MARKETPLACE_RETRY = "marketplace-retry";
    /// „Bitte Lumen aktualisieren.“
    MARKETPLACE_TOO_OLD = "marketplace-too-old";
    /// Meldung nach dem Herunterladen („Schon in deinen Presets.“ …).
    MARKETPLACE_NOTICE = "marketplace-notice";
    /// „Meldung schließen“ neben `marketplace-notice`.
    MARKETPLACE_NOTICE_CLOSE = "marketplace-notice-close";
    /// „Mit einer neueren Lumen-Version erstellt.“ im Detail.
    MARKETPLACE_NEWER = "marketplace-newer";

    // ----- N9 Task 13: Konto, eigene Presets, Melden (Desktop-IDs) -----
    ACCOUNT_LOGIN = "account-login";
    /// Anmeldung im Browser laeuft: abbrechen.
    ACCOUNT_LOGIN_CANCEL = "account-login-cancel";
    ACCOUNT_LOGOUT = "account-logout";
    /// Handle bzw. „Angemeldet“ (nie E-Mail).
    ACCOUNT_NAME = "account-name";
    /// „Anmeldung wird nicht gespeichert.“
    ACCOUNT_NOT_PERSISTENT = "account-not-persistent";
    MY_PUBLISHED_LIST = "my-published-list";
    /// „Melden“ im Detail (nur angemeldet).
    MARKETPLACE_REPORT = "marketplace-report";
    MARKETPLACE_REPORT_REASON = "marketplace-report-reason";
    MARKETPLACE_REPORT_SEND = "marketplace-report-send";
    MARKETPLACE_REPORT_CANCEL = "marketplace-report-cancel";

    // ----- N9 Task 14: Veroeffentlichen aus dem Preset-Dialog -----
    /// „Im Marketplace veröffentlichen…“ fuer das ausgewaehlte Preset.
    PRESET_PUBLISH_OPEN = "preset-publish-open";
    PRESET_PUBLISH_GENRE = "preset-publish-genre";
    PRESET_PUBLISH_DESCRIPTION = "preset-publish-description";
    /// „Name im Marketplace“ (nur ohne Handle).
    PRESET_PUBLISH_HANDLE = "preset-publish-handle";
    /// Haken „Das Vorschaubild wird öffentlich …“.
    PRESET_PUBLISH_CONSENT = "preset-publish-consent";
    PRESET_PUBLISH_SEND = "preset-publish-send";
    /// „Wähle ein Bild für die Vorschau.“
    PRESET_PUBLISH_NO_IMAGE = "preset-publish-no-image";
    /// „Veröffentlicht am …“ des ausgewaehlten Presets.
    PRESET_PUBLISHED_AT = "preset-published-at";
    /// Desktop-ID: das Formular (Modal ueber dem Dialog).
    PRESET_PUBLISH_PANEL = "preset-publish-panel";
    /// Desktop-ID: Name im Formular (vorbelegt).
    PRESET_PUBLISH_NAME = "preset-publish-name";
    /// Desktop-ID: „Abbrechen“ im Formular.
    PRESET_PUBLISH_CANCEL = "preset-publish-cancel";
    /// Desktop-ID: Fehler (Server-Text 1:1).
    PRESET_PUBLISH_ERROR = "preset-publish-error";
    /// Desktop-ID: „Lässt sich nicht mehr abbrechen“ nach dem Senden.
    PRESET_PUBLISH_LOCKED = "preset-publish-locked";
    /// Desktop-ID: Name des ausgewaehlten Presets im Fuss.
    PRESET_SELECTED_NAME = "preset-selected-name";
    /// M7.4: „In Presets anzeigen“ neben der Meldung nach dem Herunterladen.
    MARKETPLACE_SHOW_IN_PRESETS = "marketplace-show-in-presets";
}

/// Karte im Marketplace-Raster (`marketplace-card-{id}`).
pub fn marketplace_card(id: uuid::Uuid) -> String {
    format!("marketplace-card-{id}")
}

/// „Zurückziehen“ eines eigenen Presets (`my-published-withdraw-{id}`).
pub fn my_published_withdraw(id: uuid::Uuid) -> String {
    format!("my-published-withdraw-{id}")
}

/// Zweiter Schritt „Endgültig zurückziehen“ (`my-published-withdraw-confirm-{id}`).
pub fn my_published_withdraw_confirm(id: uuid::Uuid) -> String {
    format!("my-published-withdraw-confirm-{id}")
}

// ----- N7 Task 12: Presets -----

/// Zeile eines Presets (`preset-item-{id}`).
pub fn preset_item(id: lumen_catalog::PresetId) -> String {
    format!("preset-item-{}", id.0)
}

pub fn preset_apply(id: lumen_catalog::PresetId) -> String {
    format!("preset-apply-{}", id.0)
}

pub fn preset_export(id: lumen_catalog::PresetId) -> String {
    format!("preset-export-{}", id.0)
}

pub fn preset_delete(id: lumen_catalog::PresetId) -> String {
    format!("preset-delete-{}", id.0)
}

pub fn preset_delete_confirm(id: lumen_catalog::PresetId) -> String {
    format!("preset-delete-confirm-{}", id.0)
}

pub fn preset_delete_cancel(id: lumen_catalog::PresetId) -> String {
    format!("preset-delete-cancel-{}", id.0)
}

/// N9 Task 14: Zeile auswaehlen (Desktop-ID, `preset-select-{id}`).
pub fn preset_select(id: lumen_catalog::PresetId) -> String {
    format!("preset-select-{}", id.0)
}

/// N9 Task 14: Hinweis beim Loeschen eines veroeffentlichten Presets.
pub fn preset_delete_public_warning(id: lumen_catalog::PresetId) -> String {
    format!("preset-delete-public-warning-{}", id.0)
}

/// Schritt-Checkbox einer Gruppe (`step-<wire_name>`).
pub fn step(key: lumen_core::profile_groups::GroupKey) -> String {
    format!("step-{}", key.wire_name())
}

/// Praefix der Meta-Leiste der Lupe (`loupe-star-0..5`, `loupe-pick`, …).
pub const LOUPE_PREFIX: &str = "loupe";

/// Quellenzeile einer erkannten Karte (`source-card-{n}`, n = 0-basierte
/// Reihenfolge der Erkennung, Ruling 14).
pub fn source_card(n: usize) -> String {
    format!("source-card-{n}")
}

/// Gruppe eines Aufnahmetags im Kamera-Import (`card-group-JJJJ-MM-TT`).
pub fn card_group(date: &str) -> String {
    format!("card-group-{date}")
}

/// N4-IDs der Spec, deren UI noch fehlt (Task 13-Ruling). Leer seit Task 16:
/// jede N4-ID ist gezeichnet und steht in `all_static()`.
pub fn pending_ui() -> &'static [&'static str] {
    &[]
}

/// Crop-Griff (`crop-handle-nw` ... `crop-handle-w`).
pub fn crop_handle(h: CropHandle) -> String {
    let name = match h {
        CropHandle::Nw => "nw",
        CropHandle::N => "n",
        CropHandle::Ne => "ne",
        CropHandle::E => "e",
        CropHandle::Se => "se",
        CropHandle::S => "s",
        CropHandle::Sw => "sw",
        CropHandle::W => "w",
    };
    format!("crop-handle-{name}")
}

/// Zeile der Maskenliste, Index 0-basiert ueber alle Masken
/// (`EditorSidebar.tsx:278`).
pub fn mask_list_item(i: usize) -> String {
    format!("mask-list-item-{i}")
}

/// Loeschknopf einer Zeile der Maskenliste.
pub fn mask_list_delete(i: usize) -> String {
    format!("mask-list-delete-{i}")
}

/// Regler des Lokal-Panels (`LocalMaskPanel.tsx:62`, `:80`): Praefix `local`
/// (Verlauf) bzw. `radial`, `key = None` ist die Weichheit (`feather`).
pub fn local_slider(kind: MaskKind, key: Option<LocalAdjKey>) -> String {
    let praefix = match kind {
        MaskKind::Linear => "local",
        MaskKind::Radial => "radial",
    };
    let name = key.map_or("feather", LocalAdjKey::wire_name);
    format!("{praefix}-{name}-slider")
}

/// Option im Auswahlfeld `aspect-select` (ohne Web-Gegenstueck: dort ist es
/// ein natives `<option>`), z. B. `aspect-select-1:1`.
pub fn aspect_option(a: lumen_core::transform::AspectRatio) -> String {
    let name = serde_json::to_value(a)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    format!("{ASPECT_SELECT}-{name}")
}

/// Regler (`Slider.tsx:125`): `slider-<key>` mit dem Wire-Namen.
pub fn slider(key: AdjustmentKey) -> String {
    format!("slider-{}", key.wire_name())
}

/// Wertanzeige des Reglers (`Slider.tsx:134`).
pub fn slider_value(key: AdjustmentKey) -> String {
    format!("slider-{}-value", key.wire_name())
}

/// Griff des Reglers (`Slider.tsx:169`).
pub fn slider_thumb(key: AdjustmentKey) -> String {
    format!("slider-{}-thumb", key.wire_name())
}

/// Achs-Umschalter (`HslPanel.tsx:78`).
pub fn hsl_axis(axis: HslAxisKind) -> String {
    format!("hsl-axis-{}", axis.wire_name())
}

/// Zeile eines Kanals (`HslPanel.tsx:103`).
pub fn hsl_row(axis: HslAxisKind, channel: HslChannel) -> String {
    format!("hsl-row-{}-{}", axis.wire_name(), channel.wire_name())
}

/// Regler eines Kanals (`HslPanel.tsx:119`).
pub fn hsl_slider(axis: HslAxisKind, channel: HslChannel) -> String {
    format!("hsl-slider-{}-{}", axis.wire_name(), channel.wire_name())
}

/// Stern `n` der Meta-Steuerung (`MetaControls.tsx`: `${testId}-star-${n}`),
/// `n = 0` ist „Keine Sterne“. Praefix `tile-{id}`, `row-{id}` oder `batch`.
pub fn meta_star(prefix: &str, n: u8) -> String {
    format!("{prefix}-star-{n}")
}

/// Ausloeser des Farblabel-Menues (`${testId}-label`).
pub fn meta_label(prefix: &str) -> String {
    format!("{prefix}-label")
}

/// Farblabel-Menue (`${testId}-label-menu`).
pub fn meta_label_menu(prefix: &str) -> String {
    format!("{prefix}-label-menu")
}

/// Eintrag des Farblabel-Menues (`${testId}-label-red` ... bzw. `-label-none`).
pub fn meta_label_option(
    prefix: &str,
    label: Option<lumen_core::library::meta::ColorLabel>,
) -> String {
    let name = label.map_or("none", |l| l.wire_name());
    format!("{prefix}-label-{name}")
}

/// Knopf „Ausgewählt“ (`${testId}-pick`).
pub fn meta_pick(prefix: &str) -> String {
    format!("{prefix}-pick")
}

/// Knopf „Abgelehnt“ (`${testId}-reject`).
pub fn meta_reject(prefix: &str) -> String {
    format!("{prefix}-reject")
}

/// Knopf „Markierung entfernen“ (`${testId}-unflag`).
pub fn meta_unflag(prefix: &str) -> String {
    format!("{prefix}-unflag")
}

// ----- Bibliothek: Kacheln und Zeilen (N6 Task 14, Web-IDs) -----

/// Kachel im Raster (`image-tile-{id}`).
pub fn image_tile(id: lumen_catalog::ImageId) -> String {
    format!("image-tile-{}", id.0)
}

/// Zeile der Liste (`image-row-{id}`).
pub fn image_row(id: lumen_catalog::ImageId) -> String {
    format!("image-row-{}", id.0)
}

/// Knopf „Lupe“ der Kachel bzw. Zeile (`image-loupe-{id}`, N7).
pub fn image_loupe(id: lumen_catalog::ImageId) -> String {
    format!("image-loupe-{}", id.0)
}

/// Bild im Vergleich (`compare-{id}`, Gruppe); zugleich Praefix seiner
/// Meta-Steuerung (`compare-{id}-star-n`, `-pick`, `-reject`, `-label…`).
pub fn compare_pane(id: lumen_catalog::ImageId) -> String {
    format!("compare-{}", id.0)
}

/// Bild bzw. Platzhalter eines Vergleichsbildes.
pub fn compare_image(id: lumen_catalog::ImageId) -> String {
    format!("compare-{}-image", id.0)
}

pub fn compare_placeholder(id: lumen_catalog::ImageId) -> String {
    format!("compare-{}-placeholder", id.0)
}

/// Abzeichen „Vorschau veraltet“ eines Vergleichsbildes.
pub fn compare_stale(id: lumen_catalog::ImageId) -> String {
    format!("compare-{}-stale", id.0)
}

/// Knopf „Bearbeiten“ eines Vergleichsbildes.
pub fn compare_edit(id: lumen_catalog::ImageId) -> String {
    format!("compare-{}-edit", id.0)
}

/// Praefix der Meta-Steuerung einer Kachel (`tile-{id}`).
pub fn tile_prefix(id: lumen_catalog::ImageId) -> String {
    format!("tile-{}", id.0)
}

/// Praefix der Meta-Steuerung einer Zeile (`row-{id}`).
pub fn row_prefix(id: lumen_catalog::ImageId) -> String {
    format!("row-{}", id.0)
}

/// Labelbalken der Kachel (`tile-{id}-label-bar`).
pub fn tile_label_bar(id: lumen_catalog::ImageId) -> String {
    format!("tile-{}-label-bar", id.0)
}

/// Schaerfe-Symbol der Kachel (`tile-{id}-sharpness`, N11).
pub fn tile_sharpness(id: lumen_catalog::ImageId) -> String {
    format!("tile-{}-sharpness", id.0)
}

/// Schaerfe-Symbol der Listenzeile (`row-{id}-sharpness`, N11).
pub fn row_sharpness(id: lumen_catalog::ImageId) -> String {
    format!("row-{}-sharpness", id.0)
}

pub fn image_select(id: lumen_catalog::ImageId) -> String {
    format!("image-select-{}", id.0)
}

pub fn image_edit(id: lumen_catalog::ImageId) -> String {
    format!("image-edit-{}", id.0)
}

pub fn image_delete(id: lumen_catalog::ImageId) -> String {
    format!("image-delete-{}", id.0)
}

pub fn image_thumb(id: lumen_catalog::ImageId) -> String {
    format!("image-thumb-{}", id.0)
}

pub fn image_thumb_placeholder(id: lumen_catalog::ImageId) -> String {
    format!("image-thumb-placeholder-{}", id.0)
}

pub fn image_stale(id: lumen_catalog::ImageId) -> String {
    format!("image-stale-{}", id.0)
}

pub fn image_missing(id: lumen_catalog::ImageId) -> String {
    format!("image-missing-{}", id.0)
}

pub fn image_offline(id: lumen_catalog::ImageId) -> String {
    format!("image-offline-{}", id.0)
}

pub fn image_sidecar(id: lumen_catalog::ImageId) -> String {
    format!("image-sidecar-{}", id.0)
}

pub fn image_error(id: lumen_catalog::ImageId) -> String {
    format!("image-error-{}", id.0)
}

pub fn image_compression(id: lumen_catalog::ImageId) -> String {
    format!("image-compression-{}", id.0)
}

pub fn image_meta_pending(id: lumen_catalog::ImageId) -> String {
    format!("image-meta-pending-{}", id.0)
}

// ----- Bibliothek: Leisten (N6 Task 15) -----

/// Praefix der Meta-Steuerung der Stapelleiste (`batch-star-1` ...).
pub const BATCH_PREFIX: &str = "batch";

/// Farblabel-Filter (`filter-label-red` ...).
pub fn filter_label(l: lumen_core::library::meta::ColorLabel) -> String {
    format!("filter-label-{}", l.wire_name())
}

pub fn image_delete_confirm(id: lumen_catalog::ImageId) -> String {
    format!("image-delete-confirm-{}", id.0)
}

pub fn image_delete_cancel(id: lumen_catalog::ImageId) -> String {
    format!("image-delete-cancel-{}", id.0)
}

/// Ordner der Quellenleiste (`source-folder-{id}`).
pub fn source_folder(id: lumen_catalog::FolderId) -> String {
    format!("source-folder-{}", id.0)
}

/// Auf-/Zuklappen eines Ordners (Builder-ID `source-folder-{id}-toggle`).
pub fn source_folder_toggle(id: lumen_catalog::FolderId) -> String {
    format!("source-folder-{}-toggle", id.0)
}

pub fn folder_menu(id: lumen_catalog::FolderId) -> String {
    format!("folder-menu-{}", id.0)
}

pub fn folder_rescan(id: lumen_catalog::FolderId) -> String {
    format!("folder-rescan-{}", id.0)
}

pub fn folder_reveal(id: lumen_catalog::FolderId) -> String {
    format!("folder-reveal-{}", id.0)
}

pub fn folder_remove(id: lumen_catalog::FolderId) -> String {
    format!("folder-remove-{}", id.0)
}

pub fn folder_remove_confirm(id: lumen_catalog::FolderId) -> String {
    format!("folder-remove-confirm-{}", id.0)
}

pub fn folder_remove_cancel(id: lumen_catalog::FolderId) -> String {
    format!("folder-remove-cancel-{}", id.0)
}

/// Zeile der Jobleiste (`job-{id}`).
pub fn job(id: lumen_catalog::JobId) -> String {
    format!("job-{}", id.0)
}

pub fn job_cancel(id: lumen_catalog::JobId) -> String {
    format!("job-cancel-{}", id.0)
}

/// Export-Stapel in der Jobleiste (N8, Builder-ID).
pub fn export_job(id: crate::export_worker::ExportJobId) -> String {
    format!("export-job-{}", id.0)
}

pub fn export_job_cancel(id: crate::export_worker::ExportJobId) -> String {
    format!("export-job-cancel-{}", id.0)
}

/// Bestaetigter, noch wartender Export-Stapel in der Jobleiste (N8 I3,
/// Builder-ID); `n` = laufende Nummer des wartenden Stapels.
pub fn export_waiting(n: u64) -> String {
    format!("export-waiting-{n}")
}

pub fn export_waiting_cancel(n: u64) -> String {
    format!("export-waiting-cancel-{n}")
}

/// Alle erzeugten Bibliotheks-IDs mit Beispielwert 7 (bzw. jedem Label),
/// fuer die Eindeutigkeits- und Web-Pruefung in `tests/ui_ids.rs`.
pub fn library_generated_examples() -> Vec<String> {
    use lumen_catalog::{FolderId, ImageId, JobId};
    use lumen_core::library::meta::ColorLabel;
    let i = ImageId(7);
    let f = FolderId(7);
    let j = JobId(7);
    let mut v = vec![
        image_tile(i),
        image_row(i),
        tile_label_bar(i),
        image_select(i),
        image_edit(i),
        image_loupe(i),
        image_delete(i),
        image_delete_confirm(i),
        image_delete_cancel(i),
        image_thumb(i),
        image_thumb_placeholder(i),
        image_stale(i),
        image_missing(i),
        image_offline(i),
        image_sidecar(i),
        image_error(i),
        image_compression(i),
        image_meta_pending(i),
        source_folder(f),
        source_folder_toggle(f),
        folder_menu(f),
        folder_rescan(f),
        folder_reveal(f),
        folder_remove(f),
        folder_remove_confirm(f),
        folder_remove_cancel(f),
        job(j),
        job_cancel(j),
        source_card(0),
        card_group("2026-12-04"),
        export_job(crate::export_worker::ExportJobId(7)),
        export_job_cancel(crate::export_worker::ExportJobId(7)),
        export_waiting(7),
        export_waiting_cancel(7),
        compare_pane(i),
        compare_image(i),
        compare_placeholder(i),
        compare_stale(i),
        compare_edit(i),
    ];
    let p = lumen_catalog::PresetId(7);
    v.extend([
        preset_item(p),
        preset_apply(p),
        preset_export(p),
        preset_delete(p),
        preset_delete_confirm(p),
        preset_delete_cancel(p),
    ]);
    v.extend(
        lumen_core::profile_groups::groups()
            .iter()
            .map(|g| step(g.key)),
    );
    v.extend(ColorLabel::ALL.map(filter_label));
    for p in [
        tile_prefix(i),
        row_prefix(i),
        BATCH_PREFIX.to_owned(),
        LOUPE_PREFIX.to_owned(),
        compare_pane(i),
    ] {
        for n in 0..=5 {
            v.push(meta_star(&p, n));
        }
        v.push(meta_label(&p));
        v.push(meta_label_menu(&p));
        for l in ColorLabel::ALL {
            v.push(meta_label_option(&p, Some(l)));
        }
        v.push(meta_label_option(&p, None));
        v.push(meta_pick(&p));
        v.push(meta_reject(&p));
        v.push(meta_unflag(&p));
    }
    v
}

/// Kurvenpunkt mit Index (`ToneCurvePanel.tsx:291`).
pub fn tone_curve_point(index: usize) -> String {
    format!("tone-curve-point-{index}")
}

/// Test-IDs eines Reglers aus seiner Param-ID: Regler (`slider-<key>` bzw.
/// `hsl-slider-<achse>-<kanal>`), Wertanzeige, Griff, HSL-Zeile. Plugin-
/// Params haben keine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamIds {
    pub slider: Option<String>,
    pub value: Option<String>,
    pub thumb: Option<String>,
    pub row: Option<String>,
}

pub fn param_ids(param: &str) -> ParamIds {
    use crate::builtin_panels::param as p;
    let nur_regler = |id: &str| ParamIds {
        slider: Some(id.to_owned()),
        ..Default::default()
    };
    match param {
        p::STRAIGHTEN => return nur_regler(STRAIGHTEN_SLIDER),
        p::ASPECT => return nur_regler(ASPECT_SELECT),
        p::LENS_DISTORTION => return nur_regler(LENS_DISTORTION_SLIDER),
        p::LENS_VIGNETTE => return nur_regler(LENS_VIGNETTE_SLIDER),
        p::LENS_TCA_R => return nur_regler(LENS_TCA_R_SLIDER),
        p::LENS_TCA_B => return nur_regler(LENS_TCA_B_SLIDER),
        _ => {}
    }
    if let Some(k) = AdjustmentKey::from_wire(param) {
        return ParamIds {
            slider: Some(slider(k)),
            value: Some(slider_value(k)),
            thumb: Some(slider_thumb(k)),
            row: None,
        };
    }
    if let Some((a, c)) = crate::builtin_panels::parse_hsl_param(param) {
        return ParamIds {
            slider: Some(hsl_slider(a, c)),
            row: Some(hsl_row(a, c)),
            ..Default::default()
        };
    }
    ParamIds::default()
}

/// Test-IDs der lokalen Regler (`builtin.mask.*`): das Praefix haengt an der
/// Art der gewaehlten Maske, deshalb ueber den Wirt (`PanelHost::param_ids`).
pub fn mask_param_ids(kind: MaskKind, param: &str) -> ParamIds {
    match crate::builtin_panels::parse_mask_param(param) {
        Some(key) => ParamIds {
            slider: Some(local_slider(kind, key)),
            ..Default::default()
        },
        None => ParamIds::default(),
    }
}

/// Knopf „Verlauf entfernen“ / „Radial entfernen“ (`LocalMaskPanel.tsx:37`).
pub const fn remove_mask_button(kind: MaskKind) -> &'static str {
    match kind {
        MaskKind::Linear => EDITOR_RESET_MASK,
        MaskKind::Radial => EDITOR_RESET_RADIAL,
    }
}

/// AccessKit-Beschriftung eines Knopfs, die vom sichtbaren Text abweicht
/// („Auto“ -> „Automatisch begradigen“, `EditorSidebar.tsx:388`).
pub fn command_a11y_label(command: &str) -> Option<&'static str> {
    use lumen_core::editor::keys::cmd;
    match command {
        cmd::GEOMETRY_AUTO_STRAIGHTEN => Some(crate::strings::AUTO_STRAIGHTEN_LABEL),
        _ => None,
    }
}

/// Knopf eines eingebauten Befehls in der Seitenleiste.
pub fn command_test_id(command: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_cmd;
    use lumen_core::editor::keys::cmd;
    match command {
        cmd::EDIT_UPGRADE_PROCESS_VERSION => Some(PROCESS_VERSION_UPGRADE),
        cmd::EDIT_RESET_ALL => Some(EDITOR_RESET_ALL),
        cmd::GEOMETRY_RESET => Some(EDITOR_RESET_GEOMETRY),
        cmd::GEOMETRY_AUTO_STRAIGHTEN => Some(AUTO_STRAIGHTEN),
        panel_cmd::RESET_HSL => Some(HSL_RESET),
        _ => None,
    }
}

/// Hinweistext eines eingebauten Panels (Licht: PV1-Hinweis, Objektiv:
/// Profil-Status).
pub fn label_test_id(panel_id: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_id as p;
    match panel_id {
        p::LIGHT => Some(PROCESS_VERSION_NOTICE),
        p::LENS => Some(LENS_PROFILE_STATUS),
        _ => None,
    }
}

/// Kopfzeile einer eingebauten Sektion (`EditorSidebar.tsx:227`, `:323`,
/// `:336`). Geometrie und Objektiv sind im Web `CollapsibleSection`s und
/// heissen `{testId}-toggle`, nicht `editor-section-…-toggle`.
pub fn section_toggle(panel_id: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_id as p;
    match panel_id {
        p::LIGHT => Some(SECTION_LIGHT_TOGGLE),
        p::COLOR => Some(SECTION_COLOR_TOGGLE),
        p::HSL => Some(SECTION_HSL_TOGGLE),
        p::CURVE => Some(SECTION_CURVE_TOGGLE),
        p::DETAIL => Some(SECTION_DETAIL_TOGGLE),
        // `CollapsibleSection`-Stil.
        p::GEOMETRY => Some(GEOMETRY_SECTION_TOGGLE),
        p::LENS => Some(LENS_SECTION_TOGGLE),
        _ => None,
    }
}

/// Inhalt einer eingebauten Sektion (`hsl-panel`, `tone-curve-panel`,
/// `geometry-section`, `lens-section`); das Lokal-Panel nach Art der
/// gewaehlten Maske (`LocalMaskPanel.tsx:32`). Ruft der `PanelCache` je
/// Frame in `logic()`.
pub fn panel_container(panel_id: &str, state: &EditorState) -> Option<&'static str> {
    use crate::builtin_panels::panel_id as p;
    match panel_id {
        p::HSL => Some(HSL_PANEL),
        p::CURVE => Some(TONE_CURVE_PANEL),
        p::GEOMETRY => Some(GEOMETRY_SECTION),
        p::LENS => Some(LENS_SECTION),
        p::MASKS_LOCAL => state.selected_mask().map(|m| match m.kind() {
            MaskKind::Linear => LOCAL_MASK_SECTION,
            MaskKind::Radial => RADIAL_MASK_SECTION,
        }),
        _ => None,
    }
}
