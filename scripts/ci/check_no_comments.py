#!/usr/bin/env python3
import ast
import io
import re
import subprocess
import sys
import tokenize

HUNK = re.compile(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@")
RUST_COMMENT = re.compile(r"^\s*(//(?![/!])|////|/\*)")


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def changed_lines(base, path):
    lines = set()
    for row in git("diff", "--unified=0", f"{base}...HEAD", "--", path).splitlines():
        match = HUNK.match(row)
        if match:
            start = int(match.group(1))
            lines.update(range(start, start + int(match.group(2) or 1)))
    return lines


def rust_findings(source):
    for number, line in enumerate(source.splitlines(), 1):
        if RUST_COMMENT.match(line):
            yield number, number, "comment line"


def python_findings(source):
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        number, column = token.start
        shebang = number == 1 and column == 0 and token.string.startswith("#!")
        if token.type == tokenize.COMMENT and not shebang:
            yield number, number, "comment"
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
            if ast.get_docstring(node) is not None:
                doc = node.body[0]
                yield doc.lineno, doc.end_lineno, "docstring"


def main(base):
    failed = False
    paths = git("diff", "--name-only", "--diff-filter=AMR", f"{base}...HEAD", "--", "*.py", "*.rs")
    for path in paths.splitlines():
        source = git("show", f"HEAD:{path}")
        check = rust_findings if path.endswith(".rs") else python_findings
        changed = changed_lines(base, path)
        for first, last, what in check(source):
            if changed.intersection(range(first, last + 1)):
                print(f"{path}:{first}: {what}")
                failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: check_no_comments.py <base-ref>")
    sys.exit(main(sys.argv[1]))
