#!/usr/bin/env python3
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INDEX = "docs/CODE_INDEX.md"
INDEX_LINE = re.compile(r"^- `([^`]+)`(?: — (.*))?$")
ENTRY = re.compile(r"^(.*):(\d+)$")
DECLARES = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|async\s+|unsafe\s+)*(?:fn|def)\s", re.M)


def changed_files(repo, base):
    out = subprocess.run(
        ["git", "-C", str(repo), "diff", "--name-status", "--no-renames", "-z", f"{base}...HEAD", "--", "*.rs", "*.py"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split("\0")
    return list(zip(out[::2], out[1::2]))


def graph_hashes(repo):
    hashes = {}
    for path in sorted(Path(repo, "codegraph").glob("*.json")):
        for node in json.loads(path.read_text(encoding="utf-8"))["nodes"].values():
            hashes.setdefault(node["file"], set()).add(node["file_sha16"])
    return hashes


def index_entries(repo):
    entries = {}
    for line in Path(repo, INDEX).read_text(encoding="utf-8").splitlines():
        match = INDEX_LINE.match(line)
        if match:
            entries[match[1]] = match[2] or ""
    return entries


def is_test(path):
    name = path.rsplit("/", 1)[-1]
    return "/tests/" in f"/{path}" or name.startswith("test_") or name.endswith(("_tests.rs", "tests.rs"))


def wrong_entries(listed, lines):
    for entry in filter(None, listed.split(", ")):
        match = ENTRY.match(entry.strip())
        if not match:
            continue
        name = match[1].strip("`").split("::")[-1]
        number = int(match[2])
        if not (0 < number <= len(lines) and re.search(rf"(?<!\w){re.escape(name)}(?!\w)", lines[number - 1])):
            yield entry.strip()


def find_problems(repo, base):
    hashes = graph_hashes(repo)
    entries = index_entries(repo)
    problems = []
    for status, path in changed_files(repo, base):
        if status == "D":
            if path in hashes:
                problems.append(f"{path}: graph node for a removed file")
            if path in entries:
                problems.append(f"{path}: index line for a removed file")
            continue
        content = Path(repo, path).read_bytes()
        text = content.decode("utf-8")
        digest = hashlib.sha256(content).hexdigest()[:16]
        if hashes.get(path, {digest}) != {digest}:
            problems.append(f"{path}: graph hash is out of date")
        if status == "A" and re.match(r"crates/[^/]+/src/", path) and not is_test(path):
            if path not in hashes and DECLARES.search(text):
                problems.append(f"{path}: no graph node for a new source file")
        if path not in entries:
            problems.append(f"{path}: no line in {INDEX}")
            continue
        for entry in wrong_entries(entries[path], text.split("\n")):
            problems.append(f"{path}: index entry {entry} does not match that line")
    return problems


def main(argv):
    if len(argv) < 2:
        print("usage: check_codegraph_changed.py BASE [REPO]")
        return 2
    repo = Path(argv[2]) if len(argv) > 2 else ROOT
    problems = find_problems(repo, argv[1])
    for problem in problems:
        print(problem)
    print(f"changed files not up to date in the code graph or index: {len(problems)} problem(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
