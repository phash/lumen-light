//! Jede statische Test-ID kommt in einem Szenario vor und traegt dort einen
//! nicht leeren AccessKit-Namen (Spec „Barrierefreiheit“, Plan Task 19).
//! `ids_vollstaendig_abgedeckt` sorgt dafuer, dass eine neue ID ohne
//! Szenario auffaellt.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{TempDir, by_test_id, step_with_hook};
use egui::{HoveredFile, RawInput, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use lumen::app::{AppDeps, LumenApp};
use lumen::builtin_panels::panel_id;
use lumen::clock::FakeClock;
use lumen::render::{FakeHandle, FakeRenderer};
use lumen::session::{BannerKind, Stage};
use lumen::ui::{Menu, ids};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_plugin_api::ui::Widget;
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, OpenOptions, PixelFormat, RawError,
    RawMeta, RawSource, TaskCx,
};
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path, to_bytes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type App = LumenApp<FakeRenderer>;

// ----- Szenario-Listen -----

const LEERZUSTAND: &[&str] = &[
    ids::EDITOR_OPEN_FILE,
    ids::MENU_FILE,
    ids::MENU_EDIT,
    ids::MENU_VIEW,
    ids::MENU_LIBRARY,
    ids::MENU_PRESETS,
    ids::MENU_PLUGINS,
    ids::MENU_HELP,
    ids::EDITOR_DROP_ZONE,
];

const BEARBEITBAR: &[&str] = &[
    ids::EDITOR_CANVAS,
    ids::EDITOR_BYPASS,
    ids::EDITOR_AUTO_TONE,
    ids::EDITOR_AUTO_WB,
    ids::EDITOR_COMPARE_TOGGLE,
    ids::EDITOR_WB_PICKER,
    ids::EDITOR_RESET_VIEW,
    ids::EDITOR_UNDO,
    ids::EDITOR_REDO,
    ids::EDITOR_HELP,
    ids::SECTION_LIGHT_TOGGLE,
    ids::SECTION_COLOR_TOGGLE,
    ids::SECTION_HSL_TOGGLE,
    ids::SECTION_CURVE_TOGGLE,
    ids::SECTION_DETAIL_TOGGLE,
    ids::HSL_PANEL,
    ids::HSL_RESET,
    ids::TONE_CURVE_PANEL,
    ids::TONE_CURVE_SVG,
    ids::TONE_CURVE_ADD_POINT,
    ids::TONE_CURVE_RESET,
    ids::EDITOR_RESET_ALL,
    ids::HISTOGRAM,
    ids::COMPARE_OVERLAY,
    ids::COMPARE_BAR,
    ids::EDITOR_FOLDER_POSITION,
];

const PV1: &[&str] = &[ids::PROCESS_VERSION_NOTICE, ids::PROCESS_VERSION_UPGRADE];
const HE: &[&str] = &[ids::EDITOR_HE_NOTICE];
const BEGLEITDATEI: &[&str] = &[
    ids::EDITOR_SIDECAR_NOTICE,
    ids::SIDECAR_APPLY_ANYWAY,
    ids::SIDECAR_KEEP_ANYWAY,
    ids::SIDECAR_DISCARD,
    ids::SIDECAR_TAKE_FOREIGN,
];
const FEHLER: &[&str] = &[ids::EDITOR_ERROR, ids::EDITOR_ERROR_DISMISS];
const DEKODIEREN: &[&str] = &[ids::EDITOR_DECODING];
const KAMERA: &[&str] = &[ids::EDITOR_CAMERA_INFO];
const SPEICHERSTATUS: &[&str] = &[ids::AUTOSAVE_STATUS];
const ONBOARDING: &[&str] = &[
    ids::ONBOARDING_DIALOG,
    ids::ONBOARDING_NEXT,
    ids::ONBOARDING_BACK,
    ids::ONBOARDING_SKIP,
    ids::ONBOARDING_FINISH,
    ids::ONBOARDING_ADD_FOLDER,
    ids::ONBOARDING_UPDATE_CHECK,
    ids::ONBOARDING_CATALOG_PATH,
    // N11: Seite „Lumen-Ordner“.
    ids::ONBOARDING_FOLDER_PATH,
    ids::ONBOARDING_FOLDER_CHOOSE,
    ids::ONBOARDING_FOLDER_ERROR,
    ids::ONBOARDING_FOLDER_ADOPT,
];

const DIALOGE: &[&str] = &[
    ids::HELP_DIALOG,
    ids::HELP_CLOSE,
    ids::HELP_SINGLE_KEYS,
    ids::HELP_SECTION_LIBRARY,
    ids::HELP_SECTION_COMPARE,
    ids::HELP_SECTION_EDITOR,
    ids::ABOUT_DIALOG,
    ids::ABOUT_CLOSE,
    ids::ABOUT_SOURCE,
];
/// N10 Task 5: Update-Hinweis (Szenario `ids_update_hinweis`).
const UPDATE: &[&str] = &[ids::UPDATE_BANNER, ids::UPDATE_BANNER_DOWNLOAD];
const NEUSTART: &[&str] = &[ids::EDITOR_RESTART_NOTICE];
const SOFTWARE: &[&str] = &[ids::EDITOR_SOFTWARE_NOTICE];
const EINSTELLUNGEN: &[&str] = &[ids::EDITOR_SETTINGS_NOTICE];
const BEENDEN: &[&str] = &[ids::QUIT_DIALOG, ids::QUIT_ANYWAY, ids::QUIT_CANCEL];
/// N4 Werkzeugleiste (Crop-Knopf, Gruppe 2).
const N4_LEISTE: &[&str] = &[
    ids::EDITOR_CROP_TOGGLE,
    ids::EDITOR_LINEAR_MASK_TOGGLE,
    ids::EDITOR_RADIAL_MASK_TOGGLE,
];
/// Ansage-Region (nach einer Ansage).
const ANSAGE: &[&str] = &[ids::EDITOR_ANNOUNCE];
/// N4 Seitenleiste: Geometrie und Objektiv (Sektionen offen).
const GEOMETRIE_OBJEKTIV: &[&str] = &[
    ids::GEOMETRY_SECTION,
    ids::GEOMETRY_SECTION_TOGGLE,
    ids::ASPECT_SELECT,
    ids::STRAIGHTEN_SLIDER,
    ids::AUTO_STRAIGHTEN,
    ids::EDITOR_RESET_GEOMETRY,
    ids::LENS_SECTION,
    ids::LENS_SECTION_TOGGLE,
    ids::LENS_PROFILE_STATUS,
    ids::LENS_DISTORTION_SLIDER,
    ids::LENS_VIGNETTE_SLIDER,
    ids::LENS_TCA_R_SLIDER,
    ids::LENS_TCA_B_SLIDER,
];
/// N4 Maskenliste und Lokal-Panel (Verlauf gewaehlt bzw. Radial gewaehlt).
/// Mit Overlay der gewaehlten Maske (Task 16).
const MASKEN_VERLAUF: &[&str] = &[
    ids::MASK_LIST,
    ids::LOCAL_MASK_SECTION,
    ids::EDITOR_RESET_MASK,
    ids::LINEAR_MASK_OVERLAY,
    ids::LINEAR_MASK_HANDLE_P1,
    ids::LINEAR_MASK_HANDLE_P2,
];
const MASKEN_RADIAL: &[&str] = &[
    ids::RADIAL_MASK_SECTION,
    ids::EDITOR_RESET_RADIAL,
    ids::RADIAL_MASK_OVERLAY,
    ids::RADIAL_MASK_HANDLE_CENTER,
    ids::RADIAL_MASK_HANDLE_RX,
    ids::RADIAL_MASK_HANDLE_RY,
];
/// N4 Crop-Overlay (Crop-Modus an).
const CROP: &[&str] = &[ids::CROP_OVERLAY, ids::CROP_MOVE];
/// N6 Hauptansicht mit Katalog: laden, dann geoeffnet.
const BIBLIOTHEK: &[&str] = &[
    ids::VIEW_LIBRARY,
    ids::VIEW_EDITOR,
    ids::LIBRARY_LOADING,
    ids::LIBRARY_HEADING,
];
/// N6 Raster mit Ansage und Fehlerzeile, Liste (Task 14).
const RASTER_LISTE: &[&str] = &[
    ids::IMAGE_GRID,
    ids::LIBRARY_ANNOUNCE,
    ids::LIBRARY_ERROR,
    ids::IMAGE_LIST,
];
/// N6 Leisten der Bibliothek (Task 15): Filter-, Quellen-, Stapel- und
/// Jobleiste, Hinweis nach Import.
const LEISTEN: &[&str] = &[
    ids::LIBRARY_FILTER_BAR,
    ids::FILTER_MIN_RATING,
    ids::FILTER_LABEL_NONE,
    ids::FILTER_FLAG,
    ids::FILTER_SHARPNESS,
    ids::FILTER_SORT,
    ids::FILTER_RESET,
    ids::LIBRARY_VIEW_GRID,
    ids::LIBRARY_VIEW_LIST,
    ids::LIBRARY_TILE_SIZE,
    ids::LIBRARY_SHORTCUTS_OPEN,
    ids::LIBRARY_SOURCES,
    ids::LIBRARY_SOURCES_TOGGLE,
    ids::SOURCE_ALL,
    ids::SOURCE_LAST_IMPORT,
    ids::SOURCE_MISSING,
    ids::IMPORT_FOLDER_OPEN,
    ids::CARD_IMPORT_OPEN,
    ids::BATCH_META,
    ids::BATCH_CLEAR_SELECTION,
    ids::BATCH_EXPORT,
    ids::JOB_BAR,
    ids::IMPORT_HIDDEN_NOTICE,
];
/// N6 Leer- und Fehlerzustaende (Task 15).
const ZUSTAENDE: &[&str] = &[
    ids::LIBRARY_EMPTY,
    ids::LIBRARY_EMPTY_ADD_FOLDER,
    ids::LIBRARY_EMPTY_CARD,
    ids::LIBRARY_FILTER_EMPTY,
    ids::LIBRARY_FILTER_EMPTY_RESET,
    ids::LIBRARY_SOURCE_EMPTY,
    ids::LIBRARY_RETRY,
];
/// N6 Dialoge der Bibliothek (Task 15).
const BIB_DIALOGE: &[&str] = &[
    ids::IMPORT_RESULT,
    ids::IMPORT_RESULT_CLOSE,
    ids::IMPORT_CARD_HINT,
    ids::IMPORT_CARD_HINT_LINK,
    ids::IMPORT_CARD_HINT_COPY,
    ids::REMOVE_SELECTED_DIALOG,
    ids::REMOVE_SELECTED_CONFIRM,
    ids::REMOVE_SELECTED_CANCEL,
];
/// N6 Katalog-Fehlerseiten und der Dialog „beschädigt“.
const KATALOG_SEITEN: &[&str] = &[
    ids::CATALOG_LOCKED,
    ids::CATALOG_QUIT,
    ids::CATALOG_NEWER,
    ids::CATALOG_FOREIGN,
    ids::CATALOG_MIGRATION_FAILED,
    ids::CATALOG_OPEN_FAILED,
    ids::CATALOG_CORRUPT,
    ids::CATALOG_RESTORE_BACKUP,
    ids::CATALOG_RECREATE,
    ids::CATALOG_MISSING,
    ids::CATALOG_MISSING_RETRY,
    ids::CATALOG_MISSING_CHOOSE,
    ids::CATALOG_NEW_CONFIRM,
    ids::CATALOG_NEW_CANCEL,
    ids::CATALOG_AWAIT_FOLDER,
];
/// N11 Task 5: „Lumen-Ordner verschieben …“ (`tests/storage_move.rs`).
const VERSCHIEBEN: &[&str] = &[
    ids::MOVE_CONFIRM,
    ids::MOVE_CONFIRM_YES,
    ids::MOVE_CONFIRM_NO,
    ids::MOVE_PROGRESS,
    ids::MOVE_CANCEL,
    ids::MOVE_ERROR,
    ids::MOVE_BUSY,
    ids::MOVE_CLOSE,
    ids::MOVE_OLD_DATA,
    ids::MOVE_OLD_DATA_DELETE,
    ids::MOVE_OLD_DATA_CLOSE,
];
/// N6 Bibliothek und Editor (Task 16): Hinweis der Bibliothek (offline,
/// Datei fehlt), Banner fuer lose Dateien mit Aufnahme-Knopf
/// (`tests/library_editor.rs`).
const BIB_EDITOR: &[&str] = &[
    ids::LIBRARY_BANNER,
    ids::CATALOG_ADD_FOLDER_BANNER,
    ids::CATALOG_ADD_FOLDER,
];
/// N6 Kamera-Import (Task 17): Banner und Dialog (`tests/library_card.rs`).
const KARTE: &[&str] = &[
    ids::CARD_DETECTED,
    ids::CARD_DETECTED_IMPORT,
    ids::CARD_DISMISS,
    ids::CARD_IMPORT_DIALOG,
    ids::CARD_HEADER,
    ids::CARD_TARGET,
    ids::CARD_TARGET_CHANGE,
    ids::CARD_GROUP_ALL,
    ids::CARD_SELECTION,
    ids::CARD_SPACE_WARNING,
    ids::CARD_TARGET_PROBLEM,
    ids::CARD_SCAN_PROGRESS,
    ids::CARD_OTHER_FILES,
    ids::CARD_IMPORT_START,
    ids::CARD_IMPORT_CANCEL,
];
/// N6 Watcher (Task 18): Banner bei inotify-Grenze (`tests/library_states.rs`).
const WATCHER: &[&str] = &[ids::WATCH_LIMIT];
/// N6 XMP (Task 19): Menue-Haekchen (`tests/library_sources.rs`).
const XMP: &[&str] = &[ids::SETTINGS_XMP_WRITE];
/// N8 Export (Task 9): Dialog, Jobleiste, Ende-Meldung, Liste, Rueckfrage
/// (Szenario `tests/export_ui.rs` `testids_vollstaendig`).
const EXPORT: &[&str] = &[
    ids::EXPORT_DIALOG,
    ids::EXPORT_PRESET_WEB,
    ids::EXPORT_PRESET_FULL,
    ids::EXPORT_PRESET_TIFF,
    ids::EXPORT_FORMAT,
    ids::EXPORT_QUALITY,
    ids::EXPORT_TIFF_COMPRESSION,
    ids::EXPORT_SIZE_ORIGINAL,
    ids::EXPORT_SIZE_LONG_EDGE,
    ids::EXPORT_WIDTH,
    ids::EXPORT_META_CAMERA,
    ids::EXPORT_META_NONE,
    ids::EXPORT_TARGET_BESIDE,
    ids::EXPORT_TARGET_FIXED,
    ids::EXPORT_TARGET_FOLDER,
    ids::EXPORT_TARGET_PICK,
    ids::EXPORT_OFFLINE,
    ids::EXPORT_CARD_TARGET,
    ids::EXPORT_CANCEL,
    ids::EXPORT_CONFIRM,
    ids::EXPORT_DONE,
    ids::EXPORT_DONE_CLOSE,
    ids::EXPORT_OPEN_FOLDER,
    ids::EXPORT_ERRORS,
    ids::EXPORT_ERRORS_CLOSE,
    ids::EXPORT_QUIT_DIALOG,
    ids::EXPORT_QUIT_ANYWAY,
    ids::EXPORT_QUIT_CANCEL,
];

/// N11 Schaerfe pruefen (Task 10): Rueckfrage, Jobleiste, Abschluss
/// (Szenario `tests/library_sharpness.rs` `testids_vollstaendig`).
const SCHAERFE_PRUEFEN: &[&str] = &[
    ids::SHARP_CONFIRM,
    ids::SHARP_CONFIRM_START,
    ids::SHARP_CONFIRM_CANCEL,
    ids::SHARP_JOB,
    ids::SHARP_JOB_CANCEL,
    ids::SHARP_DONE,
    ids::SHARP_DONE_CLOSE,
];

/// N7 Lupe: Szenarien `tests/loupe.rs` `testids_vollstaendig` (Task 4) und
/// `tests/loupe_zoom.rs` `zoom_testids_vollstaendig` (Task 6).
const LUPE: &[&str] = &[
    ids::LOUPE,
    ids::LOUPE_DIALOG,
    ids::LOUPE_TITLE,
    ids::LOUPE_STALE,
    ids::LOUPE_POSITION,
    ids::LOUPE_CLOSE,
    ids::LOUPE_PREV,
    ids::LOUPE_NEXT,
    ids::LOUPE_IMAGE,
    ids::LOUPE_PLACEHOLDER,
    ids::LOUPE_EDIT,
    ids::LOUPE_AUTO_ADVANCE,
    ids::LOUPE_SIDECAR,
    // Task 6: 1:1-Zoom.
    ids::LOUPE_ZOOM_TOGGLE,
    ids::LOUPE_ZOOM_VIEWPORT,
    ids::LOUPE_ZOOM_IMAGE,
    ids::LOUPE_ZOOM_HINT,
    ids::LOUPE_ZOOM_LOADING,
];

/// N7 Vergleich: Szenario `tests/compare.rs` `testids_vollstaendig` (Task 7).
const VERGLEICH: &[&str] = &[
    ids::COMPARE,
    ids::COMPARE_DIALOG,
    ids::COMPARE_TITLE,
    ids::COMPARE_CLOSE,
    ids::COMPARE_OPEN,
];

/// N7 Schaerfe-Overlay: Szenario `tests/loupe_sharpness.rs`
/// `testids_vollstaendig` (Task 7c).
const SCHAERFE: &[&str] = &[
    ids::LOUPE_SHARPNESS,
    ids::LOUPE_SHARPNESS_STATUS,
    ids::LOUPE_SHARPNESS_LEGEND,
    ids::COMPARE_SHARPNESS,
    ids::COMPARE_SHARPNESS_LEGEND,
];

/// N7 Task 12 Preset-Dialog: Szenarien in `tests/preset_dialog.rs`
/// (`alle_ids`, `p_oeffnet_und_schliesst`, `laden_dann_liste`,
/// `katalog_gesperrt_text`, `anwenden_panel_defaults_bei_jedem_oeffnen`).
const PRESETS: &[&str] = &[
    ids::EDITOR_PRESETS,
    ids::PRESET_DIALOG,
    ids::PRESET_DIALOG_TITLE,
    ids::PRESET_CLOSE,
    ids::PRESET_LOADING,
    ids::PRESET_LIST,
    ids::PRESET_ERROR,
    ids::PRESET_UPDATE,
    ids::PRESET_IMPORT_INPUT,
    ids::PRESET_SAVE_NAME,
    ids::PRESET_SAVE_CONFIRM,
    ids::APPLY_STEP_PANEL,
    ids::APPLY_STEP_TITLE,
    ids::APPLY_CANCEL,
    ids::APPLY_CONFIRM,
    ids::STEP_CHECKBOXES,
];

/// N7 Task 12 Smart-Suggestion: Szenario `tests/suggestion.rs`
/// `banner_aus_readback_der_ausgabe`.
const VORSCHLAG: &[&str] = &[
    ids::PRESET_SUGGESTION,
    ids::PRESET_SUGGESTION_APPLY,
    ids::PRESET_SUGGESTION_DISMISS,
];

/// N7 Task 14 Batch-Apply: Szenarien in `tests/batch_apply.rs`
/// (`knopf_aus_ohne_auswahl`, `bestaetigen_aus_ohne_preset_gruppe_bilder_oder_laufend`,
/// `preset_unterwegs_geloescht_text`, `fortschritt_ab_300ms`,
/// `erfolg_toast_ansage_auswahl_leer`, `edit_conflict_katalog_gewinnt_eigener_stand_undo`).
const BATCH: &[&str] = &[
    ids::BATCH_APPLY_OPEN,
    ids::BATCH_APPLY_MODAL,
    ids::BATCH_PRESET_SELECT,
    ids::BATCH_APPLY_CONFIRM,
    ids::BATCH_CANCEL,
    ids::BATCH_ERROR,
    ids::BATCH_PROGRESS,
    ids::BATCH_TOAST,
    ids::BATCH_TOAST_UNDO,
    ids::EDITOR_CONFLICT_NOTICE,
];

/// N7 Task 15 Editor ab 100 %: Szenarien in `tests/editor_loupe_1to1.rs`
/// (`abzeichen_ab_full_scale_1`, `lose_datei_befehl_aus`).
const EDITOR_1TO1: &[&str] = &[ids::EDITOR_ZOOM_PREVIEW, ids::EDITOR_LOUPE_1TO1];

/// N9 Task 12 Marketplace: Szenario `tests/marketplace_ui.rs` `testids_vollstaendig`
/// (Fehler/Erneut in `offline_zeigt_fehler_und_retry_bibliothek_bleibt_bedienbar`).
const MARKETPLACE: &[&str] = &[
    ids::MARKETPLACE_OPEN,
    ids::MARKETPLACE_GRID,
    ids::MARKETPLACE_DETAIL,
    ids::MARKETPLACE_DETAIL_CLOSE,
    ids::MARKETPLACE_DOWNLOAD,
    ids::MARKETPLACE_SORT_NEW,
    ids::MARKETPLACE_SORT_POPULAR,
    ids::MARKETPLACE_GENRE,
    ids::MARKETPLACE_MORE,
    ids::MARKETPLACE_ERROR,
    ids::MARKETPLACE_RETRY,
    ids::MARKETPLACE_TOO_OLD,
    ids::MARKETPLACE_NOTICE,
    // Review Runde 1: `meldung_schliessen_hat_eigenes_label`.
    ids::MARKETPLACE_NOTICE_CLOSE,
    ids::MARKETPLACE_NEWER,
];

/// N9 Task 13 Konto: Szenario `tests/marketplace_account.rs` `testids_vollstaendig`.
const KONTO: &[&str] = &[
    ids::ACCOUNT_LOGIN,
    ids::ACCOUNT_LOGIN_CANCEL,
    ids::ACCOUNT_LOGOUT,
    ids::ACCOUNT_NAME,
    ids::ACCOUNT_NOT_PERSISTENT,
    ids::MY_PUBLISHED_LIST,
    ids::MARKETPLACE_REPORT,
    ids::MARKETPLACE_REPORT_REASON,
    ids::MARKETPLACE_REPORT_SEND,
    ids::MARKETPLACE_REPORT_CANCEL,
];

/// N9 Task 14 Veroeffentlichen: Szenarien in `tests/marketplace_publish.rs`
/// (`knopf_aus_ohne_bild`, `nicht_angemeldet_startet_login`,
/// `ohne_handle_feld_pflicht_und_set_handle_vor_publish`, `haken_pflicht`,
/// `genre_und_beschreibung_pflicht_min_10`, `erfolg_setzt_remote_id_und_zeigt_datum`,
/// `server_fehler_text_1zu1`, `m74_heruntergeladen_in_presets_anzeigen`).
/// `preset-update-private` entfaellt in N9 (M7.3).
const VEROEFFENTLICHEN: &[&str] = &[
    ids::PRESET_PUBLISH_OPEN,
    ids::PRESET_PUBLISH_GENRE,
    ids::PRESET_PUBLISH_DESCRIPTION,
    ids::PRESET_PUBLISH_HANDLE,
    ids::PRESET_PUBLISH_CONSENT,
    ids::PRESET_PUBLISH_SEND,
    ids::PRESET_PUBLISH_NO_IMAGE,
    ids::PRESET_PUBLISHED_AT,
    ids::PRESET_PUBLISH_PANEL,
    ids::PRESET_PUBLISH_NAME,
    ids::PRESET_PUBLISH_CANCEL,
    ids::PRESET_PUBLISH_ERROR,
    // Review Fixrunde 1: `nach_senden_kein_abbrechen_und_esc_schliesst_nicht`.
    ids::PRESET_PUBLISH_LOCKED,
    ids::PRESET_SELECTED_NAME,
    ids::MARKETPLACE_SHOW_IN_PRESETS,
];

#[test]
fn ids_vollstaendig_abgedeckt() {
    let mut abgedeckt: BTreeSet<&str> = BTreeSet::new();
    for liste in [
        LEERZUSTAND,
        BEARBEITBAR,
        PV1,
        HE,
        BEGLEITDATEI,
        FEHLER,
        DEKODIEREN,
        KAMERA,
        SPEICHERSTATUS,
        DIALOGE,
        ONBOARDING,
        UPDATE,
        NEUSTART,
        SOFTWARE,
        EINSTELLUNGEN,
        BEENDEN,
        N4_LEISTE,
        ANSAGE,
        GEOMETRIE_OBJEKTIV,
        MASKEN_VERLAUF,
        MASKEN_RADIAL,
        CROP,
        BIBLIOTHEK,
        RASTER_LISTE,
        KATALOG_SEITEN,
        VERSCHIEBEN,
        LEISTEN,
        ZUSTAENDE,
        BIB_DIALOGE,
        BIB_EDITOR,
        KARTE,
        WATCHER,
        XMP,
        EXPORT,
        SCHAERFE_PRUEFEN,
        LUPE,
        VERGLEICH,
        SCHAERFE,
        PRESETS,
        VORSCHLAG,
        BATCH,
        EDITOR_1TO1,
        MARKETPLACE,
        KONTO,
        VEROEFFENTLICHEN,
    ] {
        for id in liste {
            assert!(abgedeckt.insert(id), "{id} doppelt in den Szenarien");
        }
    }
    let alle: BTreeSet<&str> = ids::all_static().iter().copied().collect();
    assert_eq!(abgedeckt, alle);
    // Die N4-IDs, deren UI erst mit Task 14-16 kommt, stehen nicht in
    // `all_static` (sonst verlangte dieser Test ein Szenario dafuer).
    for id in ids::pending_ui() {
        assert!(!alle.contains(id), "{id} schon statisch");
    }
}

// ----- Angehaltener Test-Decoder (Vorschau sofort, Decode wartet) -----

const KENNUNG: &[u8] = b"LUMENIDSTEST";

fn tore() -> &'static (Mutex<HashMap<u8, bool>>, Condvar) {
    static T: OnceLock<(Mutex<HashMap<u8, bool>>, Condvar)> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn tor_oeffnen(id: u8) {
    let (m, c) = tore();
    m.lock().unwrap().insert(id, true);
    c.notify_all();
}

fn vorschau_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 8, y as u8 * 8, 90]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

struct HalteDecoder;

impl Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-ids-test"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> Claim {
        if head.len() > 4 + KENNUNG.len() && &head[4..4 + KENNUNG.len()] == KENNUNG {
            Claim::Primary
        } else {
            Claim::No
        }
    }

    fn embedded_preview(&self, _src: &RawSource, _min: u32) -> Result<Option<Vec<u8>>, RawError> {
        Ok(Some(vorschau_jpeg()))
    }

    fn decode(
        &self,
        src: &RawSource,
        _mode: DecodeMode,
        cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        let tor = src.head()[4 + KENNUNG.len()];
        let (m, c) = tore();
        let mut g = m.lock().unwrap();
        while !g.get(&tor).copied().unwrap_or(false) && !cx.is_cancelled() {
            g = c.wait_timeout(g, Duration::from_millis(20)).unwrap().0;
        }
        drop(g);
        if cx.is_cancelled() {
            return Err(RawError::Cancelled);
        }
        let buf = out.alloc(64, 48, PixelFormat::Rgb16)?;
        buf.fill(20_000);
        Ok(RawMeta::default())
    }
}

fn halte_raw(path: &Path, tor: u8) {
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(KENNUNG);
    b.push(tor);
    b.resize(256, 0);
    std::fs::write(path, b).unwrap();
}

fn registry() -> Arc<DecoderRegistry> {
    let mut r = DecoderRegistry::with_builtin();
    r.register(Arc::new(HalteDecoder), 10);
    Arc::new(r)
}

// ----- Harness -----

struct T {
    h: Harness<'static, App>,
    uhr: Arc<FakeClock>,
}

fn app_mit(f: impl FnOnce(&mut AppDeps<FakeRenderer>, &FakeHandle)) -> T {
    let uhr = Arc::new(FakeClock::new(1_000));
    let u = uhr.clone();
    let h = Harness::builder()
        .with_size(vec2(1420.0, 1400.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, u);
            deps.registry = registry();
            f(&mut deps, &handle);
            LumenApp::new(cc, deps)
        });
    let mut t = T { h, uhr };
    t.h.step();
    t
}

fn app() -> T {
    app_mit(|_, _| {})
}

impl T {
    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn step(&mut self) {
        self.h.step();
    }

    fn schritt(&mut self, f: impl FnOnce(&mut RawInput)) {
        step_with_hook(&mut self.h, f);
    }

    fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut App) -> bool) {
        let bis = Instant::now() + Duration::from_secs(60);
        loop {
            self.h.step();
            if ok(self.h.state_mut()) {
                return;
            }
            assert!(
                Instant::now() < bis,
                "Zeit abgelaufen: {was} (Stufe {:?}, Banner {:?})",
                self.h.state().stage(),
                self.h.state().banners()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn warte_offen(&mut self, p: &Path) {
        let p = p.to_path_buf();
        self.warte("bearbeitbar", move |a| {
            a.stage() == Stage::Editable && a.session().is_some_and(|s| s.path == p)
        });
        self.step();
    }

    fn warte_fingerabdruck(&mut self) {
        self.warte("Fingerabdruck", |a| {
            a.session().is_some_and(|s| s.fingerprint.is_some())
        });
    }

    fn ruhe(&mut self) {
        for _ in 0..2 {
            self.uhr.advance(400);
            for _ in 0..3 {
                self.step();
            }
        }
    }

    /// Jede ID gibt es genau einmal, mit nicht leerem Namen (Label oder
    /// bei Text-Knoten der Wert); meldet alle Verstoesse auf einmal.
    fn pruefe<S: AsRef<str>>(&self, liste: &[S]) {
        let ohne: Vec<&str> = liste
            .iter()
            .map(AsRef::as_ref)
            .filter(|id| !self.hat_namen(id))
            .collect();
        assert!(ohne.is_empty(), "ohne AccessKit-Namen: {ohne:?}");
    }

    fn hat_namen(&self, id: &str) -> bool {
        let n = by_test_id(&self.h, id);
        n.accesskit_node()
            .label()
            .filter(|l| !l.trim().is_empty())
            .or_else(|| n.value().filter(|v| !v.trim().is_empty()))
            .is_some()
    }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(400, 300, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn ordner(name: &str, dateien: &[&str]) -> TempDir {
    let d = TempDir::new(&format!("ids-{name}"));
    for f in dateien {
        jpeg(&d.join(f));
    }
    d
}

fn fingerabdruck(p: &Path) -> Fingerprint {
    Fingerprint(Sha256::digest(std::fs::read(p).unwrap()).into())
}

fn stand(extra: impl FnOnce(&mut Value)) -> ImageEditState {
    let adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    let mut v = json!({ "adjustments": adj });
    extra(&mut v);
    serde_json::from_value(v).unwrap()
}

/// Begleitdatei neben `foto`; liefert ihre Bytes.
fn begleitdatei(foto: &Path, size: u64, fp: Fingerprint, s: ImageEditState) -> Vec<u8> {
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: ImageRef::for_photo(foto, size, fp, None),
        edit_state: s,
    };
    let b = to_bytes(&file);
    std::fs::write(beside_path(foto), &b).unwrap();
    b
}

fn passend(foto: &Path, s: ImageEditState) -> Vec<u8> {
    let size = std::fs::metadata(foto).unwrap().len();
    begleitdatei(foto, size, fingerabdruck(foto), s)
}

fn hash_500(o: &mut OpenOptions) {
    o.__hash_delay = Duration::from_millis(500);
}

// ----- Szenarien -----

#[test]
fn ids_leerzustand() {
    let d = ordner("leer", &["a.jpg"]);
    let mut t = app();
    let a = d.join("a.jpg");
    t.schritt(|i| {
        i.hovered_files.push(HoveredFile {
            path: Some(a.clone()),
            ..Default::default()
        })
    });
    t.pruefe(LEERZUSTAND);
    for m in Menu::ALL {
        assert!(LEERZUSTAND.contains(&m.test_id()));
    }
}

#[test]
fn ids_bearbeitbar() {
    let d = ordner("bearbeitbar", &["a.jpg", "b.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte("Ordnerliste", |a| !a.position_text().is_empty());
    for p in panel_id::ALL {
        let bare =
            t.h.state()
                .panel_cache()
                .section(p)
                .is_some_and(|v| v.chrome == lumen::builtin_panels::SectionChrome::Bare);
        if !bare && !t.h.state().settings.section_open(p) {
            t.app().toggle_section(p);
        }
    }
    t.app().dispatch(cmd::VIEW_COMPARE).unwrap();
    t.ruhe();
    // Erzeugte IDs: jeder sichtbare Regler der Panels, HSL-Achsen, Punkte.
    let params: Vec<String> =
        t.h.state()
            .panel_cache()
            .descs()
            .flat_map(|d| d.nodes.iter())
            .filter(|n| n.visible)
            .filter_map(|n| match &n.widget {
                Widget::Slider { param, .. } => Some(param.clone()),
                _ => None,
            })
            .collect();
    assert_eq!(
        params.len(),
        11 + 8 + 5 + 1 + 4,
        "Licht, Farbe, HSL-Achse, Detail, Begradigen, Objektiv (Lokal leer): {params:?}"
    );
    let mut alle: Vec<String> = BEARBEITBAR
        .iter()
        .chain(GEOMETRIE_OBJEKTIV)
        .map(|s| s.to_string())
        .collect();
    for p in &params {
        let i = ids::param_ids(p);
        let slider = i.slider.unwrap_or_else(|| panic!("{p} ohne Test-ID"));
        alle.push(slider);
        alle.extend([i.value, i.thumb, i.row].into_iter().flatten());
    }
    for a in lumen_core::adjustments::HslAxisKind::ALL {
        alle.push(ids::hsl_axis(a));
    }
    alle.push(ids::tone_curve_point(0));
    alle.push(ids::tone_curve_point(1));
    assert!(alle.contains(&ids::slider(AdjustmentKey::Exposure)));
    // N5: alle Detail-Regler und „Lichter retten“, auch die zwei Desktop-Regler.
    for k in [
        AdjustmentKey::HighlightRecovery,
        AdjustmentKey::Sharpness,
        AdjustmentKey::LocalContrast,
        AdjustmentKey::NoiseReduction,
        AdjustmentKey::NoiseReductionDetail,
        AdjustmentKey::NoiseReductionColor,
    ] {
        for id in [ids::slider(k), ids::slider_value(k), ids::slider_thumb(k)] {
            assert!(alle.contains(&id), "{id}");
        }
    }
    t.pruefe(&alle);
}

#[test]
fn ids_pv1() {
    let d = ordner("pv1", &["a.jpg"]);
    let foto = d.join("a.jpg");
    passend(
        &foto,
        stand(|v| v["adjustments"]["processVersion"] = json!(1)),
    );
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.ruhe();
    t.pruefe(PV1);
}

#[test]
fn ids_he() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_Z6III_HE.NEF") {
        let mut t = app();
        t.app().open(path);
        t.warte("HE", |a| a.stage() == Stage::He);
        t.step();
        t.pruefe(HE);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("ids_he: geprueft {checked}");
}

#[test]
fn ids_begleitdatei() {
    // Neuere Version: Hinweis ohne Knopf.
    let d = ordner("begleit-neuer", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let b = passend(&foto, stand(|_| {}));
    let neu = String::from_utf8(b)
        .unwrap()
        .replace("\"lumenSidecar\": 1", "\"lumenSidecar\": 2");
    assert!(neu.contains("\"lumenSidecar\": 2"));
    std::fs::write(beside_path(&foto), neu).unwrap();
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte("Banner", |a| a.banner(BannerKind::Sidecar).is_some());
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE]);

    // Anderes Bild (falsche Groesse): „Trotzdem anwenden“.
    let d = ordner("begleit-anderes", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let size = std::fs::metadata(&foto).unwrap().len();
    begleitdatei(&foto, size + 1, fingerabdruck(&foto), stand(|_| {}));
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte("Banner", |a| a.banner(BannerKind::Sidecar).is_some());
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE, ids::SIDECAR_APPLY_ANYWAY]);

    // Fremder Fingerabdruck nach eigener Aenderung: behalten/verwerfen.
    let d = ordner("begleit-fremd", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let size = std::fs::metadata(&foto).unwrap().len();
    begleitdatei(&foto, size, Fingerprint([7; 32]), stand(|_| {}));
    let mut t = app_mit(|deps, _| deps.open_tweak = Some(hash_500));
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.step();
    t.warte_fingerabdruck();
    t.warte("Banner", |a| {
        a.banner(BannerKind::Sidecar)
            .is_some_and(|b| b.actions.len() == 2)
    });
    t.step();
    t.pruefe(&[
        ids::EDITOR_SIDECAR_NOTICE,
        ids::SIDECAR_KEEP_ANYWAY,
        ids::SIDECAR_DISCARD,
    ]);

    // Konflikt mit eigener Aenderung: „Fremde Version übernehmen“.
    let d = ordner("begleit-konflikt", &["a.jpg"]);
    let foto = d.join("a.jpg");
    let mut t = app();
    t.app().open(foto.clone());
    t.warte_offen(&foto);
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.step();
    t.uhr.advance(1_300);
    t.warte("gespeichert", |_| beside_path(&foto).exists());
    t.warte("nichts offen", |a| {
        a.autosave()
            .get(&d.join("a.jpg"))
            .is_none_or(|e| !e.has_pending_work())
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.6);
    t.step();
    passend(&foto, stand(|v| v["adjustments"]["exposure"] = json!(-0.8)));
    t.uhr.advance(1_300);
    t.warte("Konflikt", |a| {
        a.banner(BannerKind::Sidecar)
            .is_some_and(|b| b.actions.len() == 1)
    });
    t.step();
    t.pruefe(&[ids::EDITOR_SIDECAR_NOTICE, ids::SIDECAR_TAKE_FOREIGN]);
}

#[test]
fn ids_fehler() {
    let d = ordner("fehler", &[]);
    let foto = d.join("leer.jpg");
    std::fs::write(&foto, b"").unwrap();
    let mut t = app();
    t.app().open(foto);
    t.warte("Fehler", |a| a.banner(BannerKind::Error).is_some());
    t.step();
    t.pruefe(FEHLER);
}

#[test]
fn ids_dekodieren() {
    let d = ordner("dekodieren", &[]);
    let foto = d.join("x.NEF");
    halte_raw(&foto, 61);
    let mut t = app();
    t.app().open(foto);
    t.warte("Vorschau", |a| a.stage() == Stage::Preview);
    t.step();
    t.pruefe(DEKODIEREN);
    tor_oeffnen(61);
    t.warte("bearbeitbar", |a| a.stage() == Stage::Editable);
}

#[test]
fn ids_kamera() {
    let mut checked = 0;
    if let Some(path) = lumen_raw::testutil::fixture("Nikon_D7100.NEF") {
        // Die App entfernt `..` aus dem Fixture-Pfad (`cli::absolute`).
        let path = lumen::cli::absolute(path);
        let mut t = app();
        t.app().open(path.clone());
        t.warte_offen(&path);
        t.pruefe(KAMERA);
        checked += 1;
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(checked, 1, "LUMEN_REQUIRE_FIXTURES: geprueft");
    }
    eprintln!("ids_kamera: geprueft {checked}");
}

#[cfg(unix)]
#[test]
fn ids_speicherstatus() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIP ids_speicherstatus (root)");
        return;
    }
    let d = ordner("speicherstatus", &["a.jpg"]);
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte_fingerabdruck();
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.ruhe();
    t.uhr.advance(5_000);
    t.warte("Fehler", |a| {
        a.autosave().status() != lumen::autosave::SaveStatus::Idle
    });
    t.step();
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.pruefe(SPEICHERSTATUS)));
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    if let Err(e) = ok {
        std::panic::resume_unwind(e);
    }
}

#[cfg(not(unix))]
#[test]
fn ids_speicherstatus() {
    eprintln!("SKIP ids_speicherstatus (Windows)");
}

#[test]
fn ids_dialoge() {
    let mut t = app();
    t.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    t.step();
    t.step();
    t.pruefe(&[
        ids::HELP_DIALOG,
        ids::HELP_CLOSE,
        ids::HELP_SINGLE_KEYS,
        ids::HELP_SECTION_LIBRARY,
        ids::HELP_SECTION_COMPARE,
        ids::HELP_SECTION_EDITOR,
    ]);
    t.app().dispatch(cmd::ESCAPE).unwrap();
    t.app().dispatch(cmd::HELP_ABOUT).unwrap();
    t.step();
    t.step();
    t.pruefe(&[ids::ABOUT_DIALOG, ids::ABOUT_CLOSE, ids::ABOUT_SOURCE]);
    for id in DIALOGE {
        assert!(id.starts_with("shortcut-") || id.starts_with("about-"));
    }
}

/// Ordnerdialog mit eingelegten Antworten (N11, sonst „abgebrochen“).
#[derive(Clone, Default)]
struct LumenOrdnerDialog(Arc<Mutex<std::collections::VecDeque<std::path::PathBuf>>>);

impl lumen::app::FileDialogPort for LumenOrdnerDialog {
    fn pick(
        &self,
        _start: Option<std::path::PathBuf>,
    ) -> Result<Option<std::path::PathBuf>, lumen::app::DialogMissing> {
        Ok(None)
    }
    fn pick_folder(
        &self,
        _start: Option<std::path::PathBuf>,
    ) -> Result<Option<std::path::PathBuf>, lumen::app::DialogMissing> {
        Ok(self.0.lock().unwrap().pop_front())
    }
}

fn fest_volumes() -> Box<dyn lumen_catalog::VolumeSource> {
    Box::new(lumen_catalog::volumes::FakeVolumes::new(vec![
        lumen_catalog::VolumeInfo {
            identity: "path:/".into(),
            kind: lumen_catalog::VolumeKind::Fixed,
            is_card: false,
            case_insensitive: false,
            label: None,
            mount_path: "/".into(),
        },
    ]))
}

/// Kopf eines Lumen-Katalogs (`application_id` „LUMN“).
fn lumen_katalog(dir: &Path) {
    let mut kopf = [0u8; 100];
    kopf[..16].copy_from_slice(b"SQLite format 3\0");
    kopf[60..64].copy_from_slice(&1u32.to_be_bytes());
    kopf[68..72].copy_from_slice(&lumen_catalog::db::APPLICATION_ID.to_be_bytes());
    std::fs::write(dir.join("catalog.sqlite"), kopf).unwrap();
}

impl T {
    fn warte_id(&mut self, id: &str) {
        let bis = Instant::now() + Duration::from_secs(60);
        while common::query_by_test_id(&self.h, id).is_none() {
            assert!(Instant::now() < bis, "Zeit abgelaufen: {id}");
            std::thread::sleep(Duration::from_millis(5));
            self.h.step();
        }
    }
}

/// N10 + N11: vier Seiten (Ordnerseite beim Start ohne Katalog).
#[test]
fn ids_onboarding() {
    let dir = TempDir::new("ids-onboarding");
    let basis = std::fs::canonicalize(dir.path()).unwrap();
    let datei = basis.join("settings.toml");
    let voll = basis.join("voll");
    std::fs::create_dir_all(&voll).unwrap();
    std::fs::write(voll.join("x"), b"x").unwrap();
    let alt = basis.join("alt");
    std::fs::create_dir_all(&alt).unwrap();
    lumen_katalog(&alt);
    let dialog = LumenOrdnerDialog::default();
    dialog.0.lock().unwrap().extend([voll, alt]);
    let opener =
        common::fake_catalog::FakeCatalogOpener::new(common::fake_catalog::FakeCatalog::new());
    let o = opener.clone();
    let mut t = app_mit(|deps, _| {
        deps.settings_path = Some(datei);
        deps.catalog_opener = Some(o.boxed());
        deps.roots = Some(lumen_sidecar::app_dirs::StorageRoots {
            data_dir: basis.join("plattform"),
            cache_dir: basis.join("plattform-cache"),
            data_source: lumen_sidecar::app_dirs::RootSource::Platform,
            cache_source: lumen_sidecar::app_dirs::RootSource::Platform,
        });
        deps.file_dialog = Some(Box::new(dialog));
        deps.volumes = Some(fest_volumes());
    });
    t.step();
    t.step();
    // Seite 1: Ordner, Platzhalter der Bibliothek dahinter.
    t.pruefe(&[
        ids::ONBOARDING_DIALOG,
        ids::ONBOARDING_NEXT,
        ids::ONBOARDING_SKIP,
        ids::ONBOARDING_FOLDER_PATH,
        ids::ONBOARDING_FOLDER_CHOOSE,
        ids::CATALOG_AWAIT_FOLDER,
    ]);
    by_test_id(&t.h, ids::ONBOARDING_FOLDER_CHOOSE).click();
    t.warte_id(ids::ONBOARDING_FOLDER_ERROR);
    t.pruefe(&[ids::ONBOARDING_FOLDER_ERROR]);
    by_test_id(&t.h, ids::ONBOARDING_FOLDER_CHOOSE).click();
    t.warte_id(ids::ONBOARDING_FOLDER_ADOPT);
    t.pruefe(&[ids::ONBOARDING_FOLDER_ADOPT]);
    by_test_id(&t.h, ids::ONBOARDING_NEXT).click();
    for _ in 0..6 {
        t.step();
    }
    assert_eq!(opener.calls().len(), 1);
    // Seite 2 bis 4 wie in N10.
    t.pruefe(&[ids::ONBOARDING_CATALOG_PATH]);
    by_test_id(&t.h, ids::ONBOARDING_NEXT).click();
    for _ in 0..6 {
        t.step();
    }
    t.pruefe(&[ids::ONBOARDING_BACK, ids::ONBOARDING_ADD_FOLDER]);
    by_test_id(&t.h, ids::ONBOARDING_NEXT).click();
    for _ in 0..6 {
        t.step();
    }
    t.pruefe(&[ids::ONBOARDING_FINISH, ids::ONBOARDING_UPDATE_CHECK]);
}

/// N11: Rueckfrage „Neuen, leeren Katalog anlegen?“ nach „Anderen Ordner
/// wählen …“ auf der Seite „nicht erreichbar“.
#[test]
fn ids_katalog_neu_rueckfrage() {
    use lumen_catalog::{CatalogEvent, OpenError};
    let dir = TempDir::new("ids-katalog-neu");
    let basis = std::fs::canonicalize(dir.path()).unwrap();
    let dialog = LumenOrdnerDialog::default();
    dialog.0.lock().unwrap().push_back(basis.join("neu"));
    let fake = common::fake_catalog::FakeCatalog::new();
    let opener = common::fake_catalog::FakeCatalogOpener::new(fake.clone());
    let port = std::cell::RefCell::new(Some(fake.port()));
    let mut t = app_mit(|deps, _| {
        deps.catalog = port.borrow_mut().take();
        deps.catalog_opener = Some(opener.boxed());
        deps.roots = Some(lumen_sidecar::app_dirs::StorageRoots {
            data_dir: basis.join("weg"),
            cache_dir: basis.join("weg/cache"),
            data_source: lumen_sidecar::app_dirs::RootSource::Setting,
            cache_source: lumen_sidecar::app_dirs::RootSource::Setting,
        });
        deps.file_dialog = Some(Box::new(dialog));
        deps.volumes = Some(fest_volumes());
    });
    fake.push(CatalogEvent::OpenFailed(OpenError::Missing {
        dir: basis.join("weg"),
    }));
    t.step();
    t.step();
    by_test_id(&t.h, ids::CATALOG_MISSING_CHOOSE).click();
    t.warte_id(ids::CATALOG_NEW_CONFIRM);
    t.pruefe(&[ids::CATALOG_NEW_CONFIRM, ids::CATALOG_NEW_CANCEL]);
}

/// N11 Task 5: Dialoge von „Lumen-Ordner verschieben …“ (warten, Fehler,
/// Rueckfrage, Fortschritt) und der Hinweis auf die alten Daten.
#[test]
fn ids_verschieben() {
    use lumen_catalog::{Catalog, CatalogEvent, CatalogPaths, OpenMode};
    use lumen_sidecar::app_dirs::{RootSource, StorageRoots};
    let dir = TempDir::new("ids-verschieben");
    let basis = std::fs::canonicalize(dir.path()).unwrap();
    let alt = basis.join("alt");
    let kat = Catalog::open_with_mode(
        CatalogPaths {
            data_dir: alt.clone(),
            cache_dir: alt.join("cache"),
        },
        OpenMode::CreateIfMissing,
        Arc::new(|| {}),
    );
    let bis = Instant::now() + Duration::from_secs(20);
    while !kat
        .poll()
        .iter()
        .any(|e| matches!(e, CatalogEvent::Opened(_)))
    {
        assert!(Instant::now() < bis, "Katalog oeffnet nicht");
        std::thread::sleep(Duration::from_millis(2));
    }
    kat.shutdown();
    let voll = basis.join("voll");
    std::fs::create_dir_all(&voll).unwrap();
    std::fs::write(voll.join("x.txt"), b"x").unwrap();
    let einstellungen = basis.join("settings.toml");
    std::fs::write(&einstellungen, "[onboarding]\ndone = true\n").unwrap();
    let app_fuer = |daten: &Path, settings: &Path| {
        let dialog = LumenOrdnerDialog::default();
        let export = common::fake_export::FakeExport::default();
        let fake = common::fake_catalog::FakeCatalog::new();
        let opener = common::fake_catalog::FakeCatalogOpener::new(fake.clone());
        let port = std::cell::RefCell::new(Some(fake.port()));
        let (d, e) = (dialog.clone(), export.clone());
        let mut t = app_mit(|deps, _| {
            deps.catalog = port.borrow_mut().take();
            deps.catalog_opener = Some(opener.boxed());
            deps.roots = Some(StorageRoots {
                data_dir: daten.to_path_buf(),
                cache_dir: daten.join("cache"),
                data_source: RootSource::Setting,
                cache_source: RootSource::Setting,
            });
            deps.settings_path = Some(settings.to_path_buf());
            deps.file_dialog = Some(Box::new(d));
            deps.export = Some(Box::new(e));
            deps.volumes = Some(fest_volumes());
        });
        fake.push(geoeffnet());
        t.step();
        t.step();
        (t, dialog, export)
    };
    let (mut t, dialog, export) = app_fuer(&alt, &einstellungen);
    // Laufender Export: bitte warten.
    export.set_running(true);
    t.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).unwrap();
    t.warte_id(ids::MOVE_BUSY);
    t.pruefe(&[ids::MOVE_BUSY, ids::MOVE_CLOSE]);
    by_test_id(&t.h, ids::MOVE_CLOSE).click();
    t.step();
    t.step();
    assert_eq!(t.app().__move_view(), None);
    export.set_running(false);
    // Ordner mit fremder Datei: Fehler.
    dialog.0.lock().unwrap().push_back(voll);
    t.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).unwrap();
    t.warte_id(ids::MOVE_ERROR);
    t.pruefe(&[ids::MOVE_ERROR, ids::MOVE_CLOSE]);
    by_test_id(&t.h, ids::MOVE_CLOSE).click();
    t.step();
    t.step();
    assert_eq!(t.app().__move_view(), None);
    // Rueckfrage, dann Fortschritt (angehalten) und Abbrechen.
    dialog.0.lock().unwrap().push_back(basis.join("neu"));
    t.app().__hold_move_copy(true);
    t.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).unwrap();
    t.warte_id(ids::MOVE_CONFIRM);
    t.pruefe(&[
        ids::MOVE_CONFIRM,
        ids::MOVE_CONFIRM_YES,
        ids::MOVE_CONFIRM_NO,
    ]);
    by_test_id(&t.h, ids::MOVE_CONFIRM_YES).click();
    t.warte_id(ids::MOVE_PROGRESS);
    t.pruefe(&[ids::MOVE_PROGRESS, ids::MOVE_CANCEL]);
    by_test_id(&t.h, ids::MOVE_CANCEL).click();
    let bis = Instant::now() + Duration::from_secs(60);
    while t.app().__move_view().is_some() {
        assert!(Instant::now() < bis, "Abbruch haengt");
        std::thread::sleep(Duration::from_millis(2));
        t.step();
    }
    drop(t);
    // Nach dem Neustart: Hinweis auf die alten Daten.
    let neu_einst = basis.join("neu-settings.toml");
    std::fs::write(
        &neu_einst,
        format!(
            "[onboarding]\ndone = true\n[storage]\ndir = {}\nmoved_from = {}\n",
            common::toml_pfad(&basis.join("neu2")),
            common::toml_pfad(&alt)
        ),
    )
    .unwrap();
    let (mut t, _, _) = app_fuer(&basis.join("neu2"), &neu_einst);
    t.warte_id(ids::MOVE_OLD_DATA);
    t.pruefe(&[
        ids::MOVE_OLD_DATA,
        ids::MOVE_OLD_DATA_DELETE,
        ids::MOVE_OLD_DATA_CLOSE,
    ]);
}

/// App mit `FakeCatalog` (N6): Bibliothek als Startansicht.
fn app_mit_katalog() -> (T, common::fake_catalog::FakeCatalog) {
    let fake = common::fake_catalog::FakeCatalog::new();
    let port = std::cell::RefCell::new(Some(fake.port()));
    let t = app_mit(|deps, _| deps.catalog = port.borrow_mut().take());
    (t, fake)
}

fn geoeffnet() -> lumen_catalog::CatalogEvent {
    lumen_catalog::CatalogEvent::Opened(lumen_catalog::db::OpenInfo {
        catalog_uuid: "u".into(),
        created: true,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

#[test]
fn ids_bibliothek() {
    let (mut t, fake) = app_mit_katalog();
    t.step();
    t.pruefe(&[ids::VIEW_LIBRARY, ids::VIEW_EDITOR, ids::LIBRARY_LOADING]);
    fake.push(geoeffnet());
    t.step();
    t.step();
    t.pruefe(&[ids::VIEW_LIBRARY, ids::VIEW_EDITOR, ids::LIBRARY_HEADING]);
}

#[test]
fn ids_raster_liste() {
    use lumen_catalog::CatalogEvent;
    use lumen_catalog::query::QueryResult;
    let (mut t, fake) = app_mit_katalog();
    t.step();
    fake.push(geoeffnet());
    t.step();
    let generation = fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            common::fake_catalog::Call::Query(_, g) => Some(*g),
            _ => None,
        })
        .unwrap();
    fake.push(CatalogEvent::QueryDone(QueryResult {
        generation,
        ids: vec![lumen_catalog::ImageId(1), lumen_catalog::ImageId(2)],
        filtered_total: 2,
        source_total: 2,
        hidden_last_import: 0,
    }));
    // Fehlgeschlagene Meta-Aenderung: Fehlerzeile und Ansage.
    fake.push(CatalogEvent::MetaDone {
        req: 1,
        result: Err("x".into()),
    });
    t.step();
    t.step();
    t.pruefe(&[ids::IMAGE_GRID, ids::LIBRARY_ANNOUNCE, ids::LIBRARY_ERROR]);
    t.h.state_mut()
        .update_settings(|s| s.library.view = lumen_core::library::view_prefs::LibraryView::List);
    t.step();
    t.step();
    t.pruefe(&[ids::IMAGE_LIST]);
}

#[test]
fn ids_katalog_seiten() {
    use lumen_catalog::{CatalogEvent, OpenError};
    let faelle: [(OpenError, &[&str]); 7] = [
        (OpenError::Locked, &[ids::CATALOG_LOCKED, ids::CATALOG_QUIT]),
        (
            OpenError::Missing {
                dir: "/mnt/weg/Lumen".into(),
            },
            &[
                ids::CATALOG_MISSING,
                ids::CATALOG_MISSING_RETRY,
                ids::CATALOG_MISSING_CHOOSE,
                ids::CATALOG_QUIT,
            ],
        ),
        (
            OpenError::Newer { found: 2, known: 1 },
            &[ids::CATALOG_NEWER],
        ),
        (OpenError::Foreign, &[ids::CATALOG_FOREIGN]),
        (
            OpenError::Migration {
                step: 2,
                backup: "/d/backups/catalog-v1-20261205-101500.sqlite".into(),
                cause: "x".into(),
            },
            &[ids::CATALOG_MIGRATION_FAILED],
        ),
        (
            OpenError::Io("Zugriff verweigert".into()),
            &[ids::CATALOG_OPEN_FAILED],
        ),
        (
            OpenError::Corrupt {
                backup: Some("/d/backups/catalog-v1-20261205-101500.sqlite".into()),
            },
            &[
                ids::CATALOG_CORRUPT,
                ids::CATALOG_RESTORE_BACKUP,
                ids::CATALOG_RECREATE,
            ],
        ),
    ];
    for (fehler, liste) in faelle {
        let (mut t, fake) = app_mit_katalog();
        fake.push(CatalogEvent::OpenFailed(fehler));
        t.step();
        t.step();
        t.pruefe(liste);
    }
}

#[test]
fn ids_neustart() {
    let mut t = app_mit(|deps, _| deps.restarted = Some(1));
    t.step();
    t.pruefe(NEUSTART);
}

#[test]
fn ids_software() {
    let mut t = app_mit(|_, h| {
        h.set_adapter(lumen_gpu::AdapterSummary {
            name: "Microsoft Basic Render Driver".into(),
            device_type: wgpu::DeviceType::Cpu,
            backend: wgpu::Backend::Dx12,
            software: true,
        })
    });
    t.step();
    t.pruefe(SOFTWARE);
}

/// R2-APPEDITOR-3: nicht lesbare `settings.toml` (hier ein Ordner, auch
/// als root nicht lesbar) zeigt einen Hinweis in der UI.
#[test]
fn ids_einstellungen_unlesbar() {
    let d = TempDir::new("ids-einstellungen");
    let p = d.join("settings.toml");
    std::fs::create_dir_all(&p).unwrap();
    let mut t = app_mit(|deps, _| deps.settings_path = Some(p.clone()));
    t.step();
    t.pruefe(EINSTELLUNGEN);
}

/// N10 Task 5: Hinweis auf eine neue Version (Banner + Knopf).
#[test]
fn ids_update_hinweis() {
    let net = common::fake_net::FakeNet::new();
    let port = net.clone();
    let mut t = app_mit(|deps, _| deps.net = Some(port.port()));
    t.app().dispatch(cmd::HELP_CHECK_UPDATE).unwrap();
    t.step();
    t.step();
    let (request_id, _) = net
        .letzte(|r| matches!(r, lumen_net::NetRequest::Releases))
        .expect("Abruf gesendet");
    net.push(lumen_net::NetEvent::Releases {
        request_id,
        result: Ok(lumen_net::Releases {
            version: lumen_net::__semver::Version::new(9, 9, 9),
            date: "2026-12-20".into(),
            files: Vec::new(),
        }),
    });
    for _ in 0..4 {
        t.step();
    }
    t.pruefe(UPDATE);
}

#[test]
fn ids_beenden() {
    let d = ordner("beenden", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.warte("Fingerabdruck und Ende", |a| {
        a.session()
            .is_some_and(|s| s.fingerprint.is_some() && s.finished)
    });
    t.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    t.step();
    // Ordner weg: das Schreiben beim Beenden scheitert.
    std::fs::remove_dir_all(d.path()).unwrap();
    t.app().dispatch(cmd::FILE_QUIT).unwrap();
    t.warte("Dialog", |a| a.quit_dialog().is_some());
    t.step();
    t.pruefe(BEENDEN);
}

/// Maskenliste, Lokal-Panel und lokale Regler beider Arten.
#[test]
fn ids_masken() {
    use lumen_core::mask::{LocalAdjKey, MaskKind};
    let d = ordner("masken", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    let verlauf = t.app().add_mask(MaskKind::Linear).unwrap();
    t.app().add_mask(MaskKind::Radial).unwrap();
    t.app().select_mask(Some(&verlauf));
    t.ruhe();
    let regler = |k: MaskKind| -> Vec<String> {
        LocalAdjKey::ALL
            .map(Some)
            .into_iter()
            .chain([None])
            .map(|key| ids::local_slider(k, key))
            .collect()
    };
    let mut alle: Vec<String> = MASKEN_VERLAUF.iter().map(|s| s.to_string()).collect();
    alle.extend(regler(MaskKind::Linear));
    for i in 0..2 {
        alle.push(ids::mask_list_item(i));
        alle.push(ids::mask_list_delete(i));
    }
    t.pruefe(&alle);
    t.app().dispatch(cmd::MASK_ADD_RADIAL).unwrap();
    t.ruhe();
    let mut alle: Vec<String> = MASKEN_RADIAL.iter().map(|s| s.to_string()).collect();
    alle.extend(regler(MaskKind::Radial));
    t.pruefe(&alle);
}

/// Crop-Overlay mit Flaeche und acht Griffen (Task 15).
#[test]
fn ids_crop() {
    use lumen_core::transform::CropHandle;
    let d = ordner("crop", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.ruhe();
    let mut alle: Vec<String> = CROP.iter().map(|s| s.to_string()).collect();
    alle.extend(CropHandle::ALL.into_iter().map(ids::crop_handle));
    t.pruefe(&alle);
}

/// Plan Task 13: jede neue N4-ID der Werkzeugleiste und die Ansage-Region
/// stehen im AccessKit-Baum und tragen einen Namen; die Ansage ist `Polite`.
#[test]
fn alle_neuen_ids_mit_label() {
    let d = ordner("n4", &["a.jpg"]);
    let mut t = app();
    t.app().open(d.join("a.jpg"));
    t.warte_offen(&d.join("a.jpg"));
    t.ruhe();
    t.pruefe(N4_LEISTE);
    t.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE).unwrap();
    t.step();
    t.step();
    t.pruefe(ANSAGE);
    t.pruefe(N4_LEISTE);
    assert_eq!(
        by_test_id(&t.h, ids::EDITOR_ANNOUNCE)
            .accesskit_node()
            .live(),
        egui::accesskit::Live::Polite
    );
    t.app().dispatch(cmd::MASK_ADD_RADIAL).unwrap();
    t.step();
    t.step();
    t.pruefe(ANSAGE);
}

// ----- N6 Task 15: Leisten, Zustaende, Dialoge, Eindeutigkeit, Web-IDs -----

/// Bibliothek mit Katalog, geoeffnet, Abfrage mit `n` Bildern beantwortet.
fn bibliothek_offen(
    n: i64,
    f: impl FnOnce(&mut AppDeps<FakeRenderer>),
) -> (T, common::fake_catalog::FakeCatalog) {
    let fake = common::fake_catalog::FakeCatalog::new();
    let port = std::cell::RefCell::new(Some(fake.port()));
    let mut t = app_mit(|deps, _| {
        deps.catalog = port.borrow_mut().take();
        f(deps);
    });
    t.step();
    fake.push(geoeffnet());
    t.step();
    antworte(&mut t, &fake, n, 0);
    (t, fake)
}

fn letzte_generation(fake: &common::fake_catalog::FakeCatalog) -> u64 {
    fake.calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            common::fake_catalog::Call::Query(_, g) => Some(*g),
            _ => None,
        })
        .unwrap()
}

fn antworte(t: &mut T, fake: &common::fake_catalog::FakeCatalog, n: i64, versteckt: usize) {
    use lumen_catalog::CatalogEvent;
    use lumen_catalog::query::QueryResult;
    fake.push(CatalogEvent::QueryDone(QueryResult {
        generation: letzte_generation(fake),
        ids: (1..=n).map(lumen_catalog::ImageId).collect(),
        filtered_total: n as usize,
        source_total: n as usize,
        hidden_last_import: versteckt,
    }));
    t.step();
    t.step();
}

fn karte(fake: &common::fake_catalog::FakeCatalog) {
    fake.push(lumen_catalog::CatalogEvent::CardDetected(
        lumen_catalog::CardInfo {
            id: lumen_catalog::CardId("k".into()),
            label: "NIKON".into(),
            root: "/media/karte".into(),
        },
    ));
}

#[test]
fn ids_leisten() {
    use lumen_catalog::{CatalogEvent, ImportId, JobId, JobKind, JobProgress, JobSummary};
    let (mut t, fake) = bibliothek_offen(3, |_| {});
    fake.push(CatalogEvent::SourceCounts {
        all: 3,
        last_import: Some((ImportId(1), 3)),
        missing: 1,
    });
    fake.push(CatalogEvent::Job(JobProgress {
        job: JobId(1),
        kind: JobKind::Import,
        label: "Import „Fotos“".into(),
        phase: 1,
        done: 1,
        total: 3,
        failed: 0,
        cancellable: true,
    }));
    fake.push(CatalogEvent::JobDone {
        job: JobId(2),
        kind: JobKind::Import,
        summary: JobSummary {
            import_id: Some(ImportId(1)),
            added: 3,
            ..JobSummary::default()
        },
    });
    t.step();
    t.step();
    // Filter aktiv (Reset sichtbar), Antwort mit ausgeblendeten Bildern.
    t.app().update_settings(|s| s.library.filter.min_rating = 1);
    t.app().library_requery();
    antworte(&mut t, &fake, 3, 2);
    t.app().dispatch(cmd::LIBRARY_SELECT_ALL).unwrap();
    t.step();
    t.step();
    t.pruefe(LEISTEN);
}

#[test]
fn ids_zustaende() {
    use lumen_catalog::CatalogEvent;
    let (mut t, fake) = bibliothek_offen(0, |_| {});
    karte(&fake);
    t.step();
    t.step();
    t.pruefe(&[
        ids::LIBRARY_EMPTY,
        ids::LIBRARY_EMPTY_ADD_FOLDER,
        ids::LIBRARY_EMPTY_CARD,
    ]);
    // Quelle leer: Katalog hat Bilder.
    fake.push(CatalogEvent::SourceCounts {
        all: 4,
        last_import: None,
        missing: 0,
    });
    t.step();
    t.step();
    t.pruefe(&[ids::LIBRARY_SOURCE_EMPTY]);
    // Filter ohne Treffer.
    t.app().update_settings(|s| s.library.filter.min_rating = 5);
    t.app().library_requery();
    antworte(&mut t, &fake, 0, 0);
    t.pruefe(&[ids::LIBRARY_FILTER_EMPTY, ids::LIBRARY_FILTER_EMPTY_RESET]);
    // Ladefehler.
    t.app().library_requery();
    fake.push(CatalogEvent::QueryFailed {
        generation: letzte_generation(&fake),
        msg: "x".into(),
    });
    t.step();
    t.step();
    t.pruefe(&[ids::LIBRARY_RETRY]);
}

/// Ordnerdialog mit fester Antwort.
struct OrdnerDialog(std::path::PathBuf);

impl lumen::app::FileDialogPort for OrdnerDialog {
    fn pick(
        &self,
        _start: Option<std::path::PathBuf>,
    ) -> Result<Option<std::path::PathBuf>, lumen::app::DialogMissing> {
        Ok(None)
    }
    fn pick_folder(
        &self,
        _start: Option<std::path::PathBuf>,
    ) -> Result<Option<std::path::PathBuf>, lumen::app::DialogMissing> {
        Ok(Some(self.0.clone()))
    }
}

#[test]
fn ids_watcher() {
    use lumen_catalog::CatalogEvent;
    let (mut t, fake) = bibliothek_offen(2, |_| {});
    fake.push(CatalogEvent::WatchLimit);
    t.step();
    t.step();
    t.pruefe(WATCHER);
}

#[test]
fn ids_xmp_haekchen() {
    let (mut t, _fake) = bibliothek_offen(2, |_| {});
    by_test_id(&t.h, Menu::Library.test_id()).click();
    t.step();
    t.step();
    t.pruefe(XMP);
}

#[test]
fn ids_kamera_import() {
    use lumen_catalog::{
        CardFile, CardGroup, CardId, CardInfo, CardScanResult, CatalogEvent, JobKind, JobProgress,
        JobSummary,
    };
    let (mut t, fake) = bibliothek_offen(2, |d| {
        d.file_dialog = Some(Box::new(OrdnerDialog("/media/karte/DCIM".into())));
    });
    let k = CardInfo {
        id: CardId("k".into()),
        label: "NIKON".into(),
        root: "/media/karte".into(),
    };
    fake.push(CatalogEvent::CardDetected(k.clone()));
    t.step();
    t.step();
    t.pruefe(&[
        ids::CARD_DETECTED,
        ids::CARD_DETECTED_IMPORT,
        ids::CARD_DISMISS,
    ]);
    t.pruefe(&[ids::source_card(0)]);
    by_test_id(&t.h, ids::CARD_DETECTED_IMPORT).click();
    t.warte("Dialog", |a| a.library().card_dialog().is_some());
    let job = fake.last_job();
    fake.push(CatalogEvent::Job(JobProgress {
        job,
        kind: JobKind::CardScan,
        label: "x".into(),
        phase: 1,
        done: 1,
        total: 2,
        failed: 0,
        cancellable: true,
    }));
    t.step();
    t.step();
    t.pruefe(&[
        ids::CARD_IMPORT_DIALOG,
        ids::CARD_HEADER,
        ids::CARD_TARGET,
        ids::CARD_TARGET_CHANGE,
        ids::CARD_SCAN_PROGRESS,
        ids::CARD_IMPORT_START,
        ids::CARD_IMPORT_CANCEL,
    ]);
    let datei = CardFile {
        rel: "DCIM/100NIKON/A.NEF".into(),
        name: "A.NEF".into(),
        size: 2_000_000_000,
        mtime_ns: 0,
        captured_at: None,
    };
    fake.push(CatalogEvent::CardScan {
        job,
        result: Box::new(CardScanResult {
            card: k,
            groups: vec![CardGroup {
                date: (2026, 12, 4),
                files: vec![datei],
                bytes: 2_000_000_000,
                likely_present: false,
                from_mtime: 0,
            }],
            other_files: 3,
            total_bytes: 2_000_000_000,
            free_at_target: Some(1_000_000_000),
        }),
    });
    fake.push(CatalogEvent::JobDone {
        job,
        kind: JobKind::CardScan,
        summary: JobSummary::default(),
    });
    t.step();
    t.step();
    t.pruefe(&[
        ids::CARD_GROUP_ALL,
        ids::CARD_SELECTION,
        ids::CARD_SPACE_WARNING,
        ids::CARD_OTHER_FILES,
    ]);
    t.pruefe(&[ids::card_group("2026-12-04")]);
    // Ziel auf der Karte (A47).
    by_test_id(&t.h, ids::CARD_TARGET_CHANGE).click();
    t.warte("Hinweis", |a| {
        a.library().card_dialog().is_some_and(|d| d.target_on_card)
    });
    t.step();
    t.pruefe(&[ids::CARD_TARGET_PROBLEM]);
}

#[test]
fn ids_bibliothek_dialoge() {
    use lumen_catalog::{CatalogEvent, ImportId, JobId, JobKind, JobSummary};
    let (mut t, fake) = bibliothek_offen(2, |d| {
        d.file_dialog = Some(Box::new(OrdnerDialog("/media/karte/DCIM".into())));
    });
    // Import mit Fehlern.
    let mut s = JobSummary {
        import_id: Some(ImportId(1)),
        added: 1,
        failed: 1,
        ..JobSummary::default()
    };
    s.errors.push(("/fotos/x.NEF".into(), "kaputt".into()));
    fake.push(CatalogEvent::JobDone {
        job: JobId(1),
        kind: JobKind::Import,
        summary: s,
    });
    t.step();
    t.step();
    t.pruefe(&[ids::IMPORT_RESULT, ids::IMPORT_RESULT_CLOSE]);
    by_test_id(&t.h, ids::IMPORT_RESULT_CLOSE).click();
    t.step();
    t.step();
    // Karten-Hinweis.
    karte(&fake);
    t.step();
    t.app().dispatch(cmd::IMPORT_ADD_FOLDER).unwrap();
    t.warte("Hinweis", |a| a.library().dialog().is_some());
    t.step();
    t.step();
    t.pruefe(&[
        ids::IMPORT_CARD_HINT,
        ids::IMPORT_CARD_HINT_LINK,
        ids::IMPORT_CARD_HINT_COPY,
    ]);
    t.app().dispatch(cmd::ESCAPE).unwrap();
    t.step();
    t.step();
    // Stapel-Entfernen.
    t.app().dispatch(cmd::LIBRARY_SELECT_ALL).unwrap();
    t.app().dispatch(cmd::LIBRARY_REMOVE_SELECTED).unwrap();
    t.step();
    t.step();
    t.pruefe(&[
        ids::REMOVE_SELECTED_DIALOG,
        ids::REMOVE_SELECTED_CONFIRM,
        ids::REMOVE_SELECTED_CANCEL,
    ]);
}

/// Alle IDs aus `ids.rs` (statisch und erzeugt mit Beispielwert).
fn alle_ids() -> Vec<String> {
    let mut v: Vec<String> = ids::all_static().iter().map(|s| s.to_string()).collect();
    v.extend(ids::library_generated_examples());
    v
}

#[test]
fn ids_paarweise_verschieden() {
    let mut gesehen = BTreeSet::new();
    for id in alle_ids() {
        assert!(gesehen.insert(id.clone()), "{id} doppelt");
    }
}

/// Spec-Liste „Übernommen aus dem Web“ (Backtick-IDs bis zum Punkt).
fn spec_web_ids() -> Vec<String> {
    let spec = std::fs::read_to_string(
        common::repo_root().join("docs/superpowers/specs/2026-12-05-n6-catalog-design.md"),
    )
    .unwrap();
    let start = spec
        .find("- Übernommen aus dem Web:")
        .expect("Liste fehlt in der Spec");
    let rest = &spec[start..];
    let ende = rest.find("- Desktop-neu").expect("Ende der Liste");
    rest[..ende]
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// Passt die Web-Vorlage (`${…}` = beliebiger nicht leerer Teil) auf `s`?
fn vorlage_passt(vorlage: &str, s: &str) -> bool {
    match vorlage.find("${") {
        None => vorlage == s,
        Some(i) => {
            let Some(fest) = s.strip_prefix(&vorlage[..i]) else {
                return false;
            };
            let nach = vorlage[i..].find('}').map_or(vorlage.len(), |j| i + j + 1);
            let rest = &vorlage[nach..];
            // Mindestens ein Zeichen fuer den Platzhalter.
            (1..=fest.len()).any(|k| fest.is_char_boundary(k) && vorlage_passt(rest, &fest[k..]))
        }
    }
}

#[test]
fn web_ids_in_ids_rs() {
    let fixture = std::fs::read_to_string(
        common::repo_root().join("desktop/app/lumen/tests/fixtures/web-testids.txt"),
    )
    .unwrap();
    let web: Vec<&str> = fixture.lines().filter(|l| !l.is_empty()).collect();
    let alle = alle_ids();
    let liste = spec_web_ids();
    assert!(liste.len() > 30, "Spec-Liste zu kurz: {liste:?}");
    for spec_id in &liste {
        // `{id}` -> 7, `*` = beliebiger Rest.
        let beispiel = spec_id.replace("{id}", "7");
        let (praefix, stern) = match beispiel.strip_suffix('*') {
            Some(p) => (p.to_owned(), true),
            None => (beispiel.clone(), false),
        };
        let treffer: Vec<&String> = alle
            .iter()
            .filter(|i| {
                if stern {
                    i.starts_with(&praefix)
                } else {
                    **i == praefix
                }
            })
            .collect();
        assert!(!treffer.is_empty(), "{spec_id}: nicht in ids.rs");
        assert!(
            treffer
                .iter()
                .any(|i| web.iter().any(|w| vorlage_passt(w, i))),
            "{spec_id}: nicht in web-testids.txt (Web hat die ID nicht mehr?)"
        );
    }
}

#[test]
fn startzustand_mit_karte_ohne_doppelte_ids() {
    use lumen_catalog::{CatalogEvent, FolderId, FolderNode, ImportId, VolumeId};
    let (mut t, fake) = bibliothek_offen(4, |_| {});
    karte(&fake);
    fake.push(CatalogEvent::SourceCounts {
        all: 4,
        last_import: Some((ImportId(1), 4)),
        missing: 1,
    });
    fake.push(CatalogEvent::Folders(vec![FolderNode {
        id: FolderId(1),
        parent: None,
        volume_id: VolumeId(1),
        rel_path: String::new(),
        abs_path: "/fotos".into(),
        name: "Fotos".into(),
        count_recursive: 4,
        is_root: true,
        offline: false,
    }]));
    t.step();
    t.step();
    t.app().dispatch(cmd::LIBRARY_SELECT_ALL).unwrap();
    t.step();
    t.step();
    use egui_kittest::kittest::Queryable as _;
    let mut gesehen: HashMap<String, usize> = HashMap::new();
    for n in
        t.h.query_all(egui_kittest::kittest::by().predicate(|n| n.author_id().is_some()))
    {
        *gesehen
            .entry(n.accesskit_node().author_id().unwrap().to_owned())
            .or_default() += 1;
    }
    let doppelt: Vec<_> = gesehen.iter().filter(|(_, n)| **n > 1).collect();
    assert!(doppelt.is_empty(), "doppelte Test-IDs: {doppelt:?}");
    assert!(gesehen.contains_key(ids::CARD_IMPORT_OPEN));
}

#[test]
fn vorlage_passt_beispiele() {
    assert!(vorlage_passt("${tid}-label-bar", "tile-7-label-bar"));
    assert!(vorlage_passt("library-view-${value}", "library-view-grid"));
    assert!(vorlage_passt("${testId}-star-${n}", "batch-star-1"));
    assert!(!vorlage_passt("${testId}-star-${n}", "batch-star-"));
    assert!(vorlage_passt("filter-flag", "filter-flag"));
    assert!(!vorlage_passt("image-tile-${img.id}", "image-tile-"));
}
