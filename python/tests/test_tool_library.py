import os
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))

LIBRARY = """format_version = 1

[tool 4]
kind = FlatEndMill
diameter_mm = 6
flute_length_mm = 20
corner_radius_mm = 0
shank_diameter_mm = 6
stickout_mm = 30
holder_diameter_mm = 20
rpm = 10000
feed_mm_min = 1200
plunge_mm_min = 300
"""


def test_tool_library_round_trips_text_byte_for_byte():
    import calibr_py

    library = calibr_py.tool_library(LIBRARY)

    assert library["text"] == LIBRARY
    assert [tool["id"] for tool in library["tools"]] == [4]
    assert library["tools"][0]["diameter_mm"] == 6.0


def test_tool_library_rejects_a_future_format():
    import calibr_py

    with pytest.raises(ValueError, match="format_version"):
        calibr_py.tool_library(LIBRARY.replace("format_version = 1", "format_version = 2"))


def test_cam_generate_accepts_tool_id_from_library(tmp_path):
    part = tmp_path / "starter.calibr"
    library = tmp_path / "shop.calibr-tools"
    program = tmp_path / "out.nc"
    library.write_text(LIBRARY)
    subprocess.run([CALIBR, "new", str(part)], check=True)
    part.write_text(part.read_text().replace("active_config 1", "active_config 2"))

    subprocess.run(
        [CALIBR, "cam", str(part), "-o", str(program), "--tools", str(library), "--tool-id", "4"],
        check=True,
    )

    assert "T04 M06" in program.read_text()
