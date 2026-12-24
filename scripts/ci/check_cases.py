#!/usr/bin/env python3
import re
import sys

CASE = re.compile(r"^(?:[-*] )?([CNU]\d+)\.")
LOOSE_CASE = re.compile(r"^\s*(?:(?:[>#|+*\-`_~(]|\d+[.)]|\[[ xX]?\])\s*)*[CNU]\d+[a-z]?(?![A-Za-z0-9])")
ID = re.compile(r"^[CNU]\d+$")
LEADING_ID = re.compile(r"^[CNU]\d+(?![A-Za-z0-9])")
FENCE = re.compile(r"^\s*(```|~~~)")
RESULTS = ("PASS", "FAIL", "NOT RUN")


def read(path):
    with open(path, encoding="utf-8-sig") as handle:
        return handle.read().splitlines()


def visible(lines):
    text = re.sub(r"<!--.*?(-->|\Z)", "", "\n".join(lines), flags=re.DOTALL)
    fence = None
    for line in text.split("\n"):
        mark = FENCE.match(line)
        if fence:
            if mark and mark.group(1) == fence:
                fence = None
        elif mark:
            fence = mark.group(1)
        else:
            yield line


def plain(cell):
    return cell.strip().strip("*_`").strip()


def read_cases(lines):
    cases, found = [], []
    for number, line in enumerate(lines, 1):
        match = CASE.match(line)
        if match:
            cases.append(match.group(1))
        elif LOOSE_CASE.match(line):
            found.append(f"case file line {number}: write a case as `C1. text`: {line.strip()[:60]}")
    return cases, found


def read_rows(lines):
    rows, found = {}, []
    for line in visible(lines):
        line = line.strip()
        if not line.startswith("|"):
            continue
        cells = line[1:].removesuffix("|").split("|")
        case = plain(cells[0]).rstrip(".")
        if not ID.match(case):
            if LEADING_ID.match(case):
                found.append(f"{case}: write the first cell as the case id alone")
            continue
        if case in rows:
            found.append(f"{case}: reported twice")
        rows[case] = [plain(cell) for cell in cells[1:]]
    return rows, found


def problems(case_lines, report_lines):
    cases, found = read_cases(case_lines)
    if not cases:
        return found + ["the case file lists no case (lines must start like `C1.`)"]
    found += [f"{c}: listed twice in the case file" for c in sorted(set(cases)) if cases.count(c) > 1]
    rows, row_problems = read_rows(report_lines)
    found += row_problems
    for case in dict.fromkeys(cases):
        cells = rows.get(case)
        if cells is None:
            found.append(f"{case}: no row in the report")
            continue
        if len(cells) < 2 or not cells[0]:
            found.append(f"{case}: no evidence (test name or command)")
        elif any(cell in RESULTS for cell in cells[:-1]):
            found.append(f"{case}: more than one result in the row")
        elif cells[-1] not in RESULTS:
            found.append(f"{case}: the last cell must be PASS, FAIL or NOT RUN, not `{cells[-1]}`")
        elif cells[-1] != "PASS":
            found.append(f"{case}: {cells[-1]}")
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
