import pytest


def endmill(tool_id=1, diameter=10.0):
    return {
        "id": tool_id,
        "kind": "FlatEndMill",
        "diameter_mm": diameter,
        "flute_length_mm": 25.0,
        "corner_radius_mm": 0.0,
        "shank_diameter_mm": diameter,
        "stickout_mm": 40.0,
        "holder_diameter_mm": 30.0,
        "rpm": 8000.0,
        "feed_mm_min": 800.0,
        "plunge_mm_min": 200.0,
    }


ROW = {
    "source": "ARITHMETIC CHECK, NOT CATALOG DATA",
    "tool_kind": "FlatEndMill",
    "material": "TEST",
    "diameter_min_mm": 6.0,
    "diameter_max_mm": 12.0,
    "vc_m_min": 100.0,
    "fz_mm": 0.05,
}


def test_advice_uses_formula_for_row_inside_range():
    import calibr_py

    advice = calibr_py.advise([ROW], endmill(), 4, "TEST")

    assert advice["rpm"] == pytest.approx(3183.1, abs=0.1)
    assert advice["feed_mm_min"] == pytest.approx(636.6, abs=0.1)
    assert advice["source"] == ROW["source"]


def test_advice_is_none_outside_the_table():
    import calibr_py

    assert calibr_py.advise([ROW], endmill(), 4, "UNKNOWN") is None
    assert calibr_py.advise([ROW], endmill(diameter=16.0), 4, "TEST") is None


def test_advice_is_limited_to_the_spindle():
    import calibr_py

    advice = calibr_py.advise([ROW], endmill(), 4, "TEST", max_rpm=1000.0)

    assert advice["rpm"] == pytest.approx(1000.0)
    assert advice["feed_mm_min"] == pytest.approx(200.0, abs=0.1)
