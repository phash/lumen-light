"""H1: Prozessversion (processVersion) in Adjustments — Lightroom-Semantik.

Preset ohne Version (null/fehlend) bleibt null; 1, 2, null gueltig;
alles andere 422."""
import pytest
from pydantic import ValidationError

from app.schemas import Adjustments

ZERO_ADJ = {
    "exposure": 0.0, "contrast": 0.0, "highlights": 0.0, "shadows": 0.0,
    "whites": 0.0, "blacks": 0.0, "temperature": 0.0, "tint": 0.0,
    "vibrance": 0.0, "saturation": 0.0,
}


# ----- Schema -----

def test_fehlendes_feld_im_preset_ist_nicht_gesetzt():
    assert Adjustments.model_validate({}).processVersion is None
    # null wird serialisiert, kein eingesetzter Default.
    assert Adjustments.model_validate(ZERO_ADJ).model_dump()["processVersion"] is None


def test_null_und_version_2_sind_gueltig():
    assert Adjustments.model_validate({"processVersion": None}).processVersion is None
    adj = Adjustments.model_validate({"processVersion": 2})
    assert adj.processVersion == 2
    assert adj.model_dump()["processVersion"] == 2


@pytest.mark.parametrize("value", [0, 3, "2"])
def test_ungueltige_version_wird_abgelehnt(value):
    with pytest.raises(ValidationError):
        Adjustments.model_validate({"processVersion": value})
