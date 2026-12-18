"""Contract-Vektoren Batch-Apply (N7 Task 11): der Desktop-Katalog
(`lumen_catalog::batch::apply_batch`) muss aus denselben Eingaben (Preset,
Gruppen, Basis) dieselben Edit-States erzeugen wie der Server-Weg
`POST /presets/{id}/apply` + `GET /images/{id}/edit`.

Genau 12 Faelle ueber den echten Endpoint. Mit `LUMEN_WRITE_BATCH_VECTORS=<pfad>`
schreibt der Test `{cases: [{name, preset, groups, base, expected}]}` dorthin,
sonst vergleicht er mit der eingecheckten Datei (Drift-Gate in `ci.sh`).
Kein Produktionscode geaendert."""
import json
import os
from pathlib import Path

from tests.s3_upload import upload_via_init

_FIXTURE = (
    Path(__file__).resolve().parents[2]
    / "desktop" / "crates" / "lumen-catalog" / "tests" / "fixtures" / "batch_vectors.json"
)

_JPEG_BYTES = b"\xff\xd8\xff\xe0fake-image-bytes"

ALL_GROUPS = ["tone", "color", "hsl", "curve", "detail", "masks", "crop", "lens"]
DEFAULT_GROUPS = ["tone", "color", "hsl", "curve", "detail", "masks"]

ZERO_ADJ = {
    "exposure": 0.0, "contrast": 0.0, "highlights": 0.0, "shadows": 0.0,
    "whites": 0.0, "blacks": 0.0, "temperature": 0.0, "tint": 0.0,
    "vibrance": 0.0, "saturation": 0.0,
}


def _adj(**kw) -> dict:
    return {**ZERO_ADJ, **kw}


def _local(exposure=0.0, contrast=0.0, saturation=0.0, temperature=0.0) -> dict:
    return {
        "exposure": exposure, "contrast": contrast,
        "saturation": saturation, "temperature": temperature,
    }


def _linear(i: int) -> dict:
    return {
        "type": "linear",
        "mask": {
            "p1": {"u": 0.1 + 0.05 * i, "v": 0.2},
            "p2": {"u": 0.9, "v": 0.7 - 0.05 * i},
            "feather": 0.3,
        },
        "localAdj": _local(exposure=0.25 * (i + 1), contrast=-0.1),
    }


def _radial(i: int) -> dict:
    return {
        "type": "radial",
        "mask": {
            "center": {"u": 0.3 + 0.1 * i, "v": 0.5},
            "rx": 0.25, "ry": 0.15 + 0.05 * i, "feather": 0.4,
        },
        "localAdj": _local(saturation=0.2, temperature=-0.1 * i),
    }


def _hsl() -> dict:
    kanal = ["red", "orange", "yellow", "green", "aqua", "blue", "violet", "magenta"]
    return {
        "hue": {k: (0.05 * n if n % 2 else 0.0) for n, k in enumerate(kanal)},
        "saturation": {k: (-0.1 if k == "blue" else 0.0) for k in kanal},
        "luminance": {k: (0.2 if k == "orange" else 0.0) for k in kanal},
    }


def _geometry() -> dict:
    return {
        "crop": {"x0": 0.05, "y0": 0.1, "x1": 0.95, "y1": 0.85},
        "straightenAngle": 0.12,
        "lensCorrection": {"distortion": 0.2, "vignette": -0.3, "tcaR": 0.01, "tcaB": -0.02},
        "lensProfileId": "canon-eos-600d-kit-wide",
        "manualLensOverride": True,
    }


def _base_state(adjustments: dict, **extra) -> dict:
    state = {"adjustments": adjustments, "masks": []}
    state.update(extra)
    return state


def _cases() -> list[dict]:
    """(name, preset-Body ohne Namen, Gruppen, Basis oder None)."""
    look = {"adjustments": _adj(exposure=0.5, contrast=0.2, temperature=0.1)}
    base_geo = _base_state(
        _adj(exposure=0.3, processVersion=2),
        crop={"x0": 0.2, "y0": 0.2, "x1": 0.8, "y1": 0.9},
        straightenAngle=-0.5,
        lensCorrection={"distortion": -0.1, "vignette": 0.2, "tcaR": 0.0, "tcaB": 0.0},
        lensProfileId="canon-eos-600d-kit-wide",
        manualLensOverride=False,
    )
    return [
        ("ohne_pv_default_ohne_edit", look, DEFAULT_GROUPS, None),
        ("ohne_pv_default_basis_pv2", look, DEFAULT_GROUPS,
         _base_state(_adj(exposure=1.0, temperature=0.3, processVersion=2))),
        ("ohne_pv_default_basis_ohne_pv", look, DEFAULT_GROUPS,
         _base_state(_adj(exposure=-0.4, saturation=0.2))),
        ("pv1_default_basis_pv2",
         {"adjustments": _adj(exposure=0.3, processVersion=1)}, DEFAULT_GROUPS,
         _base_state(_adj(contrast=0.4, processVersion=2))),
        ("pv1_nur_color_basis_pv2",
         {"adjustments": _adj(temperature=-0.2, tint=0.1, processVersion=1)}, ["color"],
         _base_state(_adj(contrast=0.4, temperature=0.5, processVersion=2))),
        ("pv2_alle_gruppen_basis_geometrie",
         {"adjustments": _adj(exposure=0.7, sharpness=0.4, localContrast=0.2,
                              noiseReduction=0.3, processVersion=2,
                              toneCurve={"points": [{"x": 0, "y": 0}, {"x": 0.5, "y": 0.6},
                                                    {"x": 1, "y": 1}]}),
          "masks": [_linear(0), _radial(0)],
          "geometry": _geometry()},
         ALL_GROUPS, base_geo),
        ("nur_tone",
         {"adjustments": _adj(exposure=-0.6, highlights=-0.3, temperature=0.4, vibrance=0.3)},
         ["tone"],
         _base_state(_adj(temperature=0.25, vibrance=-0.1, processVersion=2))),
        ("nur_masks_preset_ohne_masken",
         {"adjustments": _adj(exposure=0.9)}, ["masks"],
         _base_state(_adj(exposure=0.1, processVersion=2), masks=[_linear(1), _radial(1)])),
        ("nur_masks_preset_4_plus_4",
         {"adjustments": _adj(),
          "masks": [_linear(i) for i in range(4)] + [_radial(i) for i in range(4)]},
         ["masks"],
         _base_state(_adj(exposure=0.2, processVersion=2), masks=[_radial(2)])),
        ("default_preset_hsl_basis_ohne_hsl",
         {"adjustments": _adj(vibrance=0.15, hsl=_hsl())}, DEFAULT_GROUPS,
         _base_state(_adj(exposure=0.05, processVersion=2, hsl=None))),
        ("alle_gruppen_preset_ohne_geometrie",
         {"adjustments": _adj(contrast=-0.25)}, ALL_GROUPS, base_geo),
        ("default_zwei_bilder_ohne_edit",
         {"adjustments": _adj(shadows=0.35, blacks=-0.1, saturation=0.2)}, DEFAULT_GROUPS, None),
    ]


async def _make_ready_image(client, headers) -> str:
    init = await client.post(
        "/api/v1/images",
        headers=headers,
        json={"filename": "x.jpg", "contentType": "image/jpeg", "sizeBytes": len(_JPEG_BYTES)},
    )
    assert init.status_code == 201, init.text
    image_id = init.json()["id"]
    upload_via_init(init.json(), _JPEG_BYTES, "image/jpeg")
    conf = await client.post(f"/api/v1/images/{image_id}/confirm", headers=headers)
    assert conf.status_code == 200, conf.text
    return image_id


async def _edit(client, headers, image_id) -> dict:
    r = await client.get(f"/api/v1/images/{image_id}/edit", headers=headers)
    assert r.status_code == 200, r.text
    body = r.json()
    del body["revision"]
    return body


async def _run_case(client, headers, n: int, name, preset, groups, base) -> dict:
    r = await client.post(
        "/api/v1/presets", headers=headers, json={"name": f"Vektor {n} {name}", **preset}
    )
    assert r.status_code == 201, r.text
    preset_id = r.json()["id"]
    images = [await _make_ready_image(client, headers)]
    if base is None:
        # Bild ohne Edit: zwei Bilder in einem Aufruf (Fall 12, fuer die
        # uebrigen Faelle ohne Basis harmlos gleich).
        images.append(await _make_ready_image(client, headers))
    else:
        put = await client.put(
            f"/api/v1/images/{images[0]}/edit?revision=0", headers=headers, json=base
        )
        assert put.status_code == 200, put.text
    r = await client.post(
        f"/api/v1/presets/{preset_id}/apply",
        headers=headers,
        json={"imageIds": images, "groups": groups},
    )
    assert r.status_code == 200, r.text
    assert r.json() == {"applied": len(images), "total": len(images)}
    states = [await _edit(client, headers, i) for i in images]
    assert all(s == states[0] for s in states), name
    return {"name": name, "preset": preset, "groups": groups, "base": base, "expected": states[0]}


async def test_batch_vectors(client, user_a):
    headers = user_a["headers"]
    cases = [
        await _run_case(client, headers, n, *c) for n, c in enumerate(_cases(), start=1)
    ]
    assert len(cases) == 12
    data = {"cases": cases}
    # Erwartungen, die die Vektoren tragen muessen (Spec-Faelle 3, 4, 5, 8, 11).
    by_name = {c["name"]: c["expected"] for c in cases}
    assert by_name["ohne_pv_default_basis_ohne_pv"]["adjustments"]["processVersion"] == 1
    assert by_name["pv1_default_basis_pv2"]["adjustments"]["processVersion"] == 1
    assert by_name["pv1_nur_color_basis_pv2"]["adjustments"]["processVersion"] == 2
    assert by_name["nur_masks_preset_ohne_masken"]["masks"] == []
    assert by_name["alle_gruppen_preset_ohne_geometrie"]["crop"] is None
    assert by_name["alle_gruppen_preset_ohne_geometrie"]["lensCorrection"] is None
    target = os.environ.get("LUMEN_WRITE_BATCH_VECTORS")
    if target:
        Path(target).write_text(
            json.dumps(data, indent=1, ensure_ascii=False, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        return
    assert _FIXTURE.exists(), f"Vektor-Datei fehlt: {_FIXTURE}"
    stored = json.loads(_FIXTURE.read_text(encoding="utf-8"))
    assert stored == data, "Server-Verhalten weicht von batch_vectors.json ab (Drift)"
