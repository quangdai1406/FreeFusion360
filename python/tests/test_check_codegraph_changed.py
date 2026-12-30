import hashlib
import importlib.util
import json
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "check_codegraph_changed", ROOT / "scripts" / "ci" / "check_codegraph_changed.py"
)
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)

LIB = "crates/x/src/lib.rs"
OLD = "fn old() {}\n"
NEW = "fn old() {}\nfn added() {}\n"


def git(repo, *args):
    subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t", *args],
        check=True,
        capture_output=True,
    )


def write(repo, path, text):
    (repo / path).parent.mkdir(parents=True, exist_ok=True)
    (repo / path).write_text(text, encoding="utf-8")


def graph(repo, files):
    nodes = {
        f"n{i}": {"file": path, "file_sha16": hashlib.sha256(text.encode()).hexdigest()[:16]}
        for i, (path, text) in enumerate(files.items())
    }
    write(repo, "codegraph/x.json", json.dumps({"nodes": nodes}))


def index(repo, *lines):
    write(repo, "docs/CODE_INDEX.md", "# Code index\n\n" + "".join(f"{line}\n" for line in lines))


@pytest.fixture
def repo(tmp_path):
    git(tmp_path, "init", "-q")
    write(tmp_path, LIB, OLD)
    write(tmp_path, "crates/x/src/untouched.rs", "fn stale() {}\n")
    graph(tmp_path, {LIB: OLD, "crates/x/src/untouched.rs": "something older"})
    index(tmp_path, f"- `{LIB}` — old:1", "- `crates/x/src/untouched.rs` — stale:9")
    git(tmp_path, "add", "-A")
    git(tmp_path, "commit", "-qm", "base")
    git(tmp_path, "tag", "base")
    return tmp_path


def problems(repo):
    git(repo, "add", "-A")
    git(repo, "commit", "-qm", "change")
    return gate.find_problems(repo, "base")


def update(repo):
    graph(repo, {LIB: NEW, "crates/x/src/untouched.rs": "something older"})
    index(repo, f"- `{LIB}` — old:1, added:2", "- `crates/x/src/untouched.rs` — stale:9")


def test_updated_change_passes_despite_old_backlog(repo):
    write(repo, LIB, NEW)
    update(repo)
    assert problems(repo) == []


def test_stale_graph_hash_fails(repo):
    write(repo, LIB, NEW)
    index(repo, f"- `{LIB}` — old:1, added:2")
    assert any("graph hash" in p for p in problems(repo))


def test_wrong_index_line_fails(repo):
    write(repo, LIB, "\n" + OLD)
    graph(repo, {LIB: "\n" + OLD})
    assert any("old:1" in p for p in problems(repo))


def test_new_source_file_needs_index_and_node(repo):
    write(repo, "crates/x/src/more.rs", "fn more() {}\n")
    found = problems(repo)
    assert any("no line in" in p for p in found)
    assert any("no graph node" in p for p in found)


def test_new_test_file_needs_only_index(repo):
    write(repo, "crates/x/tests/t.rs", "fn check() {}\n")
    index(repo, f"- `{LIB}` — old:1", "- `crates/x/tests/t.rs` — check:1")
    assert problems(repo) == []


def test_deleted_file_left_in_graph_and_index_fails(repo):
    (repo / LIB).unlink()
    found = problems(repo)
    assert any("graph node for a removed file" in p for p in found)
    assert any("index line for a removed file" in p for p in found)


def test_main_returns_one_on_problem(repo):
    write(repo, LIB, NEW)
    git(repo, "add", "-A")
    git(repo, "commit", "-qm", "change")
    assert gate.main(["gate", "base", str(repo)]) == 1
