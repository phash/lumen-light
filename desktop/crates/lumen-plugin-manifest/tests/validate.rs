mod common;
use common::{example, uncommented};
use lumen_plugin_manifest::{
    LayoutItem, ManifestError, Origin, PathRejection, check_package_path, check_path_set,
    parse_manifest, validate,
};

fn errs(m: &lumen_plugin_manifest::Manifest, o: Origin) -> Vec<ManifestError> {
    validate(m, o).err().unwrap_or_default()
}

#[test]
fn beispiel_gueltig_im_dev_modus() {
    assert_eq!(validate(&example(), Origin::Dev), Ok(()));
    assert_eq!(
        validate(
            &example(),
            Origin::File {
                builtin_signed: true
            }
        ),
        Ok(())
    );
}

#[test]
fn reserviertes_praefix_bei_unsignierter_datei() {
    let e = errs(
        &example(),
        Origin::File {
            builtin_signed: false,
        },
    );
    assert!(
        e.contains(&ManifestError::ReservedPrefix("mrd".into())),
        "{e:?}"
    );
    let e = errs(
        &example(),
        Origin::Marketplace {
            builtin_signed: false,
        },
    );
    assert!(
        e.contains(&ManifestError::ReservedPrefix("mrd".into())),
        "{e:?}"
    );
}

#[test]
fn auskommentierte_fassung_wird_abgelehnt() {
    let m = parse_manifest(uncommented().as_bytes()).unwrap();
    let e = errs(&m, Origin::Dev);
    assert!(e.contains(&ManifestError::TierArtifactMismatch), "{e:?}");
    let mut n = m.clone();
    n.tier = lumen_plugin_manifest::Tier::Native;
    let e = errs(&n, Origin::Dev);
    assert!(
        e.iter()
            .any(|x| matches!(x, ManifestError::LeakRule { cap, .. } if cap == "net")),
        "{e:?}"
    );
}

#[test]
fn pfade_werden_abgelehnt() {
    use PathRejection::*;
    assert_eq!(check_package_path("/abs"), Err(Absolute));
    assert_eq!(check_package_path("a/../b"), Err(DotSegment));
    assert_eq!(check_package_path("a//b"), Err(DotSegment));
    assert_eq!(check_package_path("a/./b"), Err(DotSegment));
    assert_eq!(check_package_path("-x"), Err(LeadingDash));
    assert_eq!(check_package_path("x.dll."), Err(TrailingDotOrSpace));
    assert_eq!(check_package_path("x "), Err(BadChar(' ')));
    assert_eq!(
        check_package_path("shaders/NUL.wgsl"),
        Err(DeviceName("NUL.wgsl".into()))
    );
    assert_eq!(check_package_path("COM1"), Err(DeviceName("COM1".into())));
    assert_eq!(
        check_package_path("lpt9.txt"),
        Err(DeviceName("lpt9.txt".into()))
    );
    assert_eq!(check_package_path("ä.wgsl"), Err(BadChar('ä')));
    assert_eq!(check_package_path("a/b/c/d/e"), Err(TooDeep));
    assert_eq!(check_package_path(&"a".repeat(129)), Err(TooLong));
    assert_eq!(check_package_path("shaders/denoise_h.wgsl"), Ok(()));
    assert_eq!(
        check_path_set(["a.wgsl", "A.wgsl"]),
        Err(CaseDuplicate("a.wgsl".into(), "A.wgsl".into()))
    );
    let many: Vec<String> = (0..65).map(|i| format!("f{i}")).collect();
    assert_eq!(
        check_path_set(many.iter().map(String::as_str)),
        Err(TooMany)
    );
}

#[test]
fn unsichtbare_zeichen() {
    for cp in [0x200Bu32, 0x202E, 0x2066, 0xE0041] {
        let mut m = example();
        m.name.en = format!("Den{}oise", char::from_u32(cp).unwrap());
        let e = errs(&m, Origin::Dev);
        assert!(
            e.contains(&ManifestError::Invisible {
                field: "name",
                codepoint: cp
            }),
            "{cp:x}: {e:?}"
        );
    }
}

#[test]
fn verwechselbarer_name() {
    let mut m = example();
    m.name.en = "Lum\u{0435}n".into();
    let e = errs(&m, Origin::Dev);
    assert!(
        e.contains(&ManifestError::Confusable {
            field: "name",
            with: "Lumen"
        }),
        "{e:?}"
    );
}

#[test]
fn befehls_id_ohne_praefix() {
    let mut m = example();
    m.contributes.command[0].id = "reset".into();
    let e = errs(&m, Origin::Dev);
    assert!(
        e.contains(&ManifestError::CommandPrefix("reset".into())),
        "{e:?}"
    );
}

#[test]
fn param_grenzen() {
    use lumen_plugin_manifest::{Number, ParamValue};
    let mut m = example();
    m.params.get_mut("strength").unwrap().min = Some(Number::Float(200.0));
    assert!(errs(&m, Origin::Dev).contains(&ManifestError::ParamRange("strength".into())));

    let mut m = example();
    m.params.get_mut("radius").unwrap().default = Some(ParamValue::Number(Number::Int(99)));
    assert!(errs(&m, Origin::Dev).contains(&ManifestError::ParamRange("radius".into())));

    let mut m = example();
    let mut p = m.params.remove("chroma-only").unwrap();
    p.kind = lumen_plugin_manifest::ParamKind::Curve;
    p.default = None;
    p.points_max = Some(17);
    m.params.insert("chroma-only".into(), p);
    assert!(errs(&m, Origin::Dev).contains(&ManifestError::ParamRange("chroma-only".into())));

    let mut m = example();
    let p = m.params.remove("chroma-only").unwrap();
    m.params.insert("chromaOnly".into(), p);
    if let LayoutItem::Section(s) = &mut m.contributes.panel[0].layout[2] {
        s.items = vec!["chromaOnly".into()];
    }
    assert!(errs(&m, Origin::Dev).contains(&ManifestError::InvalidParamId("chromaOnly".into())));
}

#[test]
fn shader_nicht_in_files() {
    let mut m = example();
    m.contributes.gpu_chain[0].pass[0].shader = "shaders/x.wgsl".into();
    let e = errs(&m, Origin::Dev);
    assert!(
        e.contains(&ManifestError::ShaderNotListed("shaders/x.wgsl".into())),
        "{e:?}"
    );
}

#[test]
fn ausleitung_wasm() {
    let wasm = |caps: &str| {
        let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
            .replace("tier    = \"shader\"", "tier    = \"wasm\"")
            .replace(
                "# S2 (tier = \"wasm\"):    wasm = \"plugin.wasm\"",
                "wasm = \"plugin.wasm\"",
            )
            .replace(
                "\"ui.panel\"      = [\"main\"]",
                &format!("\"ui.panel\" = [\"main\"]\n{caps}"),
            )
            .replace(
                "[files]",
                &format!("[files]\n\"plugin.wasm\" = \"{}\"\n#", "0".repeat(64)),
            );
        parse_manifest(src.as_bytes()).unwrap()
    };
    let m = wasm("\"raw.decode\" = { magic = [\"49492a00\"] }\nnet = { hosts = [\"a.example\"] }");
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter()
            .any(|x| matches!(x, ManifestError::LeakRule { cap, .. } if cap == "net")),
        "{e:?}"
    );
    let m = wasm("net = { hosts = [\"a.example\"] }");
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
}

#[test]
fn ungueltige_plugin_id_und_unbekanntes_recht() {
    let mut m = example();
    m.id = "Mrd.Denoise".into();
    assert!(errs(&m, Origin::Dev).contains(&ManifestError::InvalidPluginId("Mrd.Denoise".into())));
    let mut m = example();
    m.capabilities
        .insert("process.exec".into(), toml::Value::Boolean(true));
    m.capabilities
        .insert("telepathy".into(), toml::Value::Boolean(true));
    let e = errs(&m, Origin::Dev);
    assert!(e.iter().any(|x| matches!(x, ManifestError::CapabilityNotForTier { cap, .. } if cap == "process.exec")), "{e:?}");
    assert!(
        e.contains(&ManifestError::UnknownCapability("telepathy".into())),
        "{e:?}"
    );
}

#[test]
fn verwechselbar_auch_als_wortteil() {
    for n in ["MyLumen", "Lumen_Pro", "LUMENfx", "0fficial Denoise"] {
        let mut m = example();
        m.name.en = n.into();
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter()
                .any(|x| matches!(x, ManifestError::Confusable { .. })),
            "{n}: {e:?}"
        );
    }
}

#[test]
fn beitrag_ohne_recht_und_ausleitung_ueber_beitrag() {
    // cpu-op-Beitrag ohne passendes Recht: fehlendes Recht melden.
    let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
        .replace("tier    = \"shader\"", "tier    = \"wasm\"")
        .replace(
            "# S2 (tier = \"wasm\"):    wasm = \"plugin.wasm\"",
            "wasm = \"plugin.wasm\"",
        )
        .replace(
            "\"ui.panel\"      = [\"main\"]",
            "\"ui.panel\" = [\"main\"]\nnet = { hosts = [\"a.example\"] }",
        )
        .replace(
            "[files]",
            &format!("[files]\n\"plugin.wasm\" = \"{}\"\n#", "0".repeat(64)),
        )
        + "\n[[contributes.cpu-op]]\nid = \"bake\"\nslot = \"bake\"\ntitle = { en = \"Bake\" }\n";
    let m = parse_manifest(src.as_bytes()).unwrap();
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter().any(|x| matches!(
            x,
            ManifestError::MissingCapability {
                cap: "image.process",
                ..
            }
        )),
        "{e:?}"
    );
    assert!(
        e.iter()
            .any(|x| matches!(x, ManifestError::LeakRule { cap, .. } if cap == "net")),
        "{e:?}"
    );
}

#[test]
fn rechte_wert_in_falscher_form() {
    let mut m = example();
    m.capabilities
        .insert("image.process".into(), toml::Value::Boolean(true));
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter()
            .any(|x| matches!(x, ManifestError::BadCapabilityValue(c) if c == "image.process")),
        "{e:?}"
    );
}

#[test]
fn unsichtbare_zeichen_ueberall() {
    let mut m = example();
    m.capabilities.insert(
        "ui.panel".into(),
        toml::Value::Array(vec![toml::Value::String("ma\u{2060}in".into())]),
    );
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter().any(|x| matches!(
            x,
            ManifestError::Invisible {
                codepoint: 0x2060,
                ..
            }
        )),
        "{e:?}"
    );
    for cp in [0x00ADu32, 0x061C, 0xFEFF, 0x180E] {
        let mut m = example();
        m.contributes.panel[0].title.en = format!("x{}y", char::from_u32(cp).unwrap());
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter().any(
                |x| matches!(x, ManifestError::Invisible { codepoint, .. } if *codepoint == cp)
            ),
            "{cp:x}: {e:?}"
        );
    }
}

#[test]
fn untermenue_braucht_ui_menu_und_beitragsart_passt_zur_stufe() {
    let mut m = example();
    m.contributes.command[0].menu = vec![lumen_plugin_manifest::LocalizedStr {
        en: "Tools".into(),
        de: None,
    }];
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter()
            .any(|x| matches!(x, ManifestError::MissingCapability { cap: "ui.menu", .. })),
        "{e:?}"
    );

    let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
        + "\n[[contributes.event]]\nnames = [\"export-done\"]\n";
    let m = parse_manifest(src.as_bytes()).unwrap();
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter().any(|x| matches!(
            x,
            ManifestError::ContributionNotForTier {
                contribution: "event",
                ..
            }
        )),
        "{e:?}"
    );
    // Tastenkuerzel ist nur ein Vorschlag (standardmaessig aus) und braucht kein Recht.
    assert_eq!(validate(&example(), Origin::Dev), Ok(()));
}

#[test]
fn verwechselbar_mit_grossem_i() {
    for n in [
        "Iumen",
        "IUMEN",
        "\u{0399}umen",
        "OfficiaI Denoise",
        "OffizieII",
    ] {
        let mut m = example();
        m.name.en = n.into();
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter()
                .any(|x| matches!(x, ManifestError::Confusable { .. })),
            "{n}: {e:?}"
        );
    }
}

#[test]
fn ignorierbare_und_private_zeichen() {
    for cp in [
        0x3164u32, 0x115F, 0xFFA0, 0x034F, 0xFE0F, 0xE0100, 0x2800, 0xE000, 0x17B4, 0xF0000,
    ] {
        let mut m = example();
        m.name.en = format!("Den{}oise", char::from_u32(cp).unwrap());
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter().any(
                |x| matches!(x, ManifestError::Invisible { codepoint, .. } if *codepoint == cp)
            ),
            "{cp:x}: {e:?}"
        );
    }
}

#[test]
fn halo_und_schleifen_grenzen() {
    use lumen_plugin_manifest::{Number, RadiusRef};
    let mut m = example();
    m.contributes.gpu_chain[0].pass[0].radius_px = Some(RadiusRef::Const(65));
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_)))
    );
    let mut m = example();
    m.params.get_mut("radius").unwrap().max = Some(Number::Int(65));
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
        "Halo-Param > 64"
    );
    let mut m = example();
    m.contributes.gpu_chain[0].pass[0].radius_px = Some(RadiusRef::Const(2));
    m.contributes.gpu_chain[0].pass[1].radius_px = Some(RadiusRef::Const(2));
    m.params.get_mut("radius").unwrap().max = Some(Number::Int(4097));
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
        "loop-bound > 4096"
    );
    let mut m = example();
    m.contributes.gpu_chain[0].pass[0].workgroup_cache_radius = Some(9);
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_)))
    );
}

fn wasm_with(extra: &str) -> lumen_plugin_manifest::Manifest {
    let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
        .replace("tier    = \"shader\"", "tier    = \"wasm\"")
        .replace("# S2 (tier = \"wasm\"):    wasm = \"plugin.wasm\"", "wasm = \"plugin.wasm\"")
        .replace("\"ui.panel\"      = [\"main\"]", "\"ui.panel\" = [\"main\"]\n\"raw.decode\" = { magic = [\"49492a00\"] }\nmetadata = { keys = [\"x.foo\"] }")
        .replace("[files]", &format!("[files]\n\"plugin.wasm\" = \"{}\"\n#", "0".repeat(64)))
        + extra;
    parse_manifest(src.as_bytes()).unwrap()
}

#[test]
fn decoder_und_metadaten_grenzen() {
    let ok = wasm_with(
        "\n[[contributes.decoder]]\nmagic = [\"49492a00\"]\nrole = \"fallback\"\npriority = 50\nmodes = [\"half\", \"full\"]\n\n[[contributes.metadata]]\nkeys = [\"x.foo\"]\n",
    );
    assert_eq!(validate(&ok, Origin::Dev), Ok(()));
    for bad in [
        "\n[[contributes.decoder]]\nmagic = [\"zz\"]\nrole = \"fallback\"\n",
        "\n[[contributes.decoder]]\nmagic = [\"00112233445566778899aabbccddeeff00\"]\nrole = \"fallback\"\n",
        "\n[[contributes.decoder]]\nmagic = [\"00\",\"01\",\"02\",\"03\",\"04\",\"05\",\"06\",\"07\",\"08\"]\nrole = \"fallback\"\n",
        "\n[[contributes.decoder]]\nmagic = [\"49492a00\"]\nrole = \"fallback\"\npriority = 101\n",
        "\n[[contributes.decoder]]\nmagic = [\"49492a00\"]\nrole = \"fallback\"\nmodes = [\"turbo\"]\n",
        "\n[[contributes.metadata]]\nkeys = [\"gps.lat\"]\n",
    ] {
        let m = wasm_with(bad);
        assert!(
            errs(&m, Origin::Dev)
                .iter()
                .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
            "{bad}"
        );
    }
}

#[test]
fn files_darf_manifest_und_signatures_nicht_listen() {
    for name in [
        "Lumen-Plugin.toml",
        "lumen-plugin.toml",
        "signatures",
        "SIGNATURES",
    ] {
        let mut m = example();
        m.files.insert(name.into(), "0".repeat(64));
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter().any(|x| matches!(
                x,
                ManifestError::Path {
                    why: PathRejection::ReservedName,
                    ..
                }
            )),
            "{name}: {e:?}"
        );
    }
}

#[test]
fn nan_und_unendlich_werden_abgelehnt() {
    use lumen_plugin_manifest::Number;
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut m = example();
        m.params.get_mut("radius").unwrap().max = Some(Number::Float(bad));
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter()
                .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
            "radius max {bad}: {e:?}"
        );
        assert!(
            e.contains(&ManifestError::ParamRange("radius".into())),
            "{bad}: {e:?}"
        );
        let mut m = example();
        m.params.get_mut("strength").unwrap().default = Some(
            lumen_plugin_manifest::ParamValue::Number(Number::Float(bad)),
        );
        m.params.get_mut("strength").unwrap().min = None;
        m.params.get_mut("strength").unwrap().max = None;
        assert!(
            errs(&m, Origin::Dev).contains(&ManifestError::ParamRange("strength".into())),
            "default {bad}"
        );
    }
}

#[test]
fn native_pakete_duerfen_panels_menues_und_kuerzel() {
    let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
        .replace("tier    = \"shader\"", "tier    = \"native\"")
        .replace(
            "# nativ (tier = \"native\"): native = ",
            "native = ",
        )
        .replace(
            "\"ui.panel\"      = [\"main\"]",
            "\"ui.panel\" = [\"main\"]\n\"ui.menu\" = [\"Werkzeuge\"]\n\"ui.shortcut\" = [\"mrd.guided-denoise.reset\"]",
        )
        .replace(
            "[files]",
            &format!(
                "[files]\n\"lib/linux-x86_64/libx.so\" = \"{h}\"\n\"lib/windows-x86_64/x.dll\" = \"{h}\"\n#",
                h = "0".repeat(64)
            ),
        )
        .replace("menu    = []", "menu    = [{ en = \"Tools\" }]");
    let m = parse_manifest(src.as_bytes()).unwrap();
    assert_eq!(m.tier, lumen_plugin_manifest::Tier::Native);
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
}

#[test]
fn native_pakete_ohne_bibliotheks_und_ereignis_beitraege() {
    let src = lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
        .replace("tier    = \"shader\"", "tier    = \"native\"")
        .replace("# nativ (tier = \"native\"): native = ", "native = ")
        .replace(
            "[files]",
            &format!(
                "[files]\n\"lib/linux-x86_64/libx.so\" = \"{h}\"\n\"lib/windows-x86_64/x.dll\" = \"{h}\"\n#",
                h = "0".repeat(64)
            ),
        )
        + "\n[[contributes.library-action]]\ncommand = \"mrd.guided-denoise.reset\"\n\
           \n[[contributes.event]]\nnames = [\"imported\"]\n";
    let m = parse_manifest(
        src.replace("context = \"editor\"", "context = \"both\"")
            .as_bytes(),
    )
    .unwrap();
    let e = errs(&m, Origin::Dev);
    for c in ["library-action", "event", "command context"] {
        assert!(
            e.iter().any(|x| matches!(
                x,
                ManifestError::ContributionNotForTier { contribution, tier: lumen_plugin_manifest::Tier::Native } if *contribution == c
            )),
            "{c}: {e:?}"
        );
    }
}

// ---------- Review 2026-11-29 ----------

const ALLE_HERKUENFTE: [Origin; 3] = [
    Origin::Dev,
    Origin::File {
        builtin_signed: true,
    },
    Origin::Marketplace {
        builtin_signed: true,
    },
];

#[test]
fn schema_2_wird_abgelehnt() {
    for n in [0u32, 2, 7] {
        let mut m = example();
        m.schema = n;
        for o in ALLE_HERKUENFTE {
            assert!(
                errs(&m, o).contains(&ManifestError::UnsupportedSchema(n)),
                "{n} {o:?}"
            );
        }
    }
    assert!(
        ManifestError::UnsupportedSchema(2)
            .to_string()
            .contains("neuere Lumen-Version")
    );
    // Neues Schema mit neuen Feldern: klare Meldung statt Toml-Fehler.
    let src = format!(
        "zukunft = 1\n{}",
        lumen_plugin_manifest::spec_toml_block(common::SPEC, common::FIRST)
            .replace("schema  = 1", "schema  = 2")
    );
    assert_eq!(
        parse_manifest(src.as_bytes()),
        Err(ManifestError::UnsupportedSchema(2))
    );
}

#[test]
fn experimentell_nur_im_dev_modus() {
    let mut m = example();
    m.api_experimental = vec!["gpu.compute".into()];
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
    for o in [
        Origin::File {
            builtin_signed: true,
        },
        Origin::File {
            builtin_signed: false,
        },
        Origin::Marketplace {
            builtin_signed: true,
        },
    ] {
        assert!(
            errs(&m, o).contains(&ManifestError::ExperimentalApiOutsideDev(
                "gpu.compute".into()
            )),
            "{o:?}"
        );
    }
}

#[test]
fn marketplace_braucht_lizenz_und_quelle() {
    let mp = Origin::Marketplace {
        builtin_signed: true,
    };
    assert_eq!(validate(&example(), mp), Ok(()));

    let mut m = example();
    m.license = None;
    m.source = None;
    let e = errs(&m, mp);
    assert!(
        e.contains(&ManifestError::MarketplaceMissing("license")),
        "{e:?}"
    );
    assert!(
        e.contains(&ManifestError::MarketplaceMissing("source")),
        "{e:?}"
    );
    // Datei-Installation darf geschlossen sein.
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
    assert_eq!(
        validate(
            &m,
            Origin::File {
                builtin_signed: true
            }
        ),
        Ok(())
    );

    for bad in [
        "LicenseRef-Proprietary",
        "Proprietary",
        "MIT OR LicenseRef-x",
        "CC-BY-NC-4.0",
        "",
        "MIT WITH Foo",
        "mit",
        "MIT OR",
    ] {
        let mut m = example();
        m.license = Some(bad.into());
        assert!(
            errs(&m, mp).contains(&ManifestError::NotOsiLicense(bad.into())),
            "{bad:?}"
        );
    }
    for good in [
        "MIT",
        "Apache-2.0",
        "MIT OR Apache-2.0",
        "GPL-3.0-or-later",
        "MPL-2.0",
        "BSD-3-Clause AND Zlib",
    ] {
        let mut m = example();
        m.license = Some(good.into());
        assert_eq!(validate(&m, mp), Ok(()), "{good}");
    }
    for bad in [
        "http://codeberg.org/mrd/x",
        "codeberg.org/mrd/x",
        "https://",
        "https:///x",
        "https://user@codeberg.org/x",
        "https://co deberg.org/x",
        "javascript:alert(1)",
    ] {
        let mut m = example();
        m.source = Some(bad.into());
        assert!(
            errs(&m, mp).contains(&ManifestError::BadSourceUrl(bad.into())),
            "{bad:?}"
        );
    }
    let mut m = example();
    m.source = Some("https://github.com/mrd/guided-denoise".into());
    assert_eq!(validate(&m, mp), Ok(()));
}

fn curve_param(
    default: Option<Vec<[f64; 2]>>,
    points_max: Option<u32>,
) -> lumen_plugin_manifest::ParamDecl {
    let mut p = example().params["chroma-only"].clone();
    p.kind = lumen_plugin_manifest::ParamKind::Curve;
    p.default = default.map(lumen_plugin_manifest::ParamValue::Points);
    p.points_max = points_max;
    p
}

fn choice_param(ids: &[&str]) -> lumen_plugin_manifest::ParamDecl {
    let mut p = example().params["chroma-only"].clone();
    p.kind = lumen_plugin_manifest::ParamKind::Choice;
    p.choices = Some(
        ids.iter()
            .map(|id| lumen_plugin_manifest::Choice {
                id: (*id).into(),
                label: lumen_plugin_manifest::LocalizedStr {
                    en: (*id).into(),
                    de: None,
                },
            })
            .collect(),
    );
    p.default = ids
        .first()
        .map(|id| lumen_plugin_manifest::ParamValue::Choice((*id).into()));
    p
}

#[test]
fn param_standardwerte_und_anzahl() {
    use lumen_plugin_manifest::{Number, ParamValue};
    let range = |m: &lumen_plugin_manifest::Manifest, id: &str| {
        errs(m, Origin::Dev).contains(&ManifestError::ParamRange(id.into()))
    };

    let mut m = example();
    m.params.get_mut("radius").unwrap().default = Some(ParamValue::Number(Number::Float(2.5)));
    assert!(range(&m, "radius"), "int-Standardwert 2.5");

    for (pts, max) in [
        (vec![[f64::NAN, 0.0], [1.0, 1.0]], None),
        (vec![[0.0, 0.0], [1.0, f64::INFINITY]], None),
        (vec![[2.0, -5.0], [1.0, 1.0]], None),
        (vec![[0.5, 0.0], [0.2, 1.0]], None),
        (vec![[0.5, 0.0], [0.5, 1.0]], None),
        (vec![[0.0, 0.0]], None),
        (vec![[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]], Some(2)),
    ] {
        let mut m = example();
        m.params
            .insert("chroma-only".into(), curve_param(Some(pts.clone()), max));
        assert!(range(&m, "chroma-only"), "{pts:?} {max:?}");
    }
    let mut m = example();
    m.params.insert(
        "chroma-only".into(),
        curve_param(Some(vec![[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]]), Some(3)),
    );
    assert_eq!(validate(&m, Origin::Dev), Ok(()));

    for ids in [&["fast", "fast"][..], &["fast mode"][..], &["Fast"][..]] {
        let mut m = example();
        m.params.insert("chroma-only".into(), choice_param(ids));
        assert!(range(&m, "chroma-only"), "{ids:?}");
    }
    let mut m = example();
    m.params
        .insert("chroma-only".into(), choice_param(&["fast", "slow-hq"]));
    assert_eq!(validate(&m, Origin::Dev), Ok(()));

    // Je Plugin hoechstens 32 Params ...
    let mut m = example();
    let p = m.params["strength"].clone();
    for i in 0..30 {
        m.params.insert(format!("p{i}"), p.clone());
    }
    assert_eq!(m.params.len(), 33);
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
        "33 Params"
    );
    m.params.remove("p0");
    assert_eq!(validate(&m, Origin::Dev), Ok(()), "32 Params");
    // ... und hoechstens 4 curve-Params.
    let mut m = example();
    for i in 0..5 {
        m.params.insert(format!("c{i}"), curve_param(None, None));
    }
    assert!(
        errs(&m, Origin::Dev)
            .iter()
            .any(|x| matches!(x, ManifestError::LimitExceeded(_))),
        "5 curve-Params"
    );
    m.params.remove("c0");
    assert_eq!(validate(&m, Origin::Dev), Ok(()), "4 curve-Params");
}

#[test]
fn reservierte_param_ids() {
    for id in [
        "editor",
        "selection",
        "library",
        "true",
        "false",
        "loop",
        "let",
        "fn",
        "var",
        "pass",
        "demote-to-helper",
        "static-cast",
    ] {
        let mut m = example();
        let p = m.params["strength"].clone();
        m.params.insert(id.into(), p);
        assert!(
            errs(&m, Origin::Dev).contains(&ManifestError::InvalidParamId(id.into())),
            "{id}"
        );
    }
    let mut m = example();
    let p = m.params["strength"].clone();
    m.params.insert("editor-mix".into(), p);
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
}

#[test]
fn gpu_kette_eingaenge_und_massstab() {
    use lumen_plugin_manifest::{Manifest, PassKind};
    assert_eq!(validate(&example(), Origin::Dev), Ok(()));
    let bad = |what: &str, f: &dyn Fn(&mut Manifest)| {
        let mut m = example();
        f(&mut m);
        let e = errs(&m, Origin::Dev);
        assert!(
            e.iter().any(|x| matches!(x, ManifestError::BadPass { .. })),
            "{what}: {e:?}"
        );
    };
    bad("5 Eingaenge", &|m| {
        m.contributes.gpu_chain[0].pass[1].inputs = vec!["hooked".into(); 5]
    });
    bad("kein Eingang", &|m| {
        m.contributes.gpu_chain[0].pass[0].inputs = vec![]
    });
    bad("saved vor save-as", &|m| {
        m.contributes.gpu_chain[0].pass[0].inputs = vec!["saved:h".into()]
    });
    bad("unbekanntes saved", &|m| {
        m.contributes.gpu_chain[0].pass[1].inputs = vec!["saved:x".into()]
    });
    bad("unbekannte Quelle", &|m| {
        m.contributes.gpu_chain[0].pass[1].inputs = vec!["x".into()]
    });
    for s in [0.0, -0.5, f64::NAN, f64::INFINITY, 2.0, 1e9, 0.3] {
        bad(&format!("scale {s}"), &|m| {
            m.contributes.gpu_chain[0].pass[0].scale = Some(s)
        });
    }
    bad("entry main", &|m| {
        m.contributes.gpu_chain[0].pass[0].entry = "main".into()
    });
    bad("compute mit lumen_pixel", &|m| {
        m.contributes.gpu_chain[0].pass[0].kind = PassKind::Compute
    });
    bad("save-as doppelt", &|m| {
        m.contributes.gpu_chain[0].pass[1].save_as = Some("h".into())
    });
    bad("Pass-Name doppelt", &|m| {
        m.contributes.gpu_chain[0].pass[1].name = "denoise-h".into()
    });

    let mut m = example();
    m.contributes.gpu_chain[0].pass[0].scale = Some(0.5);
    m.contributes.gpu_chain[0].pass[1].inputs =
        vec!["saved:h".into(), "hooked".into(), "original".into()];
    m.contributes.gpu_chain[0].pass[1].kind = PassKind::Compute;
    m.contributes.gpu_chain[0].pass[1].entry = "lumen_tile".into();
    m.contributes.gpu_chain[0].pass[1].scale = Some(1.0);
    assert_eq!(validate(&m, Origin::Dev), Ok(()));
}

fn only(m: &lumen_plugin_manifest::Manifest) -> ManifestError {
    let e = errs(m, Origin::Dev);
    assert_eq!(e.len(), 1, "genau ein Fehler erwartet: {e:?}");
    e.into_iter().next().unwrap()
}

#[test]
fn verweise_muessen_aufloesen() {
    // Aktivierung nennt nur eigene Beitraege.
    for bad in [
        "panel:ghost",
        "command:other.plugin.x",
        "command:mrd.guided-denoise.nope",
        "bogus",
        "event:imported",
        "decoder",
        "import",
        "export",
    ] {
        let mut m = example();
        m.activation.as_mut().unwrap().on.push(bad.into());
        assert_eq!(only(&m), ManifestError::BadActivation(bad.into()), "{bad}");
    }

    // Doppelte Panel- und Befehls-IDs.
    let mut m = example();
    let p = m.contributes.panel[0].clone();
    m.contributes.panel.push(p);
    assert!(matches!(only(&m), ManifestError::DuplicateId { id, .. } if id == "main"));
    let mut m = example();
    let c = m.contributes.command[0].clone();
    m.contributes.command.push(c);
    assert!(matches!(
        only(&m),
        ManifestError::DuplicateId { id, .. } if id == "mrd.guided-denoise.reset"
    ));

    // Bibliotheks-Aktion zeigt auf einen eigenen Befehl, Auswahl 1 <= min <= max.
    let ok = wasm_with(
        "\n[[contributes.library-action]]\ncommand = \"mrd.guided-denoise.reset\"\nselection = { min = 1, max = 10 }\n\n[[contributes.event]]\nnames = [\"export-done\"]\n",
    );
    let ok = {
        let mut ok = ok;
        ok.activation = Some(lumen_plugin_manifest::Activation {
            on: vec!["panel:main".into(), "event:export-done".into()],
        });
        ok
    };
    assert_eq!(validate(&ok, Origin::Dev), Ok(()));
    let m = wasm_with("\n[[contributes.library-action]]\ncommand = \"foo\"\n");
    assert_eq!(only(&m), ManifestError::UnknownCommandRef("foo".into()));
    for sel in ["{ min = 10, max = 1 }", "{ min = 0, max = 5 }"] {
        let m = wasm_with(&format!(
            "\n[[contributes.library-action]]\ncommand = \"mrd.guided-denoise.reset\"\nselection = {sel}\n"
        ));
        assert!(matches!(only(&m), ManifestError::LimitExceeded(_)), "{sel}");
    }

    // Migration: nur zu deklarierten Params, endliche Faktoren, from < param-version.
    let mig = |f: &dyn Fn(&mut lumen_plugin_manifest::Manifest)| {
        let mut m = example();
        f(&mut m);
        only(&m)
    };
    for (what, e) in [
        (
            "scale NaN",
            mig(&|m| {
                m.migrate[0].scale.insert("strength".into(), f64::NAN);
            }),
        ),
        (
            "scale 0",
            mig(&|m| {
                m.migrate[0].scale.insert("strength".into(), 0.0);
            }),
        ),
        (
            "scale unbekannt",
            mig(&|m| {
                m.migrate[0].scale.insert("ghost".into(), 2.0);
            }),
        ),
        ("from >= param-version", mig(&|m| m.migrate[0].from = 2)),
        (
            "from doppelt",
            mig(&|m| {
                let x = m.migrate[0].clone();
                m.migrate.push(x);
            }),
        ),
        (
            "rename auf unbekannt",
            mig(&|m| {
                m.migrate[0].rename.insert("alt".into(), "ghost".into());
            }),
        ),
        (
            "rename-Schluessel ungueltig",
            mig(&|m| {
                m.migrate[0].rename.insert("Alt".into(), "radius".into());
            }),
        ),
        ("ohne edit-state", mig(&|m| m.edit_state = None)),
    ] {
        assert!(
            matches!(e, ManifestError::BadMigrate { .. }),
            "{what}: {e:?}"
        );
    }
}

/// Review r1 CORE-8: ein Eintrag zugleich Datei und Ordner eines anderen
/// (auch ohne Gross-/Kleinschreibung) wird abgelehnt.
#[test]
fn datei_und_ordner_gleichnamig() {
    use PathRejection::*;
    assert_eq!(
        check_path_set(["a", "a/b.wgsl"]),
        Err(FileDirConflict("a".into(), "a/b.wgsl".into()))
    );
    assert_eq!(
        check_path_set(["a/b.wgsl", "A"]),
        Err(FileDirConflict("A".into(), "a/b.wgsl".into()))
    );
    assert_eq!(
        check_path_set(["shaders/x", "Shaders/x/y.wgsl"]),
        Err(FileDirConflict(
            "shaders/x".into(),
            "Shaders/x/y.wgsl".into()
        ))
    );
    assert_eq!(check_path_set(["a/b.wgsl", "a/c.wgsl", "ab"]), Ok(()));
    let mut m = example();
    let h = "0".repeat(64);
    m.files.insert("shaders".into(), h.clone());
    m.files.insert("shaders/x.wgsl".into(), h);
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter().any(|x| matches!(
            x,
            ManifestError::Path {
                why: FileDirConflict(..),
                ..
            }
        )),
        "{e:?}"
    );
}

/// Review r1 CORE-7: die Zeichenpruefung laeuft fuer alle Texte; das
/// Beispiel laesst sich als TOML-Baum darstellen (sonst greift fail closed).
#[test]
fn texte_werden_immer_geprueft() {
    let m = example();
    assert!(toml::Value::try_from(&m).is_ok());
    let mut m = example();
    let p = m.params.values_mut().next().expect("Param im Beispiel");
    p.label.de = Some("Sta\u{202E}erke".to_string());
    let e = errs(&m, Origin::Dev);
    assert!(
        e.iter().any(|x| matches!(
            x,
            ManifestError::Invisible {
                codepoint: 0x202E,
                ..
            }
        )),
        "{e:?}"
    );
}
