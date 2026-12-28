import json
import math
import os
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))


def test_regen_returns_digest_for_starter_part(tmp_path):
    import calibr_py

    part = tmp_path / "starter.calibr"
    subprocess.run([CALIBR, "new", str(part)], check=True)

    report = calibr_py.regen(str(part))

    cli = subprocess.run(
        [CALIBR, "regen", str(part), "--json"], check=True, capture_output=True, text=True
    )
    assert report["digest"]
    assert report == json.loads(cli.stdout)


def test_regen_opens_a_step_file(tmp_path):
    import calibr_py

    part = tmp_path / "starter.calibr"
    subprocess.run([CALIBR, "new", str(part)], check=True)
    step = tmp_path / "starter.step"
    subprocess.run([CALIBR, "convert", str(part), str(step)], check=True)

    report = calibr_py.regen(str(step))

    assert report["digest"]
    assert report.keys() - {"history_notice"} == calibr_py.regen(str(part)).keys()


def test_regen_reports_why_a_step_file_opened_as_geometry(tmp_path):
    import calibr_py

    part = tmp_path / "starter.calibr"
    subprocess.run([CALIBR, "new", str(part)], check=True)
    step = tmp_path / "starter.step"
    subprocess.run([CALIBR, "convert", str(part), str(step)], check=True)
    plain = "\n".join(line for line in step.read_text().splitlines() if "CALIBR1" not in line)
    step.write_text(plain + "\n")

    report = calibr_py.regen(str(step))

    assert report["history_notice"] == "no Calibr history in this file"
    assert "history_notice" not in calibr_py.regen(str(part))


def test_regen_raises_for_missing_file(tmp_path):
    import calibr_py

    try:
        calibr_py.regen(str(tmp_path / "absent.calibr"))
    except ValueError as error:
        assert "absent.calibr" in str(error)
    else:
        raise AssertionError("expected ValueError")


def test_regen_evaluates_a_pipe(tmp_path):
    import calibr_py

    part = tmp_path / "pipe.calibr"
    part.write_text(
        'calibr 1\nunits mm\nlifecycle in_work\nbody 1 "P"\n'
        'feature 1 pipe "P" body=1 {\n'
        " start = [0 mm, 0 mm, 0 mm]\n end = [100 mm, 0 mm, 0 mm]\n"
        " outer_diameter = 10 mm\n wall_thickness = 1 mm\n}\n"
    )

    report = calibr_py.regen(str(part))

    assert report["bodies"][0]["volume_mm3"] == pytest.approx(900 * math.pi, rel=1e-5)


def test_regen_scales_a_body(tmp_path):
    import calibr_py

    part = tmp_path / "scaled.calibr"
    part.write_text(
        'calibr 1\nunits mm\nlifecycle in_work\nbody 1 "B"\n'
        'feature 1 box "Base" body=1 { width = 10 mm; depth = 20 mm; height = 30 mm }\n'
        'feature 2 scale "S" body=1 deps=1 { factor = 2 }\n'
    )

    report = calibr_py.regen(str(part))

    cli = subprocess.run(
        [CALIBR, "regen", str(part), "--json"], check=True, capture_output=True, text=True
    )
    assert report == json.loads(cli.stdout)
    assert [round(body["volume_mm3"], 6) for body in report["bodies"]] == [48000.0]
