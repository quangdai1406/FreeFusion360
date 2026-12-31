import pathlib
import re
import subprocess
import sys

import pytest

REPO = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = REPO / "scripts/ci/check_key_hints.py"
SRC = "crates/calibr-app/src"
UI = f"{SRC}/components/ui.rs"


def tree(root, files):
    for rel, text in files.items():
        path = root / SRC / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def run(root, cwd=None):
    return subprocess.run(
        [sys.executable, str(SCRIPT), str(root)] if cwd is None else [sys.executable, str(SCRIPT)],
        capture_output=True,
        text=True,
        cwd=cwd,
    )


def flagged_lines(stdout):
    return {int(line.split(":")[1]) for line in stdout.splitlines() if line.startswith(f"{SRC}/")}


@pytest.mark.parametrize("label", ["Toggle Zen Mode (Z)", "Open (F12)", "Save As (Ctrl+Shift+A)", "Group (^G)"])
def test_flags_parenthesised_key(tmp_path, label):
    root = tree(tmp_path, {"components/ui.rs": f'fn label() -> &\'static str {{\n    "{label}"\n}}\n'})
    result = run(root)
    assert result.returncode == 1
    assert f"{UI}:2:" in result.stdout


@pytest.mark.parametrize("label", ["F3 OSNAP", "F8 ORTHO", "(key 3)", "Press N"])
def test_flags_bare_key_label(tmp_path, label):
    root = tree(tmp_path, {"components/ui.rs": f'fn label() -> &\'static str {{\n    "{label}"\n}}\n'})
    result = run(root)
    assert result.returncode == 1
    assert f"{UI}:2:" in result.stdout


def test_allows_built_hint_and_units(tmp_path):
    source = (
        "fn a(hint: &str) {\n"
        '    let t = format!("Toggle Zen Mode ({})", hint);\n'
        "    let e = \"Young's Modulus (E)\";\n"
        '    let n = "(N)";\n'
        "}\n"
    )
    root = tree(tmp_path, {"components/ui.rs": source})
    result = run(root)
    assert result.returncode == 0, result.stdout


def test_allow_list_does_not_excuse_other_key(tmp_path):
    source = (
        "fn a() {\n"
        "    let pair = (\"Young's Modulus (E)\", \"Toggle (Z)\");\n"
        "    let s = \"Young's Modulus (E) (Z)\";\n"
        "}\n"
    )
    root = tree(tmp_path, {"components/ui.rs": source})
    result = run(root)
    assert result.returncode == 1
    assert flagged_lines(result.stdout) == {2, 3}


def test_skips_only_named_paths(tmp_path):
    key = 'fn a() -> &\'static str {\n    "Toggle Zen Mode (Z)"\n}\n'
    skipped = {
        "components/commands.rs": key,
        "components/commands_toolbar.rs": key,
        "components/tests.rs": key,
        "components/menu_tests.rs": key,
        "bin/tool.rs": key,
        "components/tests/cases.rs": key,
    }
    root = tree(tmp_path, skipped)
    assert run(root).returncode == 0
    source = (
        "fn a() -> &'static str {\n"
        '    "Toggle Zen Mode (Z)"\n'
        "}\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn b() -> &'static str {\n"
        '        "Close (Esc)"\n'
        "    }\n"
        "}\n"
    )
    root = tree(tmp_path, {"components/ui.rs": source})
    result = run(root)
    assert result.returncode == 1
    assert flagged_lines(result.stdout) == {2}


def test_reads_rust_strings_correctly(tmp_path):
    source = (
        '// "Toggle Zen Mode (Z)" in a comment\n'
        'let a = "multi\n'
        'line (Z)";\n'
        'let b = r#"raw Press N"#;\n'
        'let c = "say \\"hi\\" (F12)";\n'
        "let d = '\"';\n"
        'let e = "Toggle (^G)";\n'
        "/* block (Z) */\n"
    )
    root = tree(tmp_path, {"components/ui.rs": source})
    result = run(root)
    assert result.returncode == 1
    assert flagged_lines(result.stdout) == {3, 4, 5, 7}


def test_missing_source_root_fails(tmp_path):
    assert run(tmp_path, cwd=tmp_path).returncode == 2


def test_no_rust_files_fails(tmp_path):
    (tmp_path / SRC).mkdir(parents=True)
    (tmp_path / SRC / "notes.txt").write_text("Toggle (Z)\n", encoding="utf-8")
    assert run(tmp_path).returncode == 2


def test_check_runs_in_ci_and_local_lint():
    workflow = (REPO / ".github/workflows/test.yml").read_text(encoding="utf-8")
    lint_job = workflow.split("\n  lint:", 1)[1]
    lint_job = re.split(r"\n  [A-Za-z][\w-]*:\n", lint_job, maxsplit=1)[0]
    assert "python3 -I scripts/ci/check_key_hints.py" in lint_job
    local = (REPO / "scripts/ci/local_lint.sh").read_text(encoding="utf-8")
    assert "python3 -I scripts/ci/check_key_hints.py" in local
    result = subprocess.run(
        [sys.executable, "-I", str(SCRIPT)],
        capture_output=True,
        text=True,
        cwd=REPO,
    )
    assert result.returncode == 0, result.stdout + result.stderr
