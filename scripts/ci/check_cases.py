#!/usr/bin/env python3
import re
import sys

CASE = re.compile(r"^(?:[-*] )?([CNU]\d+)\.")
ROW = re.compile(r"^\|\s*([CNU]\d+)\s*\|(.*)\|\s*$")


def read(path):
    with open(path, encoding="utf-8") as handle:
        return handle.read().splitlines()


def problems(case_lines, report_lines):
    found = []
    cases = [m.group(1) for m in map(CASE.match, case_lines) if m]
    if not cases:
        return ["the case file lists no case (lines must start like `C1.`)"]
    found += [f"{c}: listed twice in the case file" for c in sorted(set(cases)) if cases.count(c) > 1]
    rows = {}
    for match in map(ROW.match, report_lines):
        if not match:
            continue
        case = match.group(1)
        cells = [cell.strip() for cell in match.group(2).split("|")]
        if case in rows:
            found.append(f"{case}: reported twice")
        rows[case] = cells
    for case in dict.fromkeys(cases):
        cells = rows.get(case)
        if cells is None:
            found.append(f"{case}: no row in the report")
        elif len(cells) < 2 or not cells[0]:
            found.append(f"{case}: no evidence (test name or command)")
        elif cells[-1] != "PASS":
            found.append(f"{case}: {cells[-1] or 'no result'}")
    found += [f"{case}: not in the case file" for case in rows if case not in cases]
    return found


def main(argv):
    if len(argv) != 3:
        print("usage: check_cases.py CASES.md REPORT.md", file=sys.stderr)
        return 2
    found = problems(read(argv[1]), read(argv[2]))
    for line in found:
        print(line)
    print("PARTIAL" if found else "COMPLETE: every case has a PASS row")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
