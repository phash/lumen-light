"""Sync-Test: backend/schemas/default-presets.json (Single Source fuer den
Desktop, N7) gegen `app.auth._DEFAULT_PRESETS` (Web-JIT-Provisioning).

Reine Logik, keine DB. Prueft Namen, Reihenfolge und Werte; Felder, die
auth.py nicht setzt, duerfen auch in der JSON nicht stehen."""
import json
from pathlib import Path

from app.auth import _DEFAULT_PRESETS

_JSON_PATH = Path(__file__).resolve().parents[1] / "schemas" / "default-presets.json"

# Stabile Schluessel (Spec N7 "Default-Presets: Datenquelle"), nie aendern.
_KEYS = [
    "neutral", "punchy", "soft-mood", "bw-prep", "portrait", "landscape",
    "city", "nature", "animals", "sport", "macro", "astro", "food",
    "wedding", "indoor", "concert", "beach", "snow", "autumn",
    "architecture-detail",
]


def _load() -> dict:
    with _JSON_PATH.open(encoding="utf-8") as fh:
        return json.load(fh)


def test_version_und_anzahl():
    data = _load()
    assert data["version"] == 1
    assert len(data["presets"]) == 20
    assert len(_DEFAULT_PRESETS) == 20


def test_namen_in_gleicher_reihenfolge():
    data = _load()
    assert [p["name"] for p in data["presets"]] == [
        p["name"] for p in _DEFAULT_PRESETS
    ]


def test_adjustments_gleich():
    data = _load()
    for got, want in zip(data["presets"], _DEFAULT_PRESETS, strict=True):
        name = want["name"]
        assert set(got["adjustments"]) == set(want["adjustments"]), name
        for key, value in want["adjustments"].items():
            assert got["adjustments"][key] == value, f"{name}.{key}"


def test_schluessel_eindeutig_und_wie_spec():
    keys = [p["key"] for p in _load()["presets"]]
    assert len(set(keys)) == len(keys)
    assert keys == _KEYS


def test_nur_bekannte_felder():
    # version 1: kein versionAdded, keine Masken/Geometrie (auth.py setzt keine).
    for p in _load()["presets"]:
        assert set(p) == {"key", "name", "adjustments"}, p["key"]
