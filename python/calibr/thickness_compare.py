import argparse
import csv
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

MEASURED_COLUMNS = ("part", "tool_type", "sheet_mm", "point", "measured_mm")
PART_COLUMNS = (
    "part",
    "file",
    "frame_centre",
    "frame_u",
    "frame_v",
    "frame_width_mm",
    "frame_height_mm",
)
OUTPUT_COLUMNS = MEASURED_COLUMNS + ("estimate_mm", "difference_mm")
NUMBER = re.compile(r"[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?")
NOTE = (
    "The estimate is one average for the whole part, not the thickness at the point. "
    "The estimate method itself is not yet validated. difference_mm = measured_mm - estimate_mm. "
    "All values are in mm."
)


CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029]")


class CompareError(Exception):
    pass


def read_rows(path, columns):
    try:
        with open(path, newline="", encoding="utf-8-sig") as handle:
            reader = csv.reader(handle, strict=True)
            table = [(reader.line_num, cells) for cells in reader]
    except UnicodeDecodeError:
        raise CompareError(f"{path} is not UTF-8 text. In Excel, save it as CSV UTF-8.") from None
    except csv.Error as error:
        raise CompareError(f"{path} line {reader.line_num}: bad CSV: {error}") from None
    except OSError as error:
        raise CompareError(f"cannot read {path}: {error.strerror}") from None
    if not any(cells for _, cells in table):
        raise CompareError(f"{path} is empty")
    header = [name.strip() for name in table[0][1]]
    if sorted(header) != sorted(columns):
        raise CompareError(f"{path}: the columns must be {','.join(columns)}")
    rows = []
    for line, cells in table[1:]:
        if not cells:
            continue
        where = f"{path} line {line}"
        if len(cells) != len(header):
            raise CompareError(
                f"{where}: {len(cells)} fields, expected {len(header)}. "
                'Write decimals with a point and put x,y,z in quotes: "0,0,1".'
            )
        values = {name: cell.strip() for name, cell in zip(header, cells)}
        for name in columns:
            if not values[name]:
                raise CompareError(f"{where}: {name} is missing")
            if CONTROL.search(values[name]):
                raise CompareError(f"{where}: {name} has a line break or control character")
        rows.append((where, values))
    if not rows:
        raise CompareError(f"{path} has no data rows")
    return rows


def number(text):
    if NUMBER.fullmatch(text) is None:
        return None
    value = float(text)
    return value if math.isfinite(value) else None


def positive(where, values, column):
    value = number(values[column])
    if value is None or value <= 0:
        raise CompareError(f"{where}: {column} must be a number above 0, got '{values[column]}'")
    return value


def vector(where, values, column):
    items = [item.strip() for item in values[column].split(",")]
    if len(items) != 3 or any(number(item) is None for item in items):
        raise CompareError(f"{where}: {column} must be three numbers x,y,z, got '{values[column]}'")
    return ",".join(items)


def read_parts(path):
    parts = {}
    for where, values in read_rows(path, PART_COLUMNS):
        name = values["part"]
        if name in parts:
            raise CompareError(f"{where}: part '{name}' is listed twice")
        parts[name] = {
            "file": (path.parent / values["file"]).resolve(),
            "flags": [
                f"--frame-centre={vector(where, values, 'frame_centre')}",
                f"--frame-u={vector(where, values, 'frame_u')}",
                f"--frame-v={vector(where, values, 'frame_v')}",
                f"--frame-width-mm={positive(where, values, 'frame_width_mm')!r}",
                f"--frame-height-mm={positive(where, values, 'frame_height_mm')!r}",
            ],
        }
    return parts


def read_points(path, parts):
    points = []
    for where, values in read_rows(path, MEASURED_COLUMNS):
        tool_type = values["tool_type"].lower()
        if tool_type not in ("male", "female"):
            raise CompareError(
                f"{where}: tool_type must be male or female, got '{values['tool_type']}'"
            )
        if values["part"] not in parts:
            raise CompareError(f"{where}: part '{values['part']}' is not in the parts file")
        points.append(
            {
                "values": values,
                "key": (values["part"], tool_type, positive(where, values, "sheet_mm")),
                "measured": positive(where, values, "measured_mm"),
            }
        )
    return points


def find_program(named):
    name = named or os.environ.get("CALIBR_BIN") or "calibr"
    found = shutil.which(name)
    if found is None:
        raise CompareError(f"calibr program not found: '{name}'. Give --calibr PATH.")
    return found


def check_out(out, inputs):
    if out.suffix.lower() != ".csv":
        raise CompareError(f"--out must end in .csv, got '{out}'")
    for path in inputs:
        same = out.resolve() == Path(path).resolve()
        if same or (out.exists() and Path(path).exists() and os.path.samefile(out, path)):
            raise CompareError(f"--out '{out}' is an input file")


def estimate(program, name, part, tool_type, sheet):
    command = [program, "forming", "thickness", str(part["file"])]
    command += [f"--tool-type={tool_type}", f"--sheet-thickness-mm={sheet!r}"]
    command += part["flags"] + ["--json"]
    try:
        result = subprocess.run(command, capture_output=True, encoding="utf-8", errors="replace")
    except OSError as error:
        raise CompareError(f"cannot run calibr program '{program}': {error.strerror}") from None
    if result.returncode != 0:
        reason = result.stderr.strip() or result.stdout.strip() or f"exit {result.returncode}"
        raise CompareError(f"part '{name}': calibr stopped: {reason}")
    sys.stderr.write(result.stderr)
    try:
        value = json.loads(result.stdout)["average_thickness_mm"]
        good = type(value) in (int, float) and math.isfinite(value) and value > 0
    except (ValueError, KeyError, TypeError):
        good = False
    if not good:
        raise CompareError(f"part '{name}': calibr gave no average thickness")
    return value


def compare(program, parts, points):
    estimates = {}
    rows = []
    for point in points:
        key = point["key"]
        if key not in estimates:
            name, tool_type, sheet = key
            estimates[key] = estimate(program, name, parts[name], tool_type, sheet)
        difference = point["measured"] - estimates[key]
        row = dict(point["values"])
        row["estimate_mm"] = f"{estimates[key]:.6f}"
        row["difference_mm"] = f"{difference:.6f}"
        rows.append((difference, row))
    return rows


def write_table(out, rows):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(
            "w", newline="", encoding="utf-8-sig", dir=out.parent, suffix=".tmp", delete=False
        ) as handle:
            temporary = handle.name
            writer = csv.DictWriter(handle, OUTPUT_COLUMNS)
            writer.writeheader()
            writer.writerows(row for _, row in rows)
        os.replace(temporary, out)
    except OSError as error:
        if temporary is not None and os.path.exists(temporary):
            os.remove(temporary)
        raise CompareError(f"cannot write --out '{out}': {error.strerror}") from None


def format_table(rows):
    cells = [list(OUTPUT_COLUMNS)] + [[row[name] for name in OUTPUT_COLUMNS] for _, row in rows]
    widths = [max(len(line[i]) for line in cells) for i in range(len(OUTPUT_COLUMNS))]
    return "\n".join(
        "  ".join(cell.ljust(width) for cell, width in zip(line, widths)).rstrip()
        for line in cells
    )


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Compare the Calibr average thickness estimate with measured points."
    )
    parser.add_argument("measured", type=Path, help="CSV: " + ",".join(MEASURED_COLUMNS))
    parser.add_argument(
        "parts",
        type=Path,
        help="CSV: " + ",".join(PART_COLUMNS) + ". file is relative to this CSV; "
        'x,y,z is one quoted field, for example "0,0,1"',
    )
    parser.add_argument("--calibr", help="calibr program; else CALIBR_BIN, else calibr on PATH")
    parser.add_argument("--out", type=Path, help="also write the table to this .csv file")
    args = parser.parse_args(argv)
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(errors="backslashreplace")
    try:
        parts = read_parts(args.parts)
        points = read_points(args.measured, parts)
        program = find_program(args.calibr)
        if args.out is not None:
            files = [part["file"] for part in parts.values()]
            check_out(args.out, [args.measured, args.parts, program] + files)
        rows = compare(program, parts, points)
        if args.out is not None:
            write_table(args.out, rows)
    except CompareError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    difference, row = max(rows, key=lambda item: abs(item[0]))
    print(format_table(rows))
    print(
        f"largest difference: {difference:.6f} mm "
        f"at part '{row['part']}', point '{row['point']}'"
    )
    print(NOTE)
    return 0


if __name__ == "__main__":
    sys.exit(main())
