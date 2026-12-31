#!/usr/bin/env python3
import bisect
import pathlib
import re
import sys

SOURCE = pathlib.PurePosixPath("crates/calibr-app/src")
SKIP_FILES = frozenset({"commands.rs", "commands_toolbar.rs", "tests.rs"})
SKIP_SUFFIXES = ("_tests.rs", "_test.rs")
SKIP_DIRS = frozenset({"bin", "tests"})
ALLOWED = frozenset({"(N)", "Young's Modulus (E)", "ΣF (N)", "ΣR (N)"})
KEY_NAMES = "Esc|Enter|Tab|Space|Backspace|Delete|Del|Home|End|PageUp|PageDown|Insert"
FUNCTION_KEYS = r"F(?:[1-9]|1[0-2])(?:-F(?:[1-9]|1[0-2]))?"
MODIFIERS = "Ctrl|Shift|Alt|Cmd|Meta"
MODIFIED = rf"(?:{MODIFIERS})(?:[+/](?:{MODIFIERS}))*[+/][A-Za-z0-9]+"
PARENTHESISED = re.compile(
    rf"\((?:[A-Z]|\^[A-Z]|{FUNCTION_KEYS}|{MODIFIED}|{KEY_NAMES})\)"
)
BARE = re.compile(r"\bF(?:[1-9]|1[0-2]) [A-Z]{2,}\b|\bPress [A-Z]\b|(?i:\(key \w{1,3}\))")
PATTERNS = (PARENTHESISED, BARE)
RAW = re.compile(r'b?r(#*)"')
CFG_TEST = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")


def is_word(char):
    return char.isalnum() or char == "_"


def lex(text):
    out = list(text)
    literals = []
    size = len(text)

    def blank(start, end):
        for index in range(start, end):
            if out[index] != "\n":
                out[index] = " "

    i = 0
    while i < size:
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = size if end < 0 else end
            blank(i, end)
            i = end
            continue
        if text.startswith("/*", i):
            depth, end = 0, i
            while end < size:
                if text.startswith("/*", end):
                    depth += 1
                    end += 2
                elif text.startswith("*/", end):
                    depth -= 1
                    end += 2
                    if depth == 0:
                        break
                else:
                    end += 1
            blank(i, min(end, size))
            i = min(end, size)
            continue
        raw = None
        if text[i] in "br" and (i == 0 or not is_word(text[i - 1])):
            raw = RAW.match(text, i)
        if raw:
            hashes = raw.group(1)
            close = text.find('"' + hashes, raw.end())
            close = size if close < 0 else close
            literals.append((raw.end(), text[raw.end():close]))
            end = min(size, close + 1 + len(hashes))
            blank(i, end)
            i = end
            continue
        if text[i] == '"':
            end = i + 1
            while end < size and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            end = min(end, size)
            literals.append((i + 1, text[i + 1:end]))
            blank(i, min(end + 1, size))
            i = end + 1
            continue
        if text[i] == "'":
            if text.startswith("\\", i + 1):
                close = text.find("'", i + 3)
                if close > 0:
                    blank(i, close + 1)
                    i = close + 1
                    continue
            elif text.startswith("'", i + 2):
                blank(i, i + 3)
                i += 3
                continue
        i += 1
    return "".join(out), literals


def test_module_spans(masked):
    spans = []
    for match in CFG_TEST.finditer(masked):
        depth = 0
        end = match.end() - 1
        for end in range(match.end() - 1, len(masked)):
            if masked[end] == "{":
                depth += 1
            elif masked[end] == "}":
                depth -= 1
                if depth == 0:
                    break
        spans.append((match.start(), end))
    return spans


def skipped(relative):
    parts = relative.parts
    name = parts[-1]
    return bool(SKIP_DIRS & set(parts[:-1])) or name in SKIP_FILES or name.endswith(SKIP_SUFFIXES)


def scan_file(path, shown):
    text = path.read_text(encoding="utf-8")
    masked, literals = lex(text)
    spans = test_module_spans(masked)
    starts = [0] + [match.end() for match in re.finditer("\n", text)]
    lines = text.split("\n")
    found = []
    for start, value in literals:
        if value in ALLOWED or any(low <= start <= high for low, high in spans):
            continue
        for pattern in PATTERNS:
            for match in pattern.finditer(value):
                line = bisect.bisect_right(starts, start + match.start())
                found.append((shown, line, lines[line - 1].strip()))
    return list(dict.fromkeys(found))


def main(argv):
    if len(argv) > 2:
        print("usage: check_key_hints.py [REPO_ROOT]", file=sys.stderr)
        return 2
    root = pathlib.Path(argv[1]) if len(argv) == 2 else pathlib.Path.cwd()
    source = root / SOURCE
    rust = sorted(source.rglob("*.rs")) if source.is_dir() else []
    if not rust:
        print(f"no Rust sources under {source}", file=sys.stderr)
        return 2
    checked = [path for path in rust if not skipped(path.relative_to(source))]
    found = []
    for path in checked:
        found += scan_file(path, path.relative_to(root).as_posix())
    for shown, line, text in found:
        print(f"{shown}:{line}: {text}")
    print(f"{len(found)} key hint(s) in {len(checked)} file(s)")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
