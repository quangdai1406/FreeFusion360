#!/usr/bin/env python3
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def find_mismatches(graph_dir, repo_root):
    stale = []
    missing = []
    checked = 0
    for path in sorted(Path(graph_dir).glob("*.json")):
        data = json.loads(path.read_text(encoding="utf-8"))
        for key, node in data["nodes"].items():
            checked += 1
            target = Path(repo_root) / node["file"]
            if not target.is_file():
                missing.append((path.name, key, node["file"]))
                continue
            digest = hashlib.sha256(target.read_bytes()).hexdigest()[:16]
            if digest != node["file_sha16"]:
                stale.append((path.name, key, node["file"]))
    return checked, stale, missing


def main(argv):
    graph_dir = Path(argv[1]) if len(argv) > 1 else ROOT / "codegraph"
    repo_root = Path(argv[2]) if len(argv) > 2 else ROOT
    checked, stale, missing = find_mismatches(graph_dir, repo_root)
    for graph, key, file in stale + missing:
        print(f"{graph}: {key}: {file}")
    print(f"nodes checked: {checked}")
    print(f"nodes whose file hash does not match: {len(stale)}")
    print(f"nodes whose file is missing: {len(missing)}")
    return 1 if stale or missing else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
