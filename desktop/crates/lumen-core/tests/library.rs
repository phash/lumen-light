//! `library::{meta, keys, zoom, filter}` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/library.ts`.
mod common;

use common::{Fixture, assert_close, cases, num};
use lumen_core::library::filter::{
    COLOR_LABEL_FILTER_ORDER, ColorLabelFilter, FILTER_PARAM_KEYS, FlagFilter, ImageSort,
    LibraryFilter, filter_from_pairs, filter_to_pairs,
};
use lumen_core::library::keys::{KeyInput, LibraryKeyAction, library_key_action};
use lumen_core::library::meta::{
    ColorLabel, GridKey, ImageFlag, ImageMeta, ImageMetaPatch, MAX_RATING, announce_patch,
    color_label_name, image_aria_label, next_grid_index, rating_text,
};
use lumen_core::library::sharpness::SharpnessFilter;
use lumen_core::library::zoom::{
    CENTER_ANCHOR, Rect, ScrollBox, ZoomAnchor, ZoomSource, anchor_for_scroll, anchor_from_point,
    scroll_for_anchor, zoom_source_kind,
};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("library")
}

fn strs(v: &Value) -> Vec<&str> {
    v.as_array()
        .expect("Array")
        .iter()
        .map(|x| x.as_str().expect("String"))
        .collect()
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().expect("Array").iter().map(num).collect()
}

// Gleiche flache Kodierung wie actionText in library.ts.
fn action_text(a: Option<LibraryKeyAction>) -> Value {
    match a {
        None => Value::Null,
        Some(LibraryKeyAction::Meta(p)) => {
            json!(format!(
                "meta {}",
                serde_json::to_string(&p).expect("serde")
            ))
        }
        Some(LibraryKeyAction::Loupe) => json!("loupe"),
        Some(LibraryKeyAction::Editor) => json!("editor"),
        Some(LibraryKeyAction::Compare) => json!("compare"),
        Some(LibraryKeyAction::Zoom) => json!("zoom"),
        Some(LibraryKeyAction::Help) => json!("help"),
    }
}

#[test]
fn tasten_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "libraryKeyAction") {
        let mods = &c.input["mods"];
        let flag = |k: &str| mods.get(k).and_then(Value::as_bool).unwrap_or(false);
        let keys = strs(&c.input["keys"]);
        let want = c.output.as_array().expect("output");
        assert_eq!(keys.len(), want.len(), "{}", c.name);
        for (key, w) in keys.iter().zip(want) {
            let ev = KeyInput {
                key,
                alt: flag("altKey"),
                ctrl: flag("ctrlKey"),
                meta: flag("metaKey"),
            };
            assert_eq!(
                &action_text(library_key_action(&ev)),
                w,
                "{} {key:?}",
                c.name
            );
            checked += 1;
        }
    }
    assert!(checked > 100);
}

#[test]
fn rasterindex_wie_ts() {
    let f = fx();
    let probes = cases(&f, "isGridKey");
    let mut checked = 0;
    for c in probes {
        for (k, w) in strs(&c.input)
            .iter()
            .zip(c.output.as_array().expect("output"))
        {
            assert_eq!(
                GridKey::parse(k).is_some(),
                w.as_bool().expect("bool"),
                "{k:?}"
            );
            checked += 1;
        }
    }
    let keys = [
        GridKey::ArrowLeft,
        GridKey::ArrowRight,
        GridKey::ArrowUp,
        GridKey::ArrowDown,
        GridKey::Home,
        GridKey::End,
    ];
    for (k, name) in keys.iter().zip([
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
        "Home",
        "End",
    ]) {
        assert_eq!(GridKey::parse(name), Some(*k));
    }
    for c in cases(&f, "nextGridIndex") {
        let count = c.input["count"].as_u64().expect("count") as usize;
        let columns = c.input["columns"].as_u64().expect("columns") as usize;
        let want = c.output.as_array().expect("output");
        let mut it = want.iter();
        for key in keys {
            for current in 0..count + 2 {
                let w = it
                    .next()
                    .expect("zu wenige Ergebnisse")
                    .as_i64()
                    .expect("Zahl");
                let got = next_grid_index(current, key, count, columns)
                    .map_or(-1, |i| i64::try_from(i).expect("i64"));
                assert_eq!(got, w, "{} {key:?} current {current}", c.name);
                checked += 1;
            }
        }
        assert!(it.next().is_none(), "{}: zu viele Ergebnisse", c.name);
    }
    assert!(checked > 100);
}

fn patch_from(v: &Value) -> ImageMetaPatch {
    serde_json::from_value(v.clone()).expect("Patch")
}

#[test]
fn texte_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "ratingText") {
        for (r, w) in c
            .input
            .as_array()
            .expect("input")
            .iter()
            .zip(strs(&c.output))
        {
            let r = u8::try_from(r.as_u64().expect("u64")).expect("u8");
            assert_eq!(rating_text(r), w);
            checked += 1;
        }
    }
    let table = cases(&f, "metaTable");
    assert_eq!(table.len(), 1);
    let t = &table[0].output;
    assert_eq!(t["maxRating"], json!(MAX_RATING));
    let labels: Vec<Value> = ColorLabel::ALL
        .iter()
        .map(|l| json!([l, color_label_name(*l)]))
        .collect();
    assert_eq!(t["colorLabels"], Value::Array(labels));
    let flags: Vec<Value> = [ImageFlag::None, ImageFlag::Pick, ImageFlag::Reject]
        .iter()
        .map(|fl| json!([fl, fl.name()]))
        .collect();
    assert_eq!(t["flagNames"], Value::Array(flags));

    for c in cases(&f, "imageAriaLabel") {
        let i = &c.input;
        let file = i["file"].as_str().expect("file");
        let mut want = strs(&c.output).into_iter();
        for r in i["ratings"].as_array().expect("ratings") {
            for l in i["labels"].as_array().expect("labels") {
                for fl in i["flags"].as_array().expect("flags") {
                    let meta = ImageMeta {
                        rating: u8::try_from(r.as_u64().expect("u64")).expect("u8"),
                        color_label: serde_json::from_value(l.clone()).expect("label"),
                        flag: serde_json::from_value(fl.clone()).expect("flag"),
                    };
                    let w = want.next().expect("zu wenige Ergebnisse");
                    assert_eq!(image_aria_label(file, &meta), w, "{}", c.name);
                    checked += 1;
                }
            }
        }
        assert!(want.next().is_none(), "{}", c.name);
    }

    for c in cases(&f, "announcePatch") {
        let patch = patch_from(&c.input["patch"]);
        // TS serialisiert den Patch wie die Rust-Seite zurueck.
        assert!(
            common::json_eq(
                &serde_json::to_value(patch).expect("serde"),
                &c.input["patch"]
            ),
            "{}: Patch-Rundreise",
            c.name
        );
        let want = strs(&c.output);
        // Erster Eintrag: TS-Default count = 1.
        assert_eq!(announce_patch(&patch, 1), want[0], "{} default", c.name);
        let counts = c.input["counts"].as_array().expect("counts");
        assert_eq!(counts.len() + 1, want.len());
        for (n, w) in counts.iter().zip(&want[1..]) {
            let n = usize::try_from(n.as_u64().expect("u64")).expect("usize");
            assert_eq!(announce_patch(&patch, n), *w, "{} count {n}", c.name);
            checked += 1;
        }
    }
    assert!(checked > 100);
}

#[test]
fn meta_anwenden() {
    let mut m = ImageMeta::default();
    assert_eq!(
        m,
        ImageMeta {
            rating: 0,
            color_label: None,
            flag: ImageFlag::None
        }
    );
    m.apply(&patch_from(&json!({"rating": 4, "colorLabel": "blue"})));
    assert_eq!(m.rating, 4);
    assert_eq!(m.color_label, Some(ColorLabel::Blue));
    m.apply(&patch_from(&json!({"flag": "reject"})));
    assert_eq!(
        m.color_label,
        Some(ColorLabel::Blue),
        "fehlendes Feld bleibt"
    );
    assert_eq!(m.flag, ImageFlag::Reject);
    m.apply(&patch_from(&json!({"colorLabel": null})));
    assert_eq!(m.color_label, None, "null loescht");
    assert_eq!(m.rating, 4);
}

#[test]
fn farblabel_dreiwertig() {
    let fehlt = patch_from(&json!({}));
    assert_eq!(fehlt.color_label, None);
    let null = patch_from(&json!({"colorLabel": null}));
    assert_eq!(null.color_label, Some(None));
    let rot = patch_from(&json!({"colorLabel": "red"}));
    assert_eq!(rot.color_label, Some(Some(ColorLabel::Red)));
    // ... und identisch zurueck.
    assert_eq!(serde_json::to_value(fehlt).expect("serde"), json!({}));
    assert_eq!(
        serde_json::to_value(null).expect("serde"),
        json!({"colorLabel": null})
    );
    assert_eq!(
        serde_json::to_value(rot).expect("serde"),
        json!({"colorLabel": "red"})
    );
    let voll = json!({"rating": 3, "colorLabel": null, "flag": "pick"});
    assert_eq!(
        serde_json::to_value(patch_from(&voll)).expect("serde"),
        voll
    );
    // "none" ist nur ein Filterwert, unbekannte Felder und Typen fallen durch.
    for bad in [
        json!({"colorLabel": "none"}),
        json!({"colorLabel": "Red"}),
        json!({"rating": "3"}),
        json!({"rating": -1}),
        json!({"rating": 2.5}),
        json!({"flag": null}),
        json!({"rating": null}),
        json!({"color_label": "red"}),
        json!({"extra": 1}),
    ] {
        assert!(
            serde_json::from_value::<ImageMetaPatch>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

fn anchor(a: ZoomAnchor) -> [f64; 2] {
    [a.x, a.y]
}

fn assert_pairs(got: &[f64], want: &[f64], ctx: &str) {
    assert_eq!(got.len(), want.len(), "{ctx}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        // Nur + - * / und Math.round: bitgleich bis auf 1e-12.
        assert_close(*g, *w, 1e-12, &format!("{ctx} [{i}]"));
    }
}

#[test]
fn zoom_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "zoomSourceKind") {
        for (t, w) in strs(&c.input).iter().zip(strs(&c.output)) {
            let got = match zoom_source_kind(t) {
                ZoomSource::Original => "original",
                ZoomSource::Preview => "preview",
            };
            assert_eq!(got, w, "{t:?}");
            checked += 1;
        }
    }
    let center = cases(&f, "zoomTable");
    assert_pairs(
        &anchor(CENTER_ANCHOR),
        &nums(&center[0].output),
        "CENTER_ANCHOR",
    );

    let inputs = &cases(&f, "zoomInputs")[0].output;
    let points = nums(&inputs["points"]);
    let anchors = nums(&inputs["anchors"]);
    let scrolls = nums(&inputs["scrolls"]);

    for c in cases(&f, "anchorFromPoint") {
        let r = &c.input["rect"];
        let rect = Rect {
            left: num(&r["left"]),
            top: num(&r["top"]),
            width: num(&r["width"]),
            height: num(&r["height"]),
        };
        let got: Vec<f64> = points
            .chunks(2)
            .flat_map(|p| anchor(anchor_from_point(rect, p[0], p[1])))
            .collect();
        assert_pairs(&got, &nums(&c.output), &c.name);
        checked += got.len();
    }
    let boxed = |v: &Value| ScrollBox {
        scroll_width: num(&v["scrollWidth"]),
        scroll_height: num(&v["scrollHeight"]),
        client_width: num(&v["clientWidth"]),
        client_height: num(&v["clientHeight"]),
    };
    for c in cases(&f, "scrollForAnchor") {
        let b = boxed(&c.input["box"]);
        let got: Vec<f64> = anchors
            .chunks(2)
            .flat_map(|a| {
                let (l, t) = scroll_for_anchor(ZoomAnchor { x: a[0], y: a[1] }, b);
                [l, t]
            })
            .collect();
        assert_pairs(&got, &nums(&c.output), &c.name);
        checked += got.len();
    }
    for c in cases(&f, "anchorForScroll") {
        let b = boxed(&c.input["box"]);
        let got: Vec<f64> = scrolls
            .chunks(2)
            .flat_map(|s| anchor(anchor_for_scroll(s[0], s[1], b)))
            .collect();
        assert_pairs(&got, &nums(&c.output), &c.name);
        checked += got.len();
    }
    assert!(checked > 100);
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    let flat = strs(v);
    assert_eq!(flat.len() % 2, 0);
    flat.chunks(2)
        .map(|p| (p[0].to_owned(), p[1].to_owned()))
        .collect()
}

fn filter_json(f: &LibraryFilter) -> Value {
    serde_json::to_value(f).expect("serde")
}

#[test]
fn filter_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "filterFromParams") {
        let current = pairs(&c.input);
        let parsed = filter_from_pairs(current.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        assert_eq!(filter_json(&parsed), c.output["filter"], "{}", c.name);
        assert_eq!(
            parsed.is_active(),
            c.output["active"].as_bool().expect("bool"),
            "{}",
            c.name
        );
        assert_eq!(
            filter_to_pairs(&parsed, &current),
            pairs(&c.output["toParams"]),
            "{}",
            c.name
        );
        checked += 1;
    }
    for c in cases(&f, "filterToParams") {
        let filter: LibraryFilter = serde_json::from_value(c.input["filter"].clone()).expect("f");
        assert_eq!(
            filter_json(&filter),
            c.input["filter"],
            "{}: Rundreise",
            c.name
        );
        let current = pairs(&c.input["current"]);
        assert_eq!(
            filter_to_pairs(&filter, &current),
            pairs(&c.output),
            "{}",
            c.name
        );
        checked += 1;
    }
    for c in cases(&f, "isFilterActive") {
        for (fv, w) in c
            .input
            .as_array()
            .expect("input")
            .iter()
            .zip(c.output.as_array().expect("output"))
        {
            let filter: LibraryFilter = serde_json::from_value(fv.clone()).expect("f");
            assert_eq!(filter.is_active(), w.as_bool().expect("bool"), "{fv}");
            checked += 1;
        }
    }
    assert!(checked > 20);
}

#[test]
fn filter_konstanten_und_default() {
    let d = LibraryFilter::default();
    assert_eq!(
        filter_json(&d),
        json!({"minRating": 0, "colorLabels": [], "flag": "all", "sort": "created_desc"})
    );
    assert!(!d.is_active());
    assert_eq!(
        serde_json::to_value(COLOR_LABEL_FILTER_ORDER).expect("serde"),
        json!(["red", "yellow", "green", "blue", "purple", "none"])
    );
    assert_eq!(COLOR_LABEL_FILTER_ORDER[5], ColorLabelFilter::None);
    for (s, w) in [
        (ImageSort::CreatedDesc, "created_desc"),
        (ImageSort::CreatedAsc, "created_asc"),
        (ImageSort::RatingDesc, "rating_desc"),
        (ImageSort::NameAsc, "name_asc"),
    ] {
        assert_eq!(s.wire_name(), w);
        assert_eq!(serde_json::to_value(s).expect("serde"), json!(w));
    }
    for (fl, w) in [
        (FlagFilter::All, "all"),
        (FlagFilter::Pick, "pick"),
        (FlagFilter::None, "none"),
        (FlagFilter::Reject, "reject"),
    ] {
        assert_eq!(fl.wire_name(), w);
        assert_eq!(serde_json::to_value(fl).expect("serde"), json!(w));
    }
}

#[test]
fn schaerfe_paar_rundreise() {
    assert_eq!(
        FILTER_PARAM_KEYS,
        ["minRating", "colorLabel", "flag", "sort", "sharpness"]
    );
    assert_eq!(
        SharpnessFilter::ALL,
        [
            SharpnessFilter::All,
            SharpnessFilter::Sharp,
            SharpnessFilter::Unsharp,
            SharpnessFilter::Unchecked,
        ]
    );
    for (sf, w) in [
        (SharpnessFilter::All, "all"),
        (SharpnessFilter::Sharp, "sharp"),
        (SharpnessFilter::Unsharp, "unsharp"),
        (SharpnessFilter::Unchecked, "unchecked"),
    ] {
        assert_eq!(sf.wire_name(), w);
        assert_eq!(serde_json::to_value(sf).expect("serde"), json!(w));
        assert_eq!(sf.is_all(), sf == SharpnessFilter::All);
        let f = filter_from_pairs([("sharpness", w)]);
        assert_eq!(f.sharpness, sf, "{w}");
        assert_eq!(f.is_active(), sf != SharpnessFilter::All, "{w}");
        let paare = filter_to_pairs(&f, &[("x".to_owned(), "1".to_owned())]);
        let mut erwartet = vec![("x".to_owned(), "1".to_owned())];
        if sf != SharpnessFilter::All {
            erwartet.push(("sharpness".to_owned(), w.to_owned()));
        }
        assert_eq!(paare, erwartet, "{w}");
        let zurueck = filter_from_pairs(paare.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        assert_eq!(zurueck, f, "{w}");
    }
    // Unbekannter Wert und falsche Schreibweise fallen auf „alle“; der erste Wert zaehlt.
    assert_eq!(
        filter_from_pairs([("sharpness", "blurry")]).sharpness,
        SharpnessFilter::All
    );
    assert_eq!(
        filter_from_pairs([("sharpness", "Sharp")]).sharpness,
        SharpnessFilter::All
    );
    assert_eq!(
        filter_from_pairs([("sharpness", "unsharp"), ("sharpness", "sharp")]).sharpness,
        SharpnessFilter::Unsharp
    );
    // Hinter sort angehaengt; fremde Schluessel bleiben vorn.
    let f = LibraryFilter {
        flag: FlagFilter::Pick,
        sort: ImageSort::NameAsc,
        sharpness: SharpnessFilter::Unchecked,
        ..LibraryFilter::default()
    };
    let paare: Vec<(String, String)> = filter_to_pairs(&f, &[]);
    assert_eq!(
        paare,
        [
            ("flag", "pick"),
            ("sort", "name_asc"),
            ("sharpness", "unchecked")
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
    );
    // JSON: „alle“ entfaellt (eingefrorene Vektoren bleiben bytegleich), sonst camelCase-Feld.
    assert!(
        filter_json(&LibraryFilter::default())
            .get("sharpness")
            .is_none()
    );
    assert_eq!(filter_json(&f)["sharpness"], json!("unchecked"));
    let rund: LibraryFilter = serde_json::from_value(filter_json(&f)).expect("f");
    assert_eq!(rund, f);
}
