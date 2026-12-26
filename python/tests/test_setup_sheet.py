AXIS = [0.0, 0.0, 1.0]


def endmill(tool_id):
    return {
        "id": tool_id,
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


def operation(name, tool_id, y):
    moves = [
        {"Rapid": {"target": [-10.0, y, 20.0], "axis": AXIS}},
        {"Linear": {"target": [-10.0, y, 8.0], "feed_mm_min": 300.0, "axis": AXIS}},
        {"Linear": {"target": [30.0, y, 8.0], "feed_mm_min": 1200.0, "axis": AXIS}},
        {"Rapid": {"target": [30.0, y, 20.0], "axis": AXIS}},
    ]
    return {
        "name": name,
        "kind": "Contour2d",
        "plane": "Xy",
        "tool": endmill(tool_id),
        "coolant": True,
        "safe_z_mm": 20.0,
        "moves": moves,
    }


def test_setup_sheet_lists_each_tool_once_in_first_use_order():
    import calibr_py

    program = {
        "program_number": 1001,
        "name": "SHEET",
        "wcs": {"offset": "G54", "origin_mm": [0.0, 0.0, 0.0], "orientation_deg": [0.0, 0.0, 0.0]},
        "stock": {"BoxStock": {"min_mm": [0.0, 0.0, 0.0], "max_mm": [20.0, 10.0, 10.0]}},
        "operations": [operation("A", 7, 3.0), operation("B", 3, 7.0), operation("C", 7, 3.0)],
    }
    target = [[0.0, 0.0, 8.0], [20.0, 0.0, 8.0], [20.0, 10.0, 8.0], [0.0, 10.0, 8.0]]

    sheet = calibr_py.setup_sheet(
        program,
        target,
        [[0, 1, 2], [0, 2, 3]],
        dialect="Fanuc",
        min_rapid_z_mm=10.0,
        gouge_tol_mm=0.05,
        collision_tol_mm=0.05,
        dexel_resolution_mm=0.5,
    )

    assert sheet["tool_ids"] == [7, 3]
    assert sheet["passed"], sheet["text"]
    assert "SHEET" in sheet["text"]


def test_setup_sheet_fails_a_program_that_leaves_a_strip_uncut():
    import calibr_py

    program = {
        "program_number": 1002,
        "name": "STRIP",
        "wcs": {"offset": "G54", "origin_mm": [0.0, 0.0, 0.0], "orientation_deg": [0.0, 0.0, 0.0]},
        "stock": {"BoxStock": {"min_mm": [0.0, 0.0, 0.0], "max_mm": [20.0, 10.0, 10.0]}},
        "operations": [operation("A", 7, 3.0)],
    }
    target = [[0.0, 0.0, 8.0], [20.0, 0.0, 8.0], [20.0, 10.0, 8.0], [0.0, 10.0, 8.0]]

    sheet = calibr_py.setup_sheet(
        program,
        target,
        [[0, 1, 2], [0, 2, 3]],
        dialect="Fanuc",
        min_rapid_z_mm=10.0,
        gouge_tol_mm=0.05,
        collision_tol_mm=0.05,
        dexel_resolution_mm=0.5,
    )

    assert not sheet["passed"]
    assert "Uncut material check: FAILED" in sheet["text"], sheet["text"]
