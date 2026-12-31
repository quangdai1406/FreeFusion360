import hashlib
import importlib.util
import json
import re
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("codegraph_sync", ROOT / "scripts" / "codegraph" / "sync.py")
sync = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sync)

CHECK_GRAPH = ROOT / "scripts" / "ci" / "check_codegraph.py"
CHECK_CHANGED = ROOT / "scripts" / "ci" / "check_codegraph_changed.py"
LIB = "crates/x/src/lib.rs"
HEADER = "# Code index\n\n"
ZERO = "0" * 16
LIB_V1 = "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n\npub fn beta(x: u32) -> u32 {\n    x + 2\n}\n"
DESCRIPTION_SKIP = ("id", "file_sha16")


def sha(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()[:16]


def git(repo, *args):
    subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t", *args],
        check=True,
        capture_output=True,
    )


def git_ok(repo, *args):
    return subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t", *args],
        capture_output=True,
        text=True,
    )


def write(repo, path, text):
    target = repo / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf-8")


def commit(repo, message="change"):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)


def node(key, file, line, text, **fields):
    record = {
        "id": f"{file}:{line}",
        "layer": 0,
        "file": file,
        "character": "character",
        "what": f"what {key}",
        "why": "why",
        "ux": "ux",
        "when": "when",
        "if_broken": "if broken",
        "cases": "cases",
        "gotchas": "gotchas",
        "file_sha16": sha(text),
    }
    record.update(fields)
    return key, record


def dump(data):
    return json.dumps(data, indent=2, ensure_ascii=False) + "\n"


def populate(repo, files, nodes=None, index=HEADER):
    for path, text in files.items():
        write(repo, path, text)
    write(
        repo,
        "codegraph/x.json",
        dump(
            {
                "subsystem": "x",
                "curated_against_commit": "base",
                "groups": {"0": "group zero", "1": "group one"},
                "nodes": dict(nodes or {}),
            }
        ),
    )
    write(repo, "docs/CODE_INDEX.md", index)


def make_repo(tmp_path, files, nodes=None, index=HEADER, name="repo"):
    repo = tmp_path / name
    repo.mkdir()
    git(repo, "init", "-q", "-b", "main")
    populate(repo, files, nodes, index)
    commit(repo, "base")
    return repo


def graph(repo, name="x"):
    return json.loads((repo / "codegraph" / f"{name}.json").read_text(encoding="utf-8"))


def described(record):
    return {key: value for key, value in record.items() if key not in DESCRIPTION_SKIP}


def statuses(plan):
    return {item["key"]: item["status"] for item in plan.items}


def new_names(plan):
    return sorted(item["name"] for item in plan.new)


def test_C1_unchanged_when_lines_added_above(tmp_path):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]))
    before = graph(repo)["nodes"]
    v2 = "const A: u32 = 1;\n" + LIB_V1
    write(repo, LIB, v2)
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "unchanged", "x::beta": "unchanged"}
    sync.write(repo)
    after = graph(repo)["nodes"]
    assert after["x::alpha"]["id"] == f"{LIB}:2"
    assert after["x::alpha"]["file_sha16"] == sha(v2)
    assert after["x::beta"]["id"] == f"{LIB}:6"
    assert after["x::beta"]["file_sha16"] == sha(v2)
    for key in before:
        assert described(after[key]) == described(before[key])


def test_C2_changed_body_keeps_old_hash_and_sibling_gets_new_hash(tmp_path):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]))
    v2 = LIB_V1.replace("x + 1", "x + 10")
    write(repo, LIB, v2)
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "changed", "x::beta": "unchanged"}
    before = graph(repo)["nodes"]
    sync.write(repo)
    after = graph(repo)["nodes"]
    assert after["x::alpha"]["id"] == f"{LIB}:1"
    assert after["x::alpha"]["file_sha16"] == sha(LIB_V1)
    assert described(after["x::alpha"]) == described(before["x::alpha"])
    assert after["x::beta"]["id"] == f"{LIB}:5"
    assert after["x::beta"]["file_sha16"] == sha(v2)


def test_C3_attribute_or_doc_change_is_changed_and_id_stays_on_fn_line(tmp_path):
    base = "#[inline]\npub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::alpha", LIB, 2, base)]))
    write(repo, LIB, "#[cold]\n#[inline]\npub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n")
    commit(repo)
    plan = sync.analyse(repo)
    assert plan.items[0]["status"] == "changed"
    assert plan.items[0]["current"] == {"file": LIB, "line": 3}
    sync.write(repo)
    assert graph(repo)["nodes"]["x::alpha"]["id"] == f"{LIB}:2"


def test_C3_doc_comment_change_is_changed(tmp_path):
    base = "/// old doc\npub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::alpha", LIB, 2, base)]))
    write(repo, LIB, "/// new doc\npub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n")
    commit(repo)
    plan = sync.analyse(repo)
    assert plan.items[0]["status"] == "changed"
    assert plan.items[0]["current"] == {"file": LIB, "line": 2}


def test_C4_deleted_function_is_removed_and_only_its_node_goes(tmp_path):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]))
    write(repo, LIB, "pub fn beta(x: u32) -> u32 {\n    x + 2\n}\n")
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "removed", "x::beta": "unchanged"}
    sync.write(repo)
    data = graph(repo)
    assert set(data["nodes"]) == {"x::beta"}
    assert data["groups"] == {"0": "group zero", "1": "group one"}
    assert data["subsystem"] == "x"


def test_C4_deleted_file_removes_all_its_nodes_and_keeps_others(tmp_path):
    other = "crates/x/src/other.rs"
    other_text = "pub fn other() -> u8 {\n    0\n}\n"
    repo = make_repo(
        tmp_path,
        {LIB: LIB_V1, other: other_text},
        dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1), node("x::other", other, 1, other_text)]),
    )
    (repo / LIB).unlink()
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "removed", "x::beta": "removed", "x::other": "unchanged"}
    sync.write(repo)
    assert set(graph(repo)["nodes"]) == {"x::other"}


def test_C5_new_function_listed_while_tests_and_tests_dirs_are_not(tmp_path):
    repo = make_repo(
        tmp_path,
        {LIB: LIB_V1, "crates/x/tests/it.rs": "pub fn fixture() {}\n", "src/regen.rs": "pub fn regen() {}\n"},
        dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]),
    )
    v2 = (
        LIB_V1
        + "\npub fn gamma() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    fn helper() {}\n\n    #[test]\n    fn checks() {}\n}\n\n#[test]\nfn solo() {}\n"
    )
    write(repo, LIB, v2)
    commit(repo)
    plan = sync.analyse(repo)
    assert new_names(plan) == ["gamma", "regen"]
    before = sorted(graph(repo)["nodes"])
    sync.write(repo)
    assert sorted(graph(repo)["nodes"]) == before


def test_C6_unknown_hash_is_no_history_and_keeps_old_hash(tmp_path):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1, file_sha16=ZERO)]))
    plan = sync.analyse(repo)
    assert statuses(plan) == {"x::alpha": "no-history"}
    sync.write(repo)
    record = graph(repo)["nodes"]["x::alpha"]
    assert record["id"] == f"{LIB}:1"
    assert record["file_sha16"] == ZERO


def test_C7_old_blob_only_on_other_branch_is_found(tmp_path):
    repo = tmp_path / "repo"
    repo.mkdir()
    git(repo, "init", "-q", "-b", "side")
    populate(repo, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1)]))
    commit(repo, "side")
    git(repo, "checkout", "-q", "--orphan", "main")
    git(repo, "rm", "-r", "-q", "-f", ".")
    v0 = "pub fn alpha(x: u32) -> u32 {\n    x + 5\n}\n"
    populate(repo, {LIB: v0}, dict([node("x::alpha", LIB, 1, LIB_V1)]))
    commit(repo, "main")
    assert statuses(sync.analyse(repo)) == {"x::alpha": "changed"}


def test_C7_merge_result_only_blob_is_found(tmp_path):
    base = "pub fn alpha(x: u32) -> u32 {\n    x + 0\n}\n"
    merged = "pub fn alpha(x: u32) -> u32 {\n    x + 3\n}\n"
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::alpha", LIB, 1, merged)]))
    git(repo, "checkout", "-q", "-b", "a")
    write(repo, LIB, "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n")
    commit(repo, "a")
    git(repo, "checkout", "-q", "main")
    git(repo, "checkout", "-q", "-b", "b")
    write(repo, LIB, "pub fn alpha(x: u32) -> u32 {\n    x + 2\n}\n")
    commit(repo, "b")
    git(repo, "checkout", "-q", "main")
    git_ok(repo, "merge", "--no-commit", "--no-ff", "b")
    write(repo, LIB, merged)
    commit(repo, "merge")
    git(repo, "branch", "-D", "a", "b")
    write(repo, LIB, "pub fn alpha(x: u32) -> u32 {\n    x + 4\n}\n")
    commit(repo, "after merge")
    assert statuses(sync.analyse(repo)) == {"x::alpha": "changed"}


def test_C8_second_write_gives_same_statuses_and_no_diff(tmp_path):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]))
    write(repo, LIB, LIB_V1.replace("x + 1", "x + 10"))
    commit(repo)
    sync.write(repo)
    first = statuses(sync.analyse(repo))
    snapshot = (repo / "codegraph" / "x.json").read_bytes()
    assert first["x::alpha"] == "changed"
    sync.write(repo)
    assert statuses(sync.analyse(repo)) == first
    assert (repo / "codegraph" / "x.json").read_bytes() == snapshot


def test_N1_same_named_methods_in_two_impls_bind_to_own_impl(tmp_path):
    base = (
        "pub struct ComponentId;\npub struct JointId;\n\nimpl ComponentId {\n    pub fn fmt(&self) -> u8 {\n        1\n    }\n}\n\n"
        "impl JointId {\n    pub fn fmt(&self) -> u8 {\n        2\n    }\n}\n"
    )
    repo = make_repo(
        tmp_path,
        {LIB: base},
        dict([node("x::ComponentId::fmt", LIB, 5, base), node("x::JointId::fmt", LIB, 11, base)]),
    )
    write(repo, LIB, base.replace("        1\n", "        3\n"))
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::ComponentId::fmt": "changed", "x::JointId::fmt": "unchanged"}


def test_N2_trait_impls_with_same_method_name_bind_to_the_second(tmp_path):
    base = (
        "pub struct SketchPointId(pub u32);\npub struct SketchSegmentId(pub u32);\npub struct SketchEntityRef(pub u32);\n\n"
        "impl From<SketchPointId> for SketchEntityRef {\n    fn from(value: SketchPointId) -> Self {\n        SketchEntityRef(value.0)\n    }\n}\n\n"
        "impl From<SketchSegmentId> for SketchEntityRef {\n    fn from(value: SketchSegmentId) -> Self {\n        SketchEntityRef(value.0)\n    }\n}\n"
    )
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::SketchEntityRef::from", LIB, 12, base)]))
    write(repo, LIB, base.replace("SketchEntityRef(value.0)", "SketchEntityRef(value.0 + 0)", 1))
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::SketchEntityRef::from": "unchanged"}


def test_N3_trait_declaration_ends_at_semicolon(tmp_path):
    base = (
        "pub trait ViewportHost {\n    fn camera_snapshot(&self) -> u8;\n}\n\npub struct Headless;\n\n"
        "impl ViewportHost for Headless {\n    fn camera_snapshot(&self) -> u8 {\n        1\n    }\n}\n"
    )
    repo = make_repo(
        tmp_path,
        {LIB: base},
        dict([node("x::ViewportHost::camera_snapshot", LIB, 2, base), node("x::Headless::camera_snapshot", LIB, 8, base)]),
    )
    write(repo, LIB, base.replace("        1\n", "        2\n"))
    commit(repo)
    assert statuses(sync.analyse(repo)) == {
        "x::ViewportHost::camera_snapshot": "unchanged",
        "x::Headless::camera_snapshot": "changed",
    }


def test_N4_braces_in_literals_and_comments_do_not_move_the_end(tmp_path):
    base = (
        "pub fn tricky<'a>(text: &'a str) -> usize {\n"
        "    let s = \"}{\";\n"
        "    let r = r#\"{\"#;\n"
        "    let c = '{';\n"
        "    let b = b'{';\n"
        "    // } {\n"
        "    /* nested /* } */ { */\n"
        "    let q = '\\'';\n"
        "    text.len() + s.len() + r.len() + c as usize + b as usize + q as usize\n"
        "}\n"
        "\n"
        "pub fn after() -> u8 {\n    1\n}\n"
    )
    nodes = dict([node("x::tricky", LIB, 1, base), node("x::after", LIB, 12, base)])
    first = make_repo(tmp_path, {LIB: base}, nodes, name="first")
    write(first, LIB, base.replace("    1\n}\n", "    2\n}\n"))
    commit(first)
    assert statuses(sync.analyse(first)) == {"x::tricky": "unchanged", "x::after": "changed"}
    second = make_repo(tmp_path, {LIB: base}, nodes, name="second")
    write(second, LIB, base.replace("text.len() + s.len()", "text.len() + s.len() + 0"))
    commit(second)
    assert statuses(sync.analyse(second)) == {"x::tricky": "changed", "x::after": "unchanged"}


def test_N5_inline_modules_bins_and_nested_impls_resolve(tmp_path):
    lib = (
        "pub mod indexed {\n    pub fn helper() -> u8 {\n        1\n    }\n\n    #[cfg(test)]\n    mod tests {\n"
        "        #[test]\n        fn checks() {\n            assert_eq!(super::helper(), 1);\n        }\n    }\n}\n\n"
        "pub fn default_true() -> bool {\n    struct McpServer;\n    impl McpServer {\n        fn default_true() -> bool {\n            true\n        }\n    }\n"
        "    McpServer::default_true()\n}\n"
    )
    bin_path = "crates/app/src/bin/calibr_cu.rs"
    binary = "pub struct CuClient;\n\nimpl CuClient {\n    pub fn discover() -> u8 {\n        7\n    }\n}\n"
    nodes = dict(
        [
            node("x::indexed::helper", LIB, 2, lib),
            node("x::indexed::tests::checks", LIB, 9, lib),
            node("x::default_true", LIB, 15, lib),
            node("x::McpServer::default_true", LIB, 18, lib),
            node("app::bin::calibr_cu::CuClient::discover", bin_path, 4, binary),
        ]
    )
    repo = make_repo(tmp_path, {LIB: lib, bin_path: binary}, nodes)
    write(repo, bin_path, binary.replace("        7\n", "        8\n"))
    commit(repo)
    assert statuses(sync.analyse(repo)) == {
        "x::indexed::helper": "unchanged",
        "x::indexed::tests::checks": "unchanged",
        "x::default_true": "unchanged",
        "x::McpServer::default_true": "unchanged",
        "app::bin::calibr_cu::CuClient::discover": "changed",
    }


def test_N6_moved_function_is_reported_moved_and_treated_as_changed(tmp_path):
    other = "crates/x/src/other.rs"
    other_text = "pub fn keep() -> u8 {\n    0\n}\n"
    repo = make_repo(
        tmp_path,
        {LIB: "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n", other: other_text},
        dict([node("x::alpha", LIB, 1, "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n")]),
    )
    write(repo, LIB, "pub fn filler() -> u8 {\n    9\n}\n")
    write(repo, other, other_text + "\npub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n")
    commit(repo)
    plan = sync.analyse(repo)
    assert plan.items[0]["status"] == "moved"
    assert plan.items[0]["current"] == {"file": other, "line": 5}
    before = graph(repo)["nodes"]["x::alpha"]
    sync.write(repo)
    assert graph(repo)["nodes"]["x::alpha"] == before


def test_N6_moved_and_edited_in_same_crate_is_moved_and_keeps_node(tmp_path):
    other = "crates/x/src/other.rs"
    text = "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    repo = make_repo(tmp_path, {LIB: text, other: "pub fn keep() -> u8 {\n    0\n}\n"}, dict([node("x::alpha", LIB, 1, text)]))
    write(repo, LIB, "pub fn filler() -> u8 {\n    9\n}\n")
    write(repo, other, "pub fn keep() -> u8 {\n    0\n}\n\npub fn alpha(x: u32) -> u32 {\n    x + 2\n}\n")
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "moved"}
    before = graph(repo)["nodes"]["x::alpha"]
    sync.write(repo)
    assert graph(repo)["nodes"]["x::alpha"] == before
    assert graph(repo)["nodes"]["x::alpha"]["id"] == f"{LIB}:1"


def test_N6_moved_to_other_crate_is_removed(tmp_path):
    other = "crates/y/src/other.rs"
    text = "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    repo = make_repo(tmp_path, {LIB: text, other: "pub fn keep() -> u8 {\n    0\n}\n"}, dict([node("x::alpha", LIB, 1, text)]))
    write(repo, LIB, "pub fn filler() -> u8 {\n    9\n}\n")
    write(repo, other, "pub fn keep() -> u8 {\n    0\n}\n\npub fn alpha(x: u32) -> u32 {\n    x + 2\n}\n")
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::alpha": "removed"}


def test_N6_several_same_crate_candidates_keep_node_and_list_them(tmp_path):
    text = "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    repo = make_repo(tmp_path, {LIB: text}, dict([node("x::alpha", LIB, 1, text)]))
    write(repo, LIB, "pub fn filler() -> u8 {\n    9\n}\n")
    write(repo, "crates/x/src/one.rs", "pub fn alpha(x: u32) -> u32 {\n    x + 3\n}\n")
    write(repo, "crates/x/src/two.rs", "pub fn alpha(x: u32) -> u32 {\n    x + 4\n}\n")
    commit(repo)
    plan = sync.analyse(repo)
    assert plan.items[0]["status"] == "moved"
    assert len(plan.items[0]["candidates"]) == 2
    before = graph(repo)["nodes"]["x::alpha"]
    sync.write(repo)
    assert graph(repo)["nodes"]["x::alpha"] == before


def test_N7_nested_fn_inside_method_matches_enclosing_impl(tmp_path):
    base = (
        "pub struct Srv;\n\nimpl Srv {\n    fn run(&self) -> bool {\n        const fn default_true() -> bool {\n"
        "            true\n        }\n        default_true()\n    }\n}\n"
    )
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::Srv::default_true", LIB, 5, base)]))
    write(repo, LIB, "// head\n" + base)
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::Srv::default_true": "unchanged"}
    assert sync.analyse(repo).items[0]["current"] == {"file": LIB, "line": 6}


def test_U2b_index_keeps_declarations_inside_raw_string(tmp_path):
    text = 'pub const SHADER: &str = r#"\nfn lookup(x: u32) -> u32 {\n    x\n}\n"#;\n'
    index = HEADER + "- `crates/x/src/lib.rs` — lookup:2\n"
    repo = make_repo(tmp_path, {LIB: text}, index=index)
    sync.write(repo)
    assert (repo / "docs" / "CODE_INDEX.md").read_text(encoding="utf-8") == HEADER + "- `crates/x/src/lib.rs` — lookup:2\n"


def test_U1_report_writes_nothing_and_lists_each_node_once(tmp_path, capsys):
    repo = make_repo(tmp_path, {LIB: LIB_V1}, dict([node("x::alpha", LIB, 1, LIB_V1), node("x::beta", LIB, 5, LIB_V1)]))
    before = (repo / "codegraph" / "x.json").read_bytes()
    report_path = tmp_path / "report.json"
    assert sync.main(["--report", "--root", str(repo), "--json", str(report_path)]) == 0
    out = capsys.readouterr().out
    assert "unchanged: 2" in out
    assert (repo / "codegraph" / "x.json").read_bytes() == before
    assert git_ok(repo, "status", "--porcelain").stdout == ""
    plan = sync.analyse(repo)
    assert sorted(item["key"] for item in plan.items) == ["x::alpha", "x::beta"]
    data = json.loads(report_path.read_text(encoding="utf-8"))
    assert sorted(key for key in data if key != "new") == sorted(sync.STATUSES)
    assert sum(len(data[status]) for status in sync.STATUSES) == 2


def test_U2_index_for_new_files_removed_files_and_header_kept(tmp_path):
    index = HEADER + "Generated note.\n\n- `crates/x/src/gone.rs` — old:1\n- `crates/x/src/lib.rs` — alpha:1, beta:5\n"
    repo = make_repo(
        tmp_path,
        {LIB: LIB_V1, "crates/x/src/gone.rs": "pub fn old() {}\n"},
        index=index,
    )
    (repo / "crates/x/src/gone.rs").unlink()
    write(
        repo,
        "crates/x/src/new.rs",
        "pub struct Thing;\npub enum Kind { A }\npub trait Maker { fn make(&self); }\npub type Alias = u8;\n"
        "impl Thing {\n    pub fn make(&self) {}\n}\nfn inner() { fn nested() {} }\n",
    )
    write(repo, "crates/x/src/empty.rs", "")
    write(repo, "python/calibr/extra.py", "def run():\n    pass\n\nclass Box:\n    def size(self):\n        return 1\n")
    commit(repo)
    sync.write(repo)
    text = (repo / "docs" / "CODE_INDEX.md").read_text(encoding="utf-8")
    lines = text.splitlines()
    assert text.startswith(HEADER + "Generated note.\n\n")
    assert "gone.rs" not in text
    assert "- `crates/x/src/lib.rs` — alpha:1, beta:5" in lines
    assert "- `crates/x/src/empty.rs`" in lines
    entry_line = next(line for line in lines if line.startswith("- `crates/x/src/new.rs`"))
    assert "nested" not in entry_line
    py_line = next(line for line in lines if line.startswith("- `python/calibr/extra.py`"))
    assert py_line == "- `python/calibr/extra.py` — run:1, Box:4, size:5"
    for line, path in ((entry_line, "crates/x/src/new.rs"), (py_line, "python/calibr/extra.py")):
        source = (repo / path).read_text(encoding="utf-8").splitlines()
        for entry in line.split("` — ")[1].split(", "):
            name, number = entry.rsplit(":", 1)
            assert re.search(rf"\b(fn|struct|enum|trait|type|def|class)\s+{name}\b", source[int(number) - 1])


def test_U3_stale_entries_move_to_declaration_line(tmp_path):
    lib = (
        "pub struct LmSubproblem { pub n: u32 }\npub fn caller(v: u32) -> u32 {\n    let s = &LmSubproblem { n: v }.n;\n"
        "    let _ = run_gates::<u32>(v);\n    s\n}\npub fn run_gates<R: Copy>(r: R) -> u32 {\n    0\n}\n"
    )
    index = HEADER + "- `crates/x/src/lib.rs` — LmSubproblem:3, caller:2, run_gates:4\n"
    repo = make_repo(tmp_path, {LIB: lib}, index=index)
    sync.write(repo)
    assert (repo / "docs" / "CODE_INDEX.md").read_text(encoding="utf-8") == (
        HEADER + "- `crates/x/src/lib.rs` — LmSubproblem:1, caller:2, run_gates:7\n"
    )


def test_U4_write_without_changes_keeps_bytes_and_checks_pass(tmp_path):
    text = "pub fn alpha(x: u32) -> u32 {\n    x + 1\n}\n"
    nodes = dict([node("x::alpha", LIB, 1, text, what="Returns \u00d7 and \u00e9 values.")])
    index = HEADER + "- `crates/x/src/lib.rs` — alpha:1\n"
    repo = make_repo(tmp_path, {LIB: text}, nodes, index=index)
    write(repo, "codegraph/y.json", json.dumps({"subsystem": "y", "nodes": {}, "groups": {}}, indent=2) + "\n")
    commit(repo, "y")
    snapshot = {path.name: path.read_bytes() for path in (repo / "codegraph").glob("*.json")}
    index_bytes = (repo / "docs" / "CODE_INDEX.md").read_bytes()
    sync.write(repo)
    sync.write(repo)
    assert {path.name: path.read_bytes() for path in (repo / "codegraph").glob("*.json")} == snapshot
    assert (repo / "docs" / "CODE_INDEX.md").read_bytes() == index_bytes
    assert git_ok(repo, "status", "--porcelain").stdout == ""
    graph_check = subprocess.run(
        [sys.executable, str(CHECK_GRAPH), str(repo / "codegraph"), str(repo)], capture_output=True, text=True
    )
    assert graph_check.returncode == 0, graph_check.stdout
    changed_check = subprocess.run(
        [sys.executable, str(CHECK_CHANGED), "HEAD", str(repo)], capture_output=True, text=True
    )
    assert changed_check.returncode == 0, changed_check.stdout


def test_key_without_owner_matches_method_of_lifetime_impl(tmp_path):
    base = "pub struct View<'a>(&'a u8);\n\nimpl View<'_> {\n    fn copied(&self) -> u8 {\n        1\n    }\n}\n"
    repo = make_repo(tmp_path, {LIB: base}, dict([node("x::copied", LIB, 4, base)]))
    write(repo, LIB, base.replace("        1\n", "        2\n"))
    commit(repo)
    assert statuses(sync.analyse(repo)) == {"x::copied": "changed"}
    plan = sync.analyse(repo)
    assert plan.items[0]["current"] == {"file": LIB, "line": 4}
