import math
import os
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))
TOL_MM = 0.001


@pytest.fixture
def part(tmp_path):
    path = tmp_path / "starter.calibr"
    subprocess.run([CALIBR, "new", str(path)], check=True)
    return path


def bore(calibr_py, path):
    [face] = [face for face in calibr_py.face_points(str(path)) if face["radius_mm"] == 5.0]
    return face


def test_anchored_points_keep_model_distance_at_the_view_scale(part):
    import calibr_py

    faces = calibr_py.face_points(str(part))
    hole = bore(calibr_py, part)
    far = max(faces, key=lambda face: math.dist(face["point"][:2], hole["point"][:2]))
    anchors = [calibr_py.anchor_at(str(part), face["point"], TOL_MM) for face in (hole, far)]
    model_mm = math.dist(hole["point"][:2], far["point"][:2])

    assert model_mm > 1.0
    for scale in (1.0, 2.0):
        first, second = calibr_py.resolve_anchors(str(part), "top", [100.0, 120.0], scale, anchors)
        assert math.dist(first, second) == pytest.approx(scale * model_mm)


def test_anchor_at_rejects_a_point_with_no_face(part):
    import calibr_py

    with pytest.raises(ValueError, match="no face"):
        calibr_py.anchor_at(str(part), [1000.0, 1000.0, 1000.0], TOL_MM)


def test_anchor_at_rejects_a_tolerance_that_matches_two_faces(part):
    import calibr_py

    with pytest.raises(ValueError, match="faces within"):
        calibr_py.anchor_at(str(part), bore(calibr_py, part)["point"], 1000.0)


def test_removed_face_gives_a_dangling_anchor_error(part):
    import calibr_py

    anchor = calibr_py.anchor_at(str(part), bore(calibr_py, part)["point"], TOL_MM)
    part.write_text(part.read_text().replace("suppress 2 = false", "suppress 2 = true"))

    with pytest.raises(ValueError, match="(?i)dangling|deleted|missing"):
        calibr_py.resolve_anchors(str(part), "top", [100.0, 120.0], 1.0, [anchor])
