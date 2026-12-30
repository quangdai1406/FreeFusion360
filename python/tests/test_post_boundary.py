from pathlib import Path

import pytest

FANUC = Path(__file__).resolve().parents[2] / "crates" / "calibr-cam" / "posts" / "fanuc.post"
AXIS = [0.0, 0.0, 1.0]


def program():
    tool = {
        "id": 1,
        "kind": "FlatEndMill",
        "diameter_mm": 6.0,
        "flute_length_mm": 20.0,
        "corner_radius_mm": 0.0,
        "shank_diameter_mm": 6.0,
        "stickout_mm": 30.0,
        "holder_diameter_mm": 20.0,
        "rpm": 10000.0,
        "feed_mm_min": 1200.0,
        "plunge_mm_min": 300.0,
    }
    moves = [
        {"Rapid": {"target": [0.0, 0.0, 10.0], "axis": AXIS}},
        {"Linear": {"target": [0.0, 0.0, 0.0], "feed_mm_min": 300.0, "axis": AXIS}},
        {"Linear": {"target": [10.0, 0.0, 0.0], "feed_mm_min": 1200.0, "axis": AXIS}},
        {"Rapid": {"target": [10.0, 0.0, 10.0], "axis": AXIS}},
    ]
    return {
        "program_number": 1001,
        "name": "BOUNDARY",
        "wcs": {"offset": "G54", "origin_mm": [0.0, 0.0, 0.0], "orientation_deg": [0.0, 0.0, 0.0]},
        "stock": {"BoxStock": {"min_mm": [0.0, 0.0, 0.0], "max_mm": [20.0, 20.0, 5.0]}},
        "operations": [
            {
                "name": "SLOT",
                "kind": "Contour2d",
                "plane": "Xy",
                "tool": tool,
                "coolant": True,
                "safe_z_mm": 10.0,
                "moves": moves,
            }
        ],
    }


def test_post_returns_gcode_and_lint_report():
    import calibr_py

    result = calibr_py.post(FANUC.read_text(), "Fanuc", program(), 5.0)

    assert result.keys() == {"gcode", "lint"}
    assert "M05" in result["gcode"]
    assert "(NOT CHECKED: " in result["gcode"]
    assert result["lint"]["passed"], result["lint"]["warnings"]


def test_post_refuses_a_template_without_spindle_stop():
    import calibr_py

    template = FANUC.read_text().replace("[spindle_off]\nM05", "[spindle_off]\n(NO STOP)")

    with pytest.raises(ValueError, match="safety lint failed: .*missing M05"):
        calibr_py.post(template, "Fanuc", program(), 5.0)


def test_post_refuses_a_rapid_below_the_minimum_height():
    import calibr_py

    with pytest.raises(ValueError, match="safety lint failed: .*below min_rapid_z_mm"):
        calibr_py.post(FANUC.read_text(), "Fanuc", program(), 50.0)


def test_post_refuses_a_rapid_into_stock():
    import calibr_py

    part = program()
    part["operations"][0]["moves"].append({"Rapid": {"target": [0.0, 10.0, 2.0], "axis": AXIS}})

    with pytest.raises(ValueError, match="rapid into stock in 'SLOT'"):
        calibr_py.post(FANUC.read_text(), "Fanuc", part, 0.0)


def test_post_refuses_a_tilted_tool_axis():
    import calibr_py

    part = program()
    tilted = {"target": [10.0, 10.0, 0.0], "feed_mm_min": 1200.0, "axis": [0.0, 0.6, 0.8]}
    part["operations"][0]["moves"].append({"Linear": tilted})

    with pytest.raises(ValueError, match="not checked: the program has tilted tool axis moves"):
        calibr_py.post(FANUC.read_text(), "Fanuc", part, 0.0)


def test_post_refuses_a_plane_the_stock_check_cannot_judge():
    import calibr_py

    part = program()
    part["operations"][0]["plane"] = "Xz"

    with pytest.raises(ValueError, match="not checked: .*G17 XY operations only"):
        calibr_py.post(FANUC.read_text(), "Fanuc", part, 0.0)


def test_post_doc_names_what_is_checked():
    import calibr_py

    assert "rapids into stock" in calibr_py.post.__doc__
    assert "not flute length" in calibr_py.post.__doc__


def test_post_rejects_an_unknown_dialect():
    import calibr_py

    with pytest.raises(ValueError, match="Okuma"):
        calibr_py.post(FANUC.read_text(), "Okuma", program(), 5.0)


def test_post_refuses_a_rapid_from_the_deep_end_of_the_previous_operation():
    import calibr_py

    part = program()
    first = part["operations"][0]
    first["moves"] = first["moves"][:-1]
    move = {"Rapid": {"target": [10.0, 18.0, 10.0], "axis": AXIS}}
    part["operations"].append({**first, "name": "NEXT", "moves": [move]})

    with pytest.raises(ValueError, match="rapid into stock in 'NEXT'"):
        calibr_py.post(FANUC.read_text(), "Fanuc", part, 0.0)
