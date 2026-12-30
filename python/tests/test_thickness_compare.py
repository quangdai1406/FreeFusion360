import csv
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CALIBR = os.environ.get("CALIBR_BIN", str(ROOT / "target" / "debug" / "calibr"))
TOOL = ROOT / "python" / "calibr" / "thickness_compare.py"

BLOCK = (
    'calibr 1\nunits mm\nlifecycle in_work\nbody 1 "Block"\n'
    'feature 1 box "Base" body=1 { width = 100 mm; depth = 60 mm; height = 40 mm }\n'
)
CUBE = BLOCK.replace("100 mm", "50 mm").replace("60 mm", "50 mm").replace("40 mm", "20 mm")
SPLIT = (
    'feature 2 split_body "Cut" body=1 deps=1 { target = 1; new_body = 2; '
    "plane_origin = [40 mm, 0 mm, 0 mm]; plane_normal = [1, 0, 0] }\n"
)
BLOCK_ESTIMATE = 3 * 30000 / 42800
CUBE_ESTIMATE = 3 * 30000 / 34000

HEADER = "part,tool_type,sheet_mm,point,measured_mm"
PARTS = (
    "part,file,frame_centre,frame_u,frame_v,frame_width_mm,frame_height_mm\n"
    'block,block.calibr,"50,30,0","1,0,0","0,1,0",200,150\n'
    'cube,cube.calibr,"25, 25, 0","1,0,0","0,1,0",200,150\n'
    'two,two.calibr,"50,30,0","1,0,0","0,1,0",200,150\n'
)
GOOD = [HEADER, "block,male,3,a,1.9", "cube,male,3,a,2.5", "block,male,3,b,2.4"]


@pytest.fixture
def work(tmp_path):
    folder = tmp_path / "data folder"
    folder.mkdir()
    (folder / "block.calibr").write_text(BLOCK)
    (folder / "cube.calibr").write_text(CUBE)
    (folder / "two.calibr").write_text(BLOCK + SPLIT)
    (folder / "parts.csv").write_text(PARTS)
    return folder


def measured(folder, lines, newline="\n", encoding="utf-8"):
    path = folder / "measured.csv"
    path.write_bytes((newline.join(lines) + newline).encode(encoding))
    return path


def run(folder, *extra, calibr=CALIBR, env=None):
    command = [sys.executable, str(TOOL), str(folder / "measured.csv"), str(folder / "parts.csv")]
    if calibr is not None:
        command += ["--calibr", calibr]
    return subprocess.run(
        command + list(extra), capture_output=True, encoding="utf-8", env=env, cwd=folder.parent
    )


def table(path):
    with open(path, newline="", encoding="utf-8-sig") as handle:
        return list(csv.DictReader(handle))


def refused(result, *expect):
    assert result.returncode != 0, result.stdout
    assert result.stdout == ""
    assert "Traceback" not in result.stderr
    for text in ("error:",) + expect:
        assert text in result.stderr


def test_compare_reports_each_point(work):
    measured(work, GOOD)
    (work.parent / "block.calibr").write_text(CUBE)
    out = work / "diff.csv"

    result = run(work, "--out", str(out))

    assert result.returncode == 0, result.stderr
    rows = table(out)
    assert [(r["part"], r["point"], r["measured_mm"]) for r in rows] == [
        ("block", "a", "1.9"),
        ("cube", "a", "2.5"),
        ("block", "b", "2.4"),
    ]
    wanted = [BLOCK_ESTIMATE, CUBE_ESTIMATE, BLOCK_ESTIMATE]
    for row, estimate in zip(rows, wanted):
        assert float(row["estimate_mm"]) == pytest.approx(estimate, abs=1e-6)
        assert float(row["difference_mm"]) == pytest.approx(
            float(row["measured_mm"]) - estimate, abs=1e-6
        )
    assert "largest difference: 0.297196 mm at part 'block', point 'b'" in result.stdout
    assert "average for the whole part" in result.stdout
    assert "not compared with real parts" not in result.stdout


def test_largest_difference_keeps_its_sign(work):
    measured(work, [HEADER, "block,male,3,thin,1.6", "block,male,3,thick,2.3"])

    result = run(work)

    assert result.returncode == 0, result.stderr
    assert "largest difference: -0.502804 mm at part 'block', point 'thin'" in result.stdout


def test_each_sheet_thickness_gets_its_own_estimate(work):
    measured(work, [HEADER, "block,male,3,a,2", "block,male,6,a,4"])
    out = work / "diff.csv"

    assert run(work, "--out", str(out)).returncode == 0

    estimates = [float(r["estimate_mm"]) for r in table(out)]
    assert estimates == pytest.approx([BLOCK_ESTIMATE, 2 * BLOCK_ESTIMATE], abs=1e-6)


@pytest.mark.parametrize(
    "row, column",
    [
        ("block,male,3,a,", "measured_mm"),
        ("block,male,3,a,thin", "measured_mm"),
        ("block,male,3,a,nan", "measured_mm"),
        ("block,male,3,a,inf", "measured_mm"),
        ("block,male,3,a,1e999", "measured_mm"),
        ("block,male,3,a,0", "measured_mm"),
        ("block,male,3,a,-1.9", "measured_mm"),
        ("block,male,3,a,1_9", "measured_mm"),
        ("block,male,3,a,\uff11.9", "measured_mm"),
        ('block,male,3,a,"1,9"', "measured_mm"),
        ("block,male,3,a,1.9 mm", "measured_mm"),
        ("block,male,0,a,1.9", "sheet_mm"),
        ("block,mail,3,a,1.9", "tool_type"),
        ("block,male,3,,1.9", "point"),
        (",male,3,a,1.9", "part"),
    ],
)
def test_compare_refuses_a_bad_value(work, row, column):
    measured(work, GOOD + [row])
    out = work / "diff.csv"

    result = run(work, "--out", str(out), calibr=str(work / "no-such-program"))

    refused(result, "measured.csv line 5", column)
    assert not out.exists()


@pytest.mark.parametrize(
    "lines, expect",
    [
        (GOOD + ["block,male,3,a,1,9"], "line 5"),
        (GOOD + ["block,male,3,a"], "line 5"),
        (GOOD + [",,,,"], "line 5"),
        ([HEADER], "no data rows"),
        ([], "empty"),
        (["part,tool_type,sheet_mm,point", "block,male,3,a"], "columns"),
        ([HEADER + ",measured_mm", "block,male,3,a,1,2"], "columns"),
        ([line.replace(",", ";") for line in GOOD], "columns"),
        (GOOD + ['block,male,3,"a,1.9'], "line"),
        (GOOD + ["Block,male,3,a,1.9"], "'Block'"),
        (GOOD + ['block,male,3,"a,1.9', 'x",2.0'], "line break"),
    ],
)
def test_bad_measured_file_is_refused(work, lines, expect):
    measured(work, lines)

    refused(run(work, calibr=str(work / "no-such-program")), expect)


def test_file_that_is_not_utf8_is_refused(work):
    measured(work, [HEADER, "tấm,male,3,a,1.9"], encoding="utf-16")

    refused(run(work), "UTF-8")


def test_excel_bom_line_ends_and_column_order_are_read(work):
    lines = ["measured_mm,point,sheet_mm,tool_type,part", '1.9,"góc, ""A""",3,Male,block', "2.0,b,3,male,block", "2.1,b,3,male,block"]
    measured(work, lines, newline="\r\n", encoding="utf-8-sig")
    out = work / "diff.csv"

    result = run(work, "--out", str(out))

    assert result.returncode == 0, result.stderr
    assert [(r["part"], r["point"], r["measured_mm"]) for r in table(out)] == [
        ("block", 'góc, "A"', "1.9"),
        ("block", "b", "2.0"),
        ("block", "b", "2.1"),
    ]


@pytest.mark.parametrize(
    "old, new, expect",
    [
        ('"25, 25, 0"', '"25,25"', "frame_centre"),
        ('"25, 25, 0"', '"25,25,0,0"', "frame_centre"),
        ('"25, 25, 0"', '"25,25,nan"', "frame_centre"),
        ('"25, 25, 0"', "25,25,0", "line 3"),
        ('200,150\ntwo', '0,150\ntwo', "frame_width_mm"),
        ("two,two.calibr", "cube,two.calibr", "'cube'"),
        ("cube.calibr", "cu\x00be.calibr", "control character"),
    ],
)
def test_bad_parts_file_is_refused(work, old, new, expect):
    measured(work, GOOD)
    (work / "parts.csv").write_text(PARTS.replace(old, new))

    refused(run(work, calibr=str(work / "no-such-program")), "parts.csv", expect)


def test_negative_vector_value_reaches_the_cli_as_a_value(work):
    measured(work, [HEADER, "block,male,3,a,1.9"])
    (work / "parts.csv").write_text(PARTS.replace('"1,0,0","0,1,0",200,150\ncube', '"-1,0,0","0,-1,0",200,150\ncube'))

    result = run(work)

    assert result.returncode == 0, result.stderr


@pytest.mark.parametrize(
    "row, expect",
    [
        ("block,female,3,z,1.9", "female tools are not estimated"),
        ("two,male,3,z,1.9", "thickness takes one body"),
        ("cube,male,3,z,1.9", "cube.calibr"),
    ],
)
def test_cli_refusal_reaches_the_user_and_writes_nothing(work, row, expect):
    measured(work, GOOD + [row])
    if "cube.calibr" in expect:
        (work / "cube.calibr").unlink()
    out = work / "diff.csv"
    out.write_text("old table")

    refused(run(work, "--out", str(out)), expect, "part '" + row.split(",")[0] + "'")

    assert out.read_text() == "old table"


@pytest.mark.parametrize("name", ["measured.csv", "parts.csv", "link.csv", "hard.csv", "out.calibr"])
def test_out_never_replaces_an_input(work, name):
    measured(work, GOOD)
    (work / "link.csv").symlink_to(work / "block.calibr")
    os.link(work / "cube.calibr", work / "hard.csv")
    before = {p.name: p.read_bytes() for p in work.iterdir()}

    refused(run(work, "--out", str(work / name)), "--out")

    assert {p.name: p.read_bytes() for p in work.iterdir()} == before


def test_out_in_a_missing_folder_is_an_error(work):
    measured(work, GOOD)

    refused(run(work, "--out", str(work / "none" / "diff.csv")), "--out")


def test_program_comes_from_the_environment(work):
    measured(work, GOOD)

    result = run(work, calibr=None, env={**os.environ, "CALIBR_BIN": CALIBR})

    assert result.returncode == 0, result.stderr


def test_program_comes_from_the_path(work):
    measured(work, GOOD)
    bin_dir = work / "bin"
    bin_dir.mkdir()
    (bin_dir / "calibr").symlink_to(Path(CALIBR).resolve())
    env = {k: v for k, v in os.environ.items() if k != "CALIBR_BIN"}

    result = run(work, calibr=None, env={**env, "PATH": str(bin_dir)})

    assert result.returncode == 0, result.stderr


@pytest.mark.parametrize("program", ["no-such-program", shutil.which("true"), shutil.which("echo")])
def test_unusable_program_is_a_plain_error(work, program):
    measured(work, GOOD)

    refused(run(work, calibr=program), "calibr")


@pytest.mark.parametrize(
    "answer",
    ["{}", '{"average_thickness_mm": null}', '{"average_thickness_mm": NaN}', '{"average_thickness_mm": "2"}', "[1]"],
)
def test_answer_without_a_usable_estimate_is_refused(work, answer):
    measured(work, GOOD)
    fake = work / "fake"
    fake.write_text(f"#!{sys.executable}\nprint({answer!r})\n")
    fake.chmod(0o755)

    refused(run(work, calibr=str(fake)), "no average thickness")
