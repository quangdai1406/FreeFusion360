import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))
PART = """calibr 1
units mm
lifecycle in_work
body 1 "Block"
feature 1 box "Base" body=1 { width = 40 mm; depth = 30 mm; height = 20 mm }
feature 2 split_body "Cut" body=1 deps=1 {
    target = 1
    new_body = 2
    plane_origin = [10 mm, 0 mm, 0 mm]
    plane_normal = [1, 0, 0]
}
"""


def test_split_body_survives_save_and_reload(tmp_path):
    import calibr_py

    part = tmp_path / "split.calibr"
    part.write_text(PART)
    saved = tmp_path / "split.step"
    subprocess.run([CALIBR, "convert", str(part), str(saved)], check=True)

    for path in (part, saved):
        bodies = calibr_py.regen(str(path))["bodies"]
        assert [body["id"] for body in bodies] == [1, 2]
        assert [round(body["volume_mm3"], 6) for body in bodies] == [18000.0, 6000.0]
