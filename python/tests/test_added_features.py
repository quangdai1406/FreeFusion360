import os
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))
HEAD = 'calibr 1\nunits mm\nlifecycle in_work\nbody 1 "B"\n'
PARTS = {
    "coil": 'feature 1 coil "C" body=1 {\n coil_diameter = 30 mm\n pitch = 8 mm\n'
    " turns = 3\n section_diameter = 3 mm\n}\n",
    "emboss": 'feature 1 cylinder "C" body=1 {\n radius = 10 mm\n height = 40 mm\n}\n'
    'feature 2 emboss "E" body=1 deps=1 { face = "face:1:0:side:0", at = [0 mm, 10 mm, 20 mm],'
    " width = 6 mm, height = 8 mm, depth = 1 mm }\n",
    "press_pull": 'feature 1 box "Base" body=1 { width = 10 mm; depth = 20 mm; height = 30 mm }\n'
    'feature 2 press_pull "P" body=1 deps=1 { face = face:1:0:cap_end:0; distance = 5 mm }\n',
}


@pytest.mark.parametrize("name", sorted(PARTS))
def test_feature_survives_save_and_reload(tmp_path, name):
    import calibr_py

    part = tmp_path / f"{name}.calibr"
    part.write_text(HEAD + PARTS[name])
    saved = tmp_path / f"{name}.step"
    subprocess.run([CALIBR, "convert", str(part), str(saved)], check=True)

    first, second = (calibr_py.regen(str(path))["bodies"] for path in (part, saved))

    assert [body["id"] for body in second] == [1]
    assert second[0]["volume_mm3"] == pytest.approx(first[0]["volume_mm3"], rel=1e-9)
    assert first[0]["volume_mm3"] > 0
