#!/usr/bin/env python3
import argparse
import ast
import bisect
import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INDEX = "docs/CODE_INDEX.md"
STATUSES = ("unchanged", "moved", "changed", "no-history", "removed")
INDEX_LINE = re.compile(r"^- `([^`]+)`(?: — (.*))?$")
ENTRY = re.compile(r"^(.*):(\d+)$")
TOKEN = re.compile(r"[^\W\d]\w*|\d\w*|\S")
SPECIAL = re.compile(r"//|/\*|(?<!\w)(?P<raw>b?r(?P<hashes>#*)\")|(?<!\w)b?\"|(?<!\w)b?'")
MODIFIERS = {"pub", "async", "const", "unsafe", "extern", "default"}
DECL_WORDS = {"struct", "enum", "trait", "type"}
IMPL_PREFIX = {None, ";", "{", "}", "]", "unsafe", "default"}
RAW_DECL = re.compile(r"\b(?:fn|struct|enum|trait|type|def|class)\s+([^\W\d]\w*)")


def sha16(data):
    return hashlib.sha256(data).hexdigest()[:16]


def git(root, *args, data=None):
    return subprocess.run(
        ["git", "--literal-pathspecs", "-C", str(root), *args],
        input=data,
        capture_output=True,
        check=True,
    ).stdout


def tracked_sources(root):
    names = git(root, "ls-files", "-z").decode("utf-8").split("\0")
    return sorted(name for name in names if name.endswith((".rs", ".py")) and (root / name).is_file())


def read_blobs(root, shas):
    if not shas:
        return {}
    output = git(root, "cat-file", "--batch", data=("\n".join(shas) + "\n").encode())
    blobs = {}
    position = 0
    for sha in shas:
        end = output.index(b"\n", position)
        header = output[position:end].split()
        position = end + 1
        if len(header) < 3:
            continue
        size = int(header[2])
        blobs[sha] = output[position : position + size]
        position += size + 1
    return blobs


def history(root, paths):
    if not paths:
        return defaultdict(dict)
    output = git(
        root, "log", "--all", "-m", "--root", "--no-renames", "--raw", "--no-abbrev", "--format=", "-z", "--", *paths
    ).split(b"\0")
    pairs = set()
    index = 0
    while index < len(output):
        token = output[index]
        if token.startswith(b":") and index + 1 < len(output):
            new_sha = token.split()[3].decode("ascii")
            if new_sha.strip("0"):
                pairs.add((output[index + 1].decode("utf-8"), new_sha))
            index += 2
        else:
            index += 1
    blobs = read_blobs(root, sorted({sha for _, sha in pairs}))
    versions = defaultdict(dict)
    for path, sha in pairs:
        if sha in blobs:
            versions[path][sha16(blobs[sha])] = blobs[sha]
    return versions


class Lines:
    def __init__(self, text):
        self.lines = text.split("\n")
        self.starts = [0] + [match.end() for match in re.finditer("\n", text)]

    def number(self, position):
        return bisect.bisect_right(self.starts, position)


def blank(segment):
    return re.sub(r"[^\n]", " ", segment)


def block_comment_end(text, start):
    depth = 0
    index = start
    while index < len(text):
        if text.startswith("/*", index):
            depth += 1
            index += 2
        elif text.startswith("*/", index):
            depth -= 1
            index += 2
            if depth == 0:
                return index
        else:
            index += 1
    return len(text)


def mask_rust(text):
    pieces = []
    position = 0
    search_from = 0
    while True:
        found = SPECIAL.search(text, search_from)
        if found is None:
            break
        start, token = found.start(), found.group()
        if token == "//":
            end = text.find("\n", start)
            end = len(text) if end < 0 else end
        elif token == "/*":
            end = block_comment_end(text, start)
        elif found.group("raw") is not None:
            closing = '"' + found.group("hashes")
            end = text.find(closing, found.end())
            end = len(text) if end < 0 else end + len(closing)
        elif token.endswith("'"):
            quote = found.end() - 1
            if text[quote + 1 : quote + 2] == "\\":
                end = text.find("'", quote + 3)
                end = len(text) if end < 0 else end + 1
            elif text[quote + 2 : quote + 3] == "'":
                end = quote + 3
            else:
                search_from = found.end()
                continue
        else:
            end = found.end()
            while end < len(text) and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            end = min(end + 1, len(text))
        pieces.append(text[position:start])
        pieces.append(blank(text[start:end]))
        position = search_from = end
    pieces.append(text[position:])
    return "".join(pieces)


def rust_tokens(masked):
    raw = [(match.group(), match.start()) for match in TOKEN.finditer(masked)]
    tokens = []
    index = 0
    while index < len(raw):
        if raw[index][0] == "'":
            index += 2
            continue
        tokens.append(raw[index])
        index += 1
    return tokens


def back_match(values, index, opener, closer):
    depth = 0
    for position in range(index, -1, -1):
        if values[position] == closer:
            depth += 1
        elif values[position] == opener:
            depth -= 1
            if depth == 0:
                return position
    return None


def item_start(values, index):
    start = index
    attributes = []
    while start > 0:
        previous = values[start - 1]
        if previous in MODIFIERS:
            start -= 1
        elif previous == ")":
            opener = back_match(values, start - 1, "(", ")")
            if opener is None or opener == 0 or values[opener - 1] != "pub":
                break
            start = opener - 1
        elif previous == "]":
            opener = back_match(values, start - 1, "[", "]")
            if opener is None or opener == 0 or values[opener - 1] != "#":
                break
            attributes.append(values[opener + 1 : start - 1])
            start = opener - 1
        else:
            break
    return start, attributes


def header_end(values, index):
    depth = 0
    for position in range(index + 1, len(values)):
        value = values[position]
        if value in ("(", "["):
            depth += 1
        elif value in (")", "]"):
            depth -= 1
        elif depth == 0 and value in ("{", ";"):
            return position
    return None


def path_name(values):
    name = None
    depth = 0
    for value in values:
        if value == "where":
            break
        if value == "<":
            if depth == 0 and name is not None:
                break
            depth += 1
        elif value == ">":
            depth -= 1
        elif depth == 0 and value.isidentifier():
            name = value
    return name


def impl_owner(values):
    start = 0
    if values[:1] == ["<"]:
        depth = 0
        for position, value in enumerate(values):
            depth += (value == "<") - (value == ">")
            if depth == 0:
                start = position + 1
                break
    depth = 0
    for position in range(start, len(values)):
        value = values[position]
        depth += (value == "<") - (value == ">")
        if depth == 0 and value == "for":
            return path_name(values[position + 1 :])
    return path_name(values[start:])


def scan_rust(text):
    lines = Lines(text)
    tokens = rust_tokens(mask_rust(text))
    values = [value for value, _ in tokens]
    positions = [position for _, position in tokens]
    count = len(values)
    partner = {}
    open_stack = []
    for index, value in enumerate(values):
        if value == "{":
            open_stack.append(index)
        elif value == "}" and open_stack:
            partner[open_stack.pop()] = index
    items = {}
    for index, value in enumerate(values):
        named = index + 1 < count and values[index + 1].isidentifier()
        if value in ("fn", "trait", "mod") and named:
            end = header_end(values, index)
            if end is not None:
                items[index] = (value, values[index + 1], end)
        elif value == "impl" and (values[index - 1] if index else None) in IMPL_PREFIX:
            end = header_end(values, index)
            if end is not None:
                items[index] = ("impl", impl_owner(values[index + 1 : end]), end)
    bodies = {end: (index, kind, name) for index, (kind, name, end) in items.items() if values[end] == "{"}
    frames = []
    fns = []
    decls = []
    for index, value in enumerate(values):
        if value == "{":
            parent_test = frames[-1]["test"] if frames else False
            frame = {"kind": "other", "name": None, "test": parent_test}
            if index in bodies:
                keyword, kind, name = bodies[index]
                own = any("test" in attr for attr in item_start(values, keyword)[1])
                frame = {"kind": kind, "name": name, "test": parent_test or own or (kind == "mod" and name == "tests")}
            frames.append(frame)
        elif value == "}":
            if frames:
                frames.pop()
        if index in items and items[index][0] == "fn":
            kind, name, end = items[index]
            first, attributes = item_start(values, index)
            test = (frames[-1]["test"] if frames else False) or any("test" in attr for attr in attributes)
            owner = None
            for frame in reversed(frames):
                if frame["kind"] in ("impl", "trait"):
                    owner = frame["name"]
                    break
            start_line = lines.number(positions[first])
            while start_line > 1 and lines.lines[start_line - 2].lstrip().startswith("///"):
                start_line -= 1
            stop = partner.get(end, end)
            end_line = lines.number(positions[stop])
            fns.append(
                {
                    "name": name,
                    "owner": owner,
                    "line": lines.number(positions[index]),
                    "start": start_line,
                    "end": end_line,
                    "text": "\n".join(lines.lines[start_line - 1 : end_line]),
                    "test": test,
                    "nested": any(frame["kind"] == "fn" for frame in frames),
                }
            )
        if value in DECL_WORDS or (value == "fn" and index in items):
            if index + 1 < count and values[index + 1].isidentifier():
                top = not any(frame["kind"] == "fn" for frame in frames)
                decls.append((values[index + 1], lines.number(positions[index]), top))
    return {"fns": fns, "decls": decls}


def scan_python(text):
    lines = text.split("\n")
    fns = []
    decls = []

    def visit(node, owner, nested):
        for child in ast.iter_child_nodes(node):
            if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                first = min([child.lineno] + [item.lineno for item in child.decorator_list])
                decls.append((child.name, child.lineno, not nested))
                if isinstance(child, ast.ClassDef):
                    visit(child, child.name, nested)
                else:
                    fns.append(
                        {
                            "name": child.name,
                            "owner": owner,
                            "line": child.lineno,
                            "start": first,
                            "end": child.end_lineno,
                            "text": "\n".join(lines[first - 1 : child.end_lineno]),
                            "test": child.name.startswith("test"),
                            "nested": nested,
                        }
                    )
                    visit(child, None, True)
            else:
                visit(child, owner, nested)

    visit(ast.parse(text), None, False)
    return {"fns": fns, "decls": decls}


def scan(path, text):
    if path.endswith(".rs"):
        return scan_rust(text)
    return scan_python(text)


def split_key(key):
    parts = key.split("::")
    owner = parts[-2] if len(parts) > 1 and parts[-2][:1].isupper() else None
    return parts[-1], owner


def id_line(record):
    return int(record["id"].rsplit(":", 1)[1])


def nearest(candidates, line):
    return min(candidates, key=lambda fn: abs(fn["line"] - line), default=None)


def same_signature(fns, name, owner):
    exact = [fn for fn in fns if fn["name"] == name and fn["owner"] == owner]
    if exact or owner is not None:
        return exact
    free = [fn for fn in fns if fn["name"] == name and fn["owner"] is None]
    return free or [fn for fn in fns if fn["name"] == name]


def is_test_path(path):
    name = path.rsplit("/", 1)[-1]
    return "/tests/" in f"/{path}" or name.startswith("test_") or name.endswith(("_tests.rs", "tests.rs"))


def in_scope(path):
    return path.endswith(".rs") and "src" in path.split("/")[:-1] and not is_test_path(path)


def render(data, ascii_mode, newline):
    return json.dumps(data, indent=2, ensure_ascii=ascii_mode) + ("\n" if newline else "")


def load_graphs(root):
    graphs = []
    for path in sorted((root / "codegraph").glob("*.json")):
        raw = path.read_bytes().decode("utf-8")
        data = json.loads(raw)
        ascii_mode, newline = False, True
        for candidate_ascii in (False, True):
            for candidate_newline in (True, False):
                if render(data, candidate_ascii, candidate_newline) == raw:
                    ascii_mode, newline = candidate_ascii, candidate_newline
        graphs.append({"path": path, "name": path.name, "data": data, "raw": raw, "ascii": ascii_mode, "newline": newline})
    return graphs


class Plan:
    def __init__(self, root):
        self.root = root
        self.graphs = []
        self.entries = []
        self.items = []
        self.new = []
        self.hashes = {}
        self.parsed = {}
        self.sources = []
        self.current = {}


def classify(path, key, record, versions, parsed, by_signature, old_cache):
    name, owner = split_key(key)
    line = id_line(record)
    here = same_signature(parsed[path]["fns"], name, owner) if path in parsed else []
    data = versions.get(path, {}).get(record["file_sha16"])
    if data is None:
        found = nearest(here, line)
        return "no-history", (path, found) if found else None
    cache_key = (path, record["file_sha16"])
    if cache_key not in old_cache:
        old_cache[cache_key] = scan(path, data.decode("utf-8", errors="replace"))["fns"]
    old = nearest(same_signature(old_cache[cache_key], name, owner), line)
    if old is None:
        found = nearest(here, line)
        return "changed", (path, found) if found else None
    exact = [fn for fn in here if fn["text"] == old["text"]]
    if exact:
        return "unchanged", (path, nearest(exact, line))
    for other, fn in by_signature.get((name, owner), []):
        if other != path and fn["text"] == old["text"]:
            return "moved", (other, fn)
    found = nearest(here, line)
    if found:
        return "changed", (path, found)
    return "removed", None


def crate_of(path):
    parts = path.split("/")
    return parts[1] if parts[0] == "crates" and len(parts) > 2 else None


def same_crate_candidates(plan, path, name, owner, covered):
    found = []
    for other in sorted(plan.parsed):
        if crate_of(other) != crate_of(path):
            continue
        for fn in same_signature(plan.parsed[other]["fns"], name, owner):
            if (other, fn["line"]) not in covered:
                found.append((other, fn))
    return found


def analyse(root):
    root = Path(root)
    plan = Plan(root)
    plan.graphs = load_graphs(root)
    plan.sources = tracked_sources(root)
    node_files = sorted({record["file"] for graph in plan.graphs for record in graph["data"]["nodes"].values()})
    for path in sorted(set(plan.sources) | set(node_files)):
        if (root / path).is_file():
            plan.current[path] = (root / path).read_bytes()
    plan.hashes = {path: sha16(data) for path, data in plan.current.items()}
    plan.parsed = {
        path: scan(path, plan.current[path].decode("utf-8", errors="replace"))
        for path in plan.sources
        if path in plan.current
    }
    versions = history(root, node_files)
    for path, data in plan.current.items():
        versions[path][plan.hashes[path]] = data
    by_signature = defaultdict(list)
    for path in sorted(plan.parsed):
        for fn in plan.parsed[path]["fns"]:
            by_signature[(fn["name"], fn["owner"])].append((path, fn))
    old_cache = {}
    covered = set()
    pending = []
    for index, graph in enumerate(plan.graphs):
        for key, record in graph["data"]["nodes"].items():
            status, location = classify(
                record["file"], key, record, versions, plan.parsed, by_signature, old_cache
            )
            if status == "removed":
                pending.append((index, key, record))
                continue
            if location is not None:
                covered.add((location[0], location[1]["line"]))
            plan.entries.append({"graph": index, "key": key, "status": status, "location": location})
    for index, key, record in pending:
        name, owner = split_key(key)
        candidates = same_crate_candidates(plan, record["file"], name, owner, covered)
        if candidates:
            status = "moved"
            location = candidates[0]
        else:
            status, location = "removed", None
        plan.entries.append(
            {"graph": index, "key": key, "status": status, "location": location, "candidates": candidates}
        )
        if location is not None:
            covered.add((location[0], location[1]["line"]))
    for entry in plan.entries:
        record = plan.graphs[entry["graph"]]["data"]["nodes"][entry["key"]]
        location = entry["location"]
        item = {
            "graph": plan.graphs[entry["graph"]]["name"],
            "key": entry["key"],
            "file": record["file"],
            "id": record["id"],
            "status": entry["status"],
            "current": None if location is None else {"file": location[0], "line": location[1]["line"]},
        }
        if len(entry.get("candidates", [])) > 1:
            item["candidates"] = [{"file": path, "line": fn["line"]} for path, fn in entry["candidates"]]
        plan.items.append(item)
    for path in sorted(plan.parsed):
        if not in_scope(path):
            continue
        for fn in plan.parsed[path]["fns"]:
            if fn["test"] or fn["nested"] or (path, fn["line"]) in covered:
                continue
            plan.new.append({"file": path, "line": fn["line"], "name": fn["name"], "owner": fn["owner"]})
    return plan


def counts(plan):
    result = {status: 0 for status in STATUSES}
    for item in plan.items:
        result[item["status"]] += 1
    result["new"] = len(plan.new)
    return result


def regenerate_entries(entries, decls):
    names = defaultdict(list)
    for name, number, _ in decls:
        names[name].append(number)
    parsed = []
    for entry in entries:
        match = ENTRY.match(entry.strip())
        if match:
            parsed.append((match[1].strip("`").split("::")[-1], int(match[2])))
        else:
            parsed.append(entry)
    result = [None] * len(parsed)
    used = defaultdict(set)
    pending = []
    for position, item in enumerate(parsed):
        if isinstance(item, str):
            result[position] = item
            continue
        name, number = item
        if number in names.get(name, []) and number not in used[name]:
            used[name].add(number)
            result[position] = f"{name}:{number}"
        else:
            pending.append(position)
    for position in pending:
        name, number = parsed[position]
        free = [line for line in names.get(name, []) if line not in used[name]]
        if free:
            target = min(free, key=lambda line: abs(line - number))
            used[name].add(target)
            result[position] = f"{name}:{target}"
    return [entry for entry in result if entry]


def raw_declarations(text, decls):
    seen = {(name, number) for name, number, _ in decls}
    extra = []
    for number, line in enumerate(text.split("\n"), 1):
        for match in RAW_DECL.finditer(line):
            if (match[1], number) not in seen:
                extra.append((match[1], number, True))
    return decls + extra


def index_line(path, entries):
    return f"- `{path}` — {', '.join(entries)}" if entries else f"- `{path}`"


def rebuild_index(plan):
    raw = (plan.root / INDEX).read_bytes().decode("utf-8")
    out = []
    listed = set()
    for line in raw.split("\n"):
        match = INDEX_LINE.match(line)
        if not match:
            out.append(line)
            continue
        path = match[1]
        listed.add(path)
        if path not in plan.current:
            continue
        if path not in plan.parsed:
            out.append(line)
            continue
        entries = (match[2] or "").split(", ") if match[2] else []
        decls = raw_declarations(plan.current[path].decode("utf-8", errors="replace"), plan.parsed[path]["decls"])
        out.append(index_line(path, regenerate_entries(entries, decls)))
    for path in sorted(set(plan.parsed) - listed):
        entries = [f"{name}:{number}" for name, number, top in plan.parsed[path]["decls"] if top]
        new_line = index_line(path, entries)
        position = None
        for number, line in enumerate(out):
            match = INDEX_LINE.match(line)
            if match and match[1] > path:
                position = number
                break
        if position is None:
            matches = [number for number, line in enumerate(out) if INDEX_LINE.match(line)]
            position = matches[-1] + 1 if matches else len(out)
        out.insert(position, new_line)
    return "\n".join(out), raw


def write(root):
    plan = analyse(root)
    for entry in plan.entries:
        nodes = plan.graphs[entry["graph"]]["data"]["nodes"]
        if entry["status"] == "unchanged":
            path, fn = entry["location"]
            nodes[entry["key"]]["id"] = f"{path}:{fn['line']}"
            nodes[entry["key"]]["file_sha16"] = plan.hashes[path]
        elif entry["status"] == "removed":
            del nodes[entry["key"]]
    for graph in plan.graphs:
        text = render(graph["data"], graph["ascii"], graph["newline"])
        if text != graph["raw"]:
            graph["path"].write_bytes(text.encode("utf-8"))
    text, raw = rebuild_index(plan)
    if text != raw:
        (plan.root / INDEX).write_bytes(text.encode("utf-8"))
    return plan


def report_json(plan):
    data = {status: [] for status in STATUSES}
    for item in plan.items:
        data[item["status"]].append(item)
    data["new"] = plan.new
    return data


def main(argv=None):
    parser = argparse.ArgumentParser(prog="sync.py")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--json")
    parser.add_argument("--root", default=str(ROOT))
    args = parser.parse_args(argv)
    if args.report == args.write:
        parser.error("choose exactly one of --report or --write")
    plan = write(args.root) if args.write else analyse(args.root)
    for status, count in counts(plan).items():
        print(f"{status}: {count}")
    if args.json:
        Path(args.json).write_text(json.dumps(report_json(plan), indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
