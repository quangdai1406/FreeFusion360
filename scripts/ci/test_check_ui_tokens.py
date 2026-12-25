#!/usr/bin/env python3
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
THEME = "crates/calibr-app/assets/theme.css"
LAYOUT = "crates/calibr-app/assets/layout.css"
TOKENS = "crates/calibr-app/assets/tokens.css"
RUST = "crates/calibr-app/src/components/panel.rs"
NEW = "crates/calibr-app/src/components/fresh.rs"
PAGE = "crates/calibr-web/web/index.html"
BASE = {
    THEME: "#add {\n  color: var(--a);\n}\n.a {\n  color: #abcdef;\n  padding: 7px;\n}\n",
    LAYOUT: ".b {\n  display: flex;\n}\n",
    TOKENS: ":root {\n  --a: #111111;\n}\n",
    RUST: 'fn a() -> &\'static str {\n    "#2ecc71"\n}\n',
    PAGE: "<style>\nbody {\n  margin: 0;\n}\n</style>\n<body></body>\n",
    "crates/calibr-web/src/lib.rs": "\n",
}


class Tree(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = pathlib.Path(temp.name)
        for path, text in BASE.items():
            self.write(path, text)
        self.script = self.root / "scripts/ci/check_ui_tokens.py"
        self.script.parent.mkdir(parents=True)
        shutil.copy(HERE / "check_ui_tokens.py", self.script)
        self.assertEqual(self.run_script("--write-baseline").returncode, 0)

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")

    def run_script(self, *args):
        return subprocess.run(
            [sys.executable, "-I", str(self.script), *args],
            capture_output=True,
            text=True,
            cwd=tempfile.gettempdir(),
        )

    def fails(self, path, added, value):
        self.write(path, BASE.get(path, "") + added)
        result = self.run_script()
        self.assertEqual(result.returncode, 1, f"{path}: {added!r}\n{result.stdout}{result.stderr}")
        self.assertIn(f"{path}:", result.stdout)
        self.assertIn(value, result.stdout)
        self.write(path, BASE.get(path, ""))

    def passes(self, path, added):
        self.write(path, BASE.get(path, "") + added)
        result = self.run_script()
        self.assertEqual(result.returncode, 0, f"{path}: {added!r}\n{result.stdout}{result.stderr}")
        self.write(path, BASE.get(path, ""))

    def test_unchanged_tree_passes(self):
        self.assertEqual(self.run_script().returncode, 0)

    def test_new_css_colours_fail_with_line(self):
        self.write(THEME, BASE[THEME] + ".c {\n  color: #123456;\n}\n")
        self.assertIn(f"{THEME}:9: #123456", self.run_script().stdout)
        self.write(THEME, BASE[THEME])
        for value, found in [
            ("#ABCDEF12", "#abcdef12"),
            ("#FfF", "#fff"),
            ("#1234", "#1234"),
            ("#123", "#123"),
            ("rgb(1, 2, 3)", "rgb(1,2,3)"),
            ("rgba(1,2,3,0.5)", "rgba(1,2,3,0.5)"),
            ("hsl(1, 2%, 3%)", "hsl(1,2%,3%)"),
            ("HSLA(1 2% 3% / 1)", "hsla("),
            ("var(--x, #fedcba)", "#fedcba"),
            ("white", "white"),
            ("\n    #654321", "#654321"),
        ]:
            self.fails(THEME, f".c {{\n  color: {value};\n}}\n", found)
        self.fails(THEME, ".c { background: red }\n", "red")
        self.fails(THEME, ".c { border: 1px solid black; }\n", "black")
        self.fails(LAYOUT, ".c { color: #222222; }\n", "#222222")
        self.fails(THEME, ":root { --raw: #333333; }\n", "#333333")
        self.fails(TOKENS, ".c { color: #444444; }\n", "#444444")

    def test_web_page_colours_fail(self):
        self.fails(PAGE, "<style>.c { color: #222222; }</style>\n", "#222222")
        self.fails(PAGE, '<div style="background: red"></div>\n', "red")
        self.fails(PAGE, '<svg><path stroke="white"/></svg>\n', "white")

    def test_rust_colours_fail(self):
        for added, found in [
            ('rsx! { div { style: "color: #123456;" } }\n', "#123456"),
            ('fn f(w: u8) -> String { format!("width: {w}px; color: #123457;") }\n', "#123457"),
            ('fn f() -> &\'static str { "#2ECC72" }\n', "#2ecc72"),
            ('const P: P = P { body_fill: "#010203" };\n', "#010203"),
            ('rsx! { rect { fill: "#fff" } }\n', "#fff"),
            ('rsx! { rect { stroke: "white" } }\n', "white"),
            ('rsx! { rect { fill: if a { "black" } else { "none" } } }\n', "black"),
            ('rsx! { rect { "stop-color": "red" } }\n', "red"),
            ('const B: &str = "1px solid #38bdf8";\n', "#38bdf8"),
            ('rsx! { div { style: "color: rgba(9, 9, 9, {a});" } }\n', "rgba("),
        ]:
            self.fails(RUST, added, found)
        self.fails(NEW, 'const C: &str = "#000001";\n', "#000001")

    def test_counts_are_per_file_and_value(self):
        self.fails(THEME, ".c { color: #abcdef; }\n", "#abcdef")
        self.fails(RUST, 'const C: &str = "#abcdef";\n', "#abcdef")
        self.write(THEME, BASE[THEME].replace("#abcdef", "#abcde0"))
        self.assertEqual(self.run_script().returncode, 1)
        self.write(THEME, ".a {\n  padding: 7px;\n  color: #abcdef;\n}\n")
        self.assertEqual(self.run_script().returncode, 0)
        self.write(THEME, "")
        self.assertEqual(self.run_script().returncode, 0)

    def test_allowed_colour_text_passes(self):
        self.passes(THEME, ".c {\n  color: var(--a);\n  background: transparent;\n}\n")
        self.passes(THEME, ".c { fill: currentColor; stroke: none; color: inherit; }\n")
        self.passes(THEME, "#bad:hover, #add .is-red { white-space: nowrap; }\n/* #123456 */\n")
        self.passes(THEME, ".c { fill: url(#add); color: var(--red); }\n")
        self.passes(TOKENS, ":root { --b: #999999; --c: rgba(0, 0, 0, 0.5); }\n")
        self.passes(PAGE, '<a href="#add">issue #123456</a>\n')
        for added in [
            '#[cfg(test)]\nconst A: &str = "issue #123";\n',
            '// "#123456"\nconst A: &str = "url(#grad)";\n',
            'fn f() -> String { format!("background-color: rgb({r}, {g}, {b});") }\n',
            'rsx! { div { class: "is-red white", title: "Red" } }\n',
            "const A: char = '\"';\nconst B: &str = \"see red\";\n",
        ]:
            self.passes(RUST, added)

    def test_new_off_scale_sizes_fail(self):
        self.fails(LAYOUT, ".c { padding: 7px; }\n", "7px")
        self.fails(LAYOUT, ".c { font-size: 14px; }\n", "14px")
        self.fails(LAYOUT, ".c {\n  gap:\n    9px;\n}\n", "9px")
        self.fails(THEME, ".c { grid-row-gap: 7px; }\n", "7px")
        self.fails(RUST, 'rsx! { div { style: "margin-top: 6px;" } }\n', "6px")
        self.fails(RUST, 'rsx! { text { font_size: "10" } }\n', "10")
        self.fails(PAGE, '<div style="padding: 3px"></div>\n', "3px")
        self.fails(RUST, "rsx! { text { font_size: 14, } }\n", "14")

    def test_allowed_sizes_pass(self):
        self.passes(
            LAYOUT,
            ".c {\n  margin: 0 auto;\n  padding: 50% 1px;\n  margin-top: -1px;\n"
            "  padding: 40px 56px;\n  margin: -8px 0 !important;\n  gap: var(--space-4);\n"
            "  font-size: var(--text-13);\n  font-size: 1.1rem;\n  font: inherit;\n"
            "  border: 3px solid;\n  width: 7px;\n  height: 7px;\n}\n",
        )
        self.passes(RUST, 'const A: &str = "gap: too large";\n')

    def test_scale_matches_the_rust_check(self):
        source = (HERE.parents[1] / "crates/calibr-app/src/components/scale_tests.rs").read_text(
            encoding="utf-8"
        )
        script = (HERE / "check_ui_tokens.py").read_text(encoding="utf-8")
        for name in ("TEXT_PX", "SPACE_PX"):
            rust = re.search(rf"const {name}: &\[u32\] = &\[([^\]]*)\];", source).group(1)
            python = re.search(rf"^{name} = \(([^)]*)\)", script, re.M).group(1)
            self.assertEqual(rust, python)

    def test_missing_inputs_do_not_pass(self):
        baseline = self.root / "scripts/ci/ui_tokens_baseline.json"
        saved = baseline.read_text(encoding="utf-8")
        for broken in ["", "[]", '{"a": 1}']:
            baseline.write_text(broken, encoding="utf-8")
            self.assertEqual(self.run_script().returncode, 2, broken)
        baseline.unlink()
        self.assertEqual(self.run_script().returncode, 2)
        baseline.write_text(saved, encoding="utf-8")
        (self.root / THEME).write_bytes(b"\xff\xfe")
        self.assertEqual(self.run_script().returncode, 2)
        shutil.rmtree(self.root / "crates/calibr-web/web")
        self.write(THEME, BASE[THEME])
        self.assertEqual(self.run_script().returncode, 2)


if __name__ == "__main__":
    unittest.main()
