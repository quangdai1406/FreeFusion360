import hashlib
import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("check_codegraph", ROOT / "scripts" / "ci" / "check_codegraph.py")
check_codegraph = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_codegraph)


def write_graph(graph_dir, file_name, sha16):
    node = {"id": "x.rs:1", "layer": 0, "file": "src/lib.rs", "file_sha16": sha16}
    data = {"subsystem": "test", "nodes": {"test::f": node}}
    (graph_dir / file_name).write_text(json.dumps(data), encoding="utf-8")


def sha16(content):
    return hashlib.sha256(content).hexdigest()[:16]


def test_matching_hash_passes(tmp_path):
    repo = tmp_path / "repo"
    (repo / "src").mkdir(parents=True)
    (repo / "src" / "lib.rs").write_bytes(b"fn f() {}\n")
    graph = tmp_path / "graph"
    graph.mkdir()
    write_graph(graph, "test.json", sha16(b"fn f() {}\n"))
    assert check_codegraph.main(["check", str(graph), str(repo)]) == 0


def test_stale_hash_fails(tmp_path):
    repo = tmp_path / "repo"
    (repo / "src").mkdir(parents=True)
    (repo / "src" / "lib.rs").write_bytes(b"fn f() { 1 }\n")
    graph = tmp_path / "graph"
    graph.mkdir()
    write_graph(graph, "test.json", sha16(b"fn f() {}\n"))
    assert check_codegraph.main(["check", str(graph), str(repo)]) == 1


def test_missing_file_fails(tmp_path):
    repo = tmp_path / "repo"
    repo.mkdir()
    graph = tmp_path / "graph"
    graph.mkdir()
    write_graph(graph, "test.json", sha16(b"fn f() {}\n"))
    assert check_codegraph.main(["check", str(graph), str(repo)]) == 1
