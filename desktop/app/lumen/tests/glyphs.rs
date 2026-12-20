//! Tofu im CI: jedes Zeichen der UI-Texte muss in den eingebetteten Schriften
//! stehen, und egui-eigene Widgets brauchen keinen Emoji-Glyphen (Spec
//! „Schriften, Umlaute, Symbole“).

use std::panic::{AssertUnwindSafe, catch_unwind};

use egui::{Context, FontFamily, FontId, MissingGlyphPolicy, RawInput};
use lumen::commands::{CommandBus, CommandEnv};
use lumen::library::meta_controls;
use lumen::session::{Banner, BannerAction, BannerKind, banner_cmd};
use lumen::ui::ids;
use lumen::{fonts, strings, ui};
use lumen_core::adjustments::{ADJUSTMENTS, DESKTOP_ADJUSTMENTS};
use lumen_core::editor::keys::{
    RESERVED, Scope, compare_help_rows, library_help_rows, shortcut_table,
};
use lumen_core::library::meta::{ColorLabel, ImageFlag, MAX_RATING, rating_text};

/// Symbole und Satzzeichen, die N3/N6 brauchen (Sterne, Markierung, Ablehnen,
/// Schliessen) bzw. die typografischen Zeichen der Texte. ↶ ↷ zeichnet die
/// Werkzeugleiste als Form (Ruling Task 11), daher nicht hier.
const ZEICHEN_EXTRA: &str = "★☆⚑✖✕…–„“‚‘·×";

/// Zeichen der N4-Texte (Spec „Barrierefreiheit und Test-IDs“): ✕ an den
/// Loeschknoepfen der Maskenliste, · als Trenner, ° am Begradigen, ± in
/// Wertetexten.
const ZEICHEN_N4: &str = "✕·°±";

/// Ein Frame ohne Renderer: die Texturaenderungen werden verworfen (sonst
/// meldet epaint beim Drop nicht angewandte Deltas).
fn lauf(ctx: &Context, f: impl FnMut(&mut egui::Ui)) {
    let mut out = ctx.run_ui(RawInput::default(), f);
    out.textures_delta.clear();
}

fn kontext() -> Context {
    let ctx = Context::default();
    ctx.set_fonts(fonts::font_definitions());
    lauf(&ctx, |_| {});
    ctx
}

fn familien() -> [FontFamily; 3] {
    [
        FontFamily::Proportional,
        FontFamily::Monospace,
        FontFamily::Name(fonts::SEMIBOLD.into()),
    ]
}

/// Alle Texte, die die App zeigt: `strings`, Test-IDs, Reglerdefinitionen und
/// die Hilfe-Tabelle aus der Tastenbelegung.
fn texte() -> Vec<String> {
    let mut t: Vec<String> = strings::all().iter().map(|s| s.to_string()).collect();
    t.extend(ids::all_static().iter().map(|s| s.to_string()));
    for d in ADJUSTMENTS.iter().chain(DESKTOP_ADJUSTMENTS.iter()) {
        t.push(d.label.to_string());
        t.push(d.tooltip.to_string());
        t.push(d.group.label().to_string());
    }
    // N6: Hilfe-Tabellen beider Ansichten (Familienzeilen mit Halbgeviertstrich).
    for view in [Scope::Editor, Scope::Library] {
        for r in shortcut_table(view) {
            t.push(r.keys);
            t.push(r.condition.to_string());
        }
    }
    // N7: Abschnitte „Bibliothek“ (Web-Zeilen mit Pfeilen) und „Vergleich“.
    for r in library_help_rows().into_iter().chain(compare_help_rows()) {
        t.push(r.keys);
        t.push(r.condition.to_string());
    }
    for (_, chord, grund) in RESERVED {
        t.push(chord.label_de());
        t.push(grund.to_string());
    }
    // N6 Bibliothek: Namen aus lumen-core (Farblabel, Markierung, Sterne).
    for l in ColorLabel::ALL {
        t.push(l.name().to_string());
    }
    for f in [ImageFlag::None, ImageFlag::Pick, ImageFlag::Reject] {
        t.push(f.name().to_string());
    }
    for n in 0..=MAX_RATING {
        t.push(rating_text(n));
    }
    t.push(ZEICHEN_EXTRA.to_string());
    t.push(ZEICHEN_N4.to_string());
    t
}

/// N6 Bibliothek (ab Task 13): die Texte der Bibliotheks-Tasks stehen in
/// `strings` und damit im Glyphentest; ★ ☆ ⚑ ✖ haben Glyphen in jeder Familie.
#[test]
fn texte_n6_bibliothek() {
    let t = texte();
    for s in [
        // Task 13: Meta-Steuerung.
        strings::META_RATING_GROUP,
        strings::META_STAR_FILLED,
        strings::META_STAR_EMPTY,
        strings::META_STAR_AGAIN_SUFFIX,
        strings::META_STAR_CLEAR,
        strings::META_LABEL_TRIGGER_PREFIX,
        strings::META_LABEL_TRIGGER_NONE,
        strings::META_LABEL_TOOLTIP_PREFIX,
        strings::META_LABEL_CHOOSE,
        strings::META_LABEL_NONE,
        strings::META_FLAG_GROUP,
        strings::META_FLAG_GLYPH,
        strings::META_REJECT_GLYPH,
        strings::META_PICK_TOOLTIP,
        strings::META_REJECT_TOOLTIP,
        strings::META_UNFLAG,
        // Task 14: Raster und Liste.
        strings::LIBRARY_GRID_LABEL,
        strings::QUOTE_OPEN,
        strings::IMAGE_SELECT_SUFFIX,
        strings::IMAGE_EDIT_COMPACT,
        strings::IMAGE_EDIT_NAME_SUFFIX,
        strings::IMAGE_EDIT_FULL,
        strings::IMAGE_DELETE,
        strings::IMAGE_DELETE_NAME_SUFFIX,
        strings::BADGE_MISSING,
        strings::BADGE_OFFLINE,
        strings::BADGE_STALE,
        strings::BADGE_SIDECAR_NEWER,
        strings::BADGE_SIDECAR_UNREADABLE,
        strings::BADGE_FORMAT_UNKNOWN,
        strings::BADGE_UNREADABLE,
        strings::BADGE_META_PENDING,
        strings::BADGE_HE,
        strings::META_SAVE_FAILED_PREFIX,
        strings::POSITION_PREFIX,
        strings::NO_VALUE,
        strings::LIST_SEP,
        strings::COMPRESSION_LOSSLESS,
        strings::COMPRESSION_HE_STAR,
        strings::CMD_LIBRARY_TOGGLE_SELECT,
        strings::CMD_LIBRARY_OPEN_EDITOR,
    ] {
        assert!(strings::all().contains(&s), "{s:?}");
        assert!(t.iter().any(|x| x == s), "{s:?}");
    }
    let ctx = kontext();
    for fam in familien() {
        let font_id = FontId::new(14.0, fam.clone());
        for c in "★☆⚑✖".chars() {
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font_id, c)),
                "{fam:?}: {c:?} (U+{:04X}) fehlt",
                c as u32
            );
        }
    }
}

#[test]
fn glyphen_n4() {
    let ctx = kontext();
    for fam in familien() {
        let font_id = FontId::new(14.0, fam.clone());
        for c in ZEICHEN_N4.chars() {
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font_id, c)),
                "{fam:?}: {c:?} (U+{:04X}) fehlt",
                c as u32
            );
        }
    }
    // Die N4-Texte der Werkzeugleiste und Ansagen stehen in `strings`.
    for s in [
        strings::TOOLBAR_CROP,
        strings::TOOLBAR_CROP_DONE,
        strings::TOOLBAR_CROP_TOOLTIP,
        strings::TOOLBAR_LINEAR_MASK,
        strings::TOOLBAR_LINEAR_MASK_TOOLTIP,
        strings::TOOLBAR_RADIAL_MASK,
        strings::TOOLBAR_RADIAL_MASK_TOOLTIP,
        strings::ANNOUNCE_CROP_ON,
        strings::ANNOUNCE_CROP_OFF,
    ] {
        assert!(strings::all().contains(&s), "{s:?}");
    }
}

/// N5: die Texte des Detail-Panels stehen in `strings`, die Desktop-Regler
/// in `DESKTOP_ADJUSTMENTS`; alle sind in `texte()` (Glyphentest).
#[test]
fn texte_n5() {
    let t = texte();
    for s in [
        strings::SECTION_DETAIL,
        strings::DETAIL_NOISE_HEADING,
        strings::NR_LUMA,
        strings::NR_LUMA_TOOLTIP,
    ] {
        assert!(strings::all().contains(&s), "{s:?}");
        assert!(t.iter().any(|x| x == s), "{s:?}");
    }
    for d in DESKTOP_ADJUSTMENTS.iter() {
        assert!(t.iter().any(|x| x == d.label), "{}", d.label);
        assert!(t.iter().any(|x| x == d.tooltip), "{}", d.tooltip);
    }
}

#[test]
fn alle_ui_texte_haben_glyphen() {
    let ctx = kontext();
    let texte = texte();
    assert!(texte.len() > 150, "zu wenige Texte: {}", texte.len());
    let mut fehlend = Vec::new();
    for fam in familien() {
        let font_id = FontId::new(14.0, fam.clone());
        for s in &texte {
            if ctx.fonts_mut(|f| f.has_glyphs(&font_id, s)) {
                continue;
            }
            for c in s.chars().filter(|c| !c.is_control()) {
                if !ctx.fonts_mut(|f| f.has_glyph(&font_id, c)) {
                    fehlend.push(format!("{fam:?}: {c:?} (U+{:04X}) in {s:?}", c as u32));
                }
            }
        }
    }
    assert!(
        fehlend.is_empty(),
        "fehlende Glyphen:\n{}",
        fehlend.join("\n")
    );
}

/// Ein Durchlauf mit den egui-Widgets, die die App nutzt, plus Menueleiste,
/// allen Menueinhalten, dem Leerzustand, der Werkzeugleiste, allen Bannern
/// (mit Spinner, Knopf und ✕) und der Ablage-Hervorhebung.
fn widgets_zeichnen(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(strings::SECTION_LIGHT)
        .default_open(true)
        .show(ui, |ui| ui.label(strings::NOT_EDITABLE));
    egui::CollapsingHeader::new(strings::SECTION_COLOR)
        .default_open(false)
        .show(ui, |ui| ui.label(strings::SECTION_COLOR));
    let mut achse = 0usize;
    let namen = [
        strings::HSL_AXIS_HUE,
        strings::HSL_AXIS_SATURATION,
        strings::HSL_AXIS_LUMINANCE,
    ];
    egui::ComboBox::from_id_salt("achse")
        .selected_text(namen[achse])
        .show_ui(ui, |ui| {
            for (i, n) in namen.iter().enumerate() {
                ui.selectable_value(&mut achse, i, *n);
            }
        });
    let mut an = true;
    ui.checkbox(&mut an, strings::HELP_SINGLE_KEYS);
    let mut aus = false;
    ui.checkbox(&mut aus, strings::HELP_SINGLE_KEYS);
    let bus = CommandBus::builtin();
    let env = CommandEnv {
        editor: true,
        library: false,
        selection: 1,
        editable: true,
        mask_counts: [0; 2],
        card: false,
        export: true,
        surface: Default::default(),
        loupe_target: false,
        loupe_can_zoom: false,
        loupe_1to1: false,
        pair: false,
        has_presets: false,
        catalog: false,
        loaded_preset: false,
        batch_apply: false,
        batch_undo: false,
        move_lumen_folder: false,
        loupe_edit: false,
        sharpness_check: false,
    };
    let verlauf = ui::HistoryAvail {
        can_undo: true,
        can_redo: true,
    };
    let modell = ui::MenuModel::new(&bus, &env, verlauf);
    let _ = ui::menu_bar(ui, &modell);
    for m in ui::Menu::ALL {
        let _ = ui::menu_items(ui, m, &modell);
    }
    let _ = ui::empty_state(ui, true);
    let _ = ui::empty_state(ui, false);
    let flaeche = ui.max_rect();
    for an in [false, true] {
        let leiste = ui::toolbar::ToolbarModel::new(
            &bus,
            &env,
            verlauf,
            &ui::viewport::ViewUi {
                crop_mode: an,
                ..Default::default()
            },
            an,
            an,
        )
        // N7 Task 15: Abzeichen „Vorschau“ und Knopf „In der Lupe 1:1 prüfen“.
        .with_zoom_preview(
            &bus,
            &env,
            Some(ui::toolbar::ZoomPreview {
                full_scale: 1.0,
                badge: an,
                loupe_button: true,
            }),
            Some(strings::LOUPE_1TO1_CATALOG_ONLY),
        );
        let _ = ui::toolbar::show(ui, flaeche, &leiste);
    }
    let arten = [
        BannerKind::Error,
        BannerKind::Decoding,
        BannerKind::CameraInfo,
        BannerKind::He,
        BannerKind::Sidecar,
        BannerKind::Restart,
        BannerKind::Software,
        BannerKind::DialogMissing,
    ];
    let banner: Vec<Banner> = arten
        .iter()
        .map(|k| {
            let mut b = Banner::new(*k, strings::SIDECAR_OTHER_IMAGE, true);
            b.actions.push(BannerAction {
                label: strings::SIDECAR_APPLY_ANYWAY,
                command: banner_cmd::SIDECAR_APPLY_ANYWAY,
                test_id: ids::SIDECAR_APPLY_ANYWAY,
            });
            b
        })
        .collect();
    let position = format!(
        "{}{}{}",
        strings::EMPTY_CLI_HINT,
        strings::POSITION_SEPARATOR,
        strings::POSITION_UNKNOWN
    );
    let _ = ui::banners::show(
        ui,
        flaeche,
        &ui::banners::BannerView {
            banners: &banner,
            save_failed: true,
            position: &position,
            toolbar: true,
        },
    );
    ui::drop_zone(ui, flaeche);
    // N6 Meta-Steuerung mit offenem Farblabel-Menue.
    let _ = meta_controls::star_rating(ui, "glyph", Some(2), true, true);
    let mut offen = meta_controls::PickerState {
        open: true,
        return_focus: None,
    };
    let _ = meta_controls::color_label_picker(ui, "glyph", Some(None), true, &mut offen);
    let _ = meta_controls::flag_buttons(ui, "glyph", Some(ImageFlag::Pick), true, false);
}

#[test]
fn kein_emoji_in_eigenen_widgets() {
    // Gegenprobe: die Panik-Strategie greift wirklich (sonst waere der Test leer).
    let probe = kontext();
    probe.set_missing_glyph_policy(MissingGlyphPolicy::Panic);
    lauf(&probe, |_| {});
    let ergebnis = catch_unwind(AssertUnwindSafe(|| {
        lauf(&probe, |ui| {
            ui.label("\u{1F600}");
        });
    }));
    assert!(ergebnis.is_err(), "fehlender Glyph muss panisch werden");

    let ctx = kontext();
    ctx.set_missing_glyph_policy(MissingGlyphPolicy::Panic);
    for _ in 0..3 {
        lauf(&ctx, widgets_zeichnen);
    }
}
