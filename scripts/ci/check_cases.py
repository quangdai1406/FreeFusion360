#!/usr/bin/env python3
import re
import sys

CASE = re.compile(r"(?:- )?([CNU]\d+)\. \S.*")
HEADING = re.compile(r"#{1,6} .*")
ANY_ID = re.compile(r"(?<![A-Za-z0-9])[CNU]\d+(?![A-Za-z0-9])")
HEADER = re.compile(r"\| Case \| Evidence \| Result \|")
RULE = re.compile(r"\|(?: ?:?-{3,}:? ?\|){3}")
ROW = re.compile(r"\| ([CNU]\d+) \| (.*) \| (PASS|FAIL|NOT RUN) \|")
RESULTS = ("PASS", "FAIL", "NOT RUN")
HIDDEN = re.compile(r"<!--.*?(?:-->|$)|<[^>]*>|&#?\w+;")


def read(path):
    with open(path, encoding="utf-8-sig") as handle:
        return handle.read().splitlines()


def recognised(line):
    return not line or (HEADING.fullmatch(line) and not ANY_ID.search(line))


def read_cases(lines):
    cases, found = [], []
    for number, line in enumerate(lines, 1):
        line = line.rstrip()
        match = CASE.fullmatch(line)
        if match:
            cases.append(match.group(1))
        elif not recognised(line):
            found.append(f"case file line {number}: not a case `C1. text`, a heading or blank: {line[:60]}")
    return cases, found


def read_rows(lines):
    rows, found = {}, []
    for number, line in enumerate(lines, 1):
        line = line.rstrip()
        match = ROW.fullmatch(line)
        if not match:
            if not (recognised(line) or HEADER.fullmatch(line) or RULE.fullmatch(line)):
                found.append(f"report line {number}: not a row `| C1 | evidence | PASS |`: {line[:60]}")
            continue
        case, evidence, result = match.groups()
        if case in rows:
            found.append(f"{case}: reported twice")
        if not any(char.isalnum() for char in HIDDEN.sub("", evidence)):
            found.append(f"{case}: no evidence (test name or command)")
        if any(part.strip(" *_`") in RESULTS for part in evidence.split("|")):
            found.append(f"{case}: more than one result in the row")
        rows[case] = result
    return rows, found


def problems(case_lines, report_lines):
    cases, found = read_cases(case_lines)
    rows, row_problems = read_rows(report_lines)
    found += row_problems
    if not cases:
        found.append("the case file lists no case")
    found += [f"{c}: listed twice in the case file" for c in sorted(set(cases)) if cases.count(c) > 1]
    for case in dict.fromkeys(cases):
        if case not in rows:
            found.append(f"{case}: no row in the report")
        elif rows[case] != "PASS":
            found.append(f"{case}: {rows[case]}")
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
