#!/usr/bin/env python3
import collections
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINE = pathlib.Path(__file__).resolve().with_name("ui_tokens_baseline.json")
SOURCES = {
    "crates/calibr-app/assets": ".css",
    "crates/calibr-app/src": ".rs",
    "crates/calibr-web/src": ".rs",
    "crates/calibr-web/web": ".html",
}
TOKENS = "crates/calibr-app/assets/tokens.css"

NAMED = frozenset(
    """aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue
    blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk
    crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki
    darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen
    darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue
    dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite
    gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki
    lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan
    lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen
    lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen
    magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen
    mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream
    mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid
    palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum
    powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown
    seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen
    steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow
    yellowgreen""".split()
)
COLOUR_PROPERTY = re.compile(
    r"--.*|.*(?:color|fill|stroke)|background(?:-image)?|(?:box|text)-shadow|text-decoration"
    r"|(?:border|outline|column-rule)(?:-(?:top|right|bottom|left))?"
)
SPACING = re.compile(r"(?:padding|margin)(?:-.*)?|(?:grid-)?(?:row-|column-)?gap")
TEXT_PX = (11, 12, 13, 15, 18)
SPACE_PX = (2, 4, 8, 12, 16, 24)

HEX = re.compile(r"(?<![\w&#{])#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})(?![\w-])", re.I)
FUNCTION = re.compile(r"(?<![\w-])(?:rgb|hsl)a?\(((?:[^()]|\([^()]*\))*)\)", re.I)
NUMBER = re.compile(r"[+-]?(?:\d|\.\d).*")
WORD = re.compile(r"(?<![\w#.-])[a-z]+(?![\w(-])", re.I)
IGNORED = re.compile(r"url\([^)]*\)|var\(\s*--[\w-]+|\"[^\"]*\"|'[^']*'|\{[^{}]*\}")
SIZE_WORD = re.compile(r"-?\.?\d|.*(?:px|rem|em)\b|var\(|calc\(")

RUST_TOKEN = re.compile(
    r"(?P<comment>//[^\n]*|/\*.*?\*/)"
    r"|(?<![\w])b?r(?P<hashes>#*)\"(?P<raw>.*?)\"(?P=hashes)"
    r"|\"(?P<string>(?:\\.|[^\"\\])*)\""
    r"|(?P<char>'(?:\\[^']+|[^\\'])')"
    r"|(?<![\w.])(?P<number>\d+(?:\.\d+)?)"
    r"|(?P<path>::)|(?P<name>[A-Za-z_]\w*)|(?P<punct>[:,;{}()\[\]])",
    re.S,
)
SCRIPT_TOKEN = re.compile(
    r"//[^\n]*|/\*.*?\*/|\"((?:\\.|[^\"\\\n])*)\"|'((?:\\.|[^'\\\n])*)'|`((?:\\.|[^`\\])*)`",
    re.S,
)


def text_allowed(word):
    return (
        word in ("0", "auto", "inherit")
        or word.endswith("%")
        or any(word in (f"var(--text-{px})", f"{px // 10}.{px % 10}rem") for px in TEXT_PX)
    )


def space_allowed(word):
    size = word.removeprefix("-")
    if size in ("0", "auto", "inherit", "1px") or size.endswith("%"):
        return True
    if re.fullmatch(r"\d*\.?\d+px", size) and float(size[:-2]) > 24:
        return True
    return any(size in (f"var(--space-{px})", f"{px}px") for px in SPACE_PX)


def off_scale(prop, value):
    words = [word for word in value.split() if word != "!important"]
    if prop == "font-size":
        return [word for word in words if not text_allowed(word)]
    if prop == "font":
        return [] if value.strip() in ("", "inherit") else [" ".join(words)]
    if SPACING.fullmatch(prop):
        return [word for word in words if not space_allowed(word)]
    return []


def colours(prop, value):
    value_without_urls = re.sub(r"url\([^)]*\)", " ", value)
    coloured = prop is not None and COLOUR_PROPERTY.fullmatch(prop) is not None
    whole = value_without_urls.strip()
    for match in HEX.finditer(value_without_urls):
        digits = match.group()[1:]
        if len(digits) < 6 and digits.isdigit() and not coloured and match.group() != whole:
            continue
        yield match.group().lower()
    for match in FUNCTION.finditer(value_without_urls):
        parts = [part for part in re.split(r"[\s,/]+", match.group(1).strip()) if part]
        if "var(" not in match.group(1) and any(NUMBER.fullmatch(part) for part in parts[:3]):
            yield re.sub(r"\s+", "", match.group()).lower()
    if coloured:
        for match in WORD.finditer(IGNORED.sub(" ", value)):
            if match.group().lower() in NAMED:
                yield match.group().lower()


class File:
    def __init__(self, name, text):
        self.name = name
        self.text = text
        self.found = []

    def line(self, offset):
        return self.text.count("\n", 0, offset) + 1

    def add(self, offset, prop, value, strict):
        if prop in ("href", "xlink:href"):
            return
        line = self.line(offset)
        token = self.name == TOKENS and prop is not None and prop.startswith("--")
        if not token:
            self.found += [(value_, line) for value_ in colours(prop, value)]
        if prop is not None:
            words = off_scale(prop, value)
            self.found += [(w, line) for w in words if strict or SIZE_WORD.match(w)]

    def css(self, offset, css):
        css = re.sub(r"/\*.*?\*/", lambda m: re.sub(r"[^\n]", " ", m.group()), css, flags=re.S)
        for match in re.finditer(r"([^{};]*)([{};]|$)", css):
            segment, end = match.groups()
            declaration = re.match(r"\s*([-\w]+)\s*:", segment)
            if declaration and end != "{":
                value = segment[declaration.end() :]
                start = declaration.end() + len(value) - len(value.lstrip())
                self.add(offset + match.start() + start, declaration.group(1), value, True)

    def literal(self, offset, prop, text):
        start = 0
        for piece in text.split(";"):
            declaration = re.match(r"(?:\s|\\n|\\)*([-a-z][-\w]*)\s*:(?!:)", piece)
            if declaration:
                value = piece[declaration.end() :]
                self.add(offset + start, declaration.group(1), value, False)
            else:
                self.add(offset + start, prop, piece, False)
            start += len(piece) + 1

    def rust(self):
        prop, level, depth, previous = None, 0, 0, None
        for match in RUST_TOKEN.finditer(self.text):
            kind = match.lastgroup
            if kind == "comment":
                continue
            value = match.group(kind)
            if kind in ("raw", "string"):
                self.literal(match.start(kind), prop, value)
            elif kind == "number" and prop == "font-size":
                self.add(match.start(), prop, value, True)
            elif value == ":" and previous:
                prop, level = previous.replace("_", "-"), depth
            elif kind == "punct":
                if value in "{([":
                    depth += 1
                elif value in "})]":
                    depth -= 1
                    if depth < level:
                        prop = None
                elif value in ",;" and depth <= level:
                    prop = None
            previous = value if kind in ("name", "raw", "string") else None

    def script(self, offset, source):
        for match in SCRIPT_TOKEN.finditer(source):
            if match.lastindex:
                self.literal(offset + match.start(match.lastindex), None, match[match.lastindex])

    def html(self):
        page = re.sub(
            r"<!--.*?-->", lambda m: re.sub(r"[^\n]", " ", m.group()), self.text, flags=re.S
        )
        blocks = r"<(style|script)\b[^>]*>(.*?)</\1\s*>"
        for match in re.finditer(blocks, page, re.S | re.I):
            handler = self.css if match.group(1).lower() == "style" else self.script
            handler(match.start(2), match.group(2))
        page = re.sub(
            blocks, lambda m: re.sub(r"[^\n]", " ", m.group()), page, flags=re.S | re.I
        )
        for tag in re.finditer(r"<[a-zA-Z](?:\"[^\"]*\"|'[^']*'|[^'\">])*>", page):
            attributes = r"([-\w:]+)\s*=\s*(?:\"([^\"]*)\"|'([^']*)')"
            for match in re.finditer(attributes, tag.group()):
                group = 2 if match.group(2) is not None else 3
                offset = tag.start() + match.start(group)
                name = match.group(1).lower()
                if name == "style":
                    self.literal(offset, None, match.group(group))
                else:
                    self.add(offset, name, match.group(group), False)


def is_test(path):
    return "tests" in path.parts or path.stem == "tests" or path.stem.endswith("_tests")


def scan():
    found = {}
    for directory, suffix in SOURCES.items():
        base = ROOT / directory
        if not base.is_dir():
            raise OSError(f"scanned directory is missing: {directory}")
        for path in sorted(base.rglob(f"*{suffix}")):
            relative = path.relative_to(ROOT)
            if is_test(relative):
                continue
            source = File(relative.as_posix(), path.read_text(encoding="utf-8"))
            if suffix == ".css":
                source.css(0, source.text)
            elif suffix == ".rs":
                source.rust()
            else:
                source.html()
            if source.found:
                found[source.name] = source.found
    return found


def load_baseline():
    data = json.loads(BASELINE.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or not all(
        isinstance(values, dict) and all(type(n) is int and n > 0 for n in values.values())
        for values in data.values()
    ):
        raise ValueError("baseline is not {file: {value: count}}")
    return data


def main(argv):
    if argv not in ([], ["--write-baseline"]):
        print("usage: check_ui_tokens.py [--write-baseline]", file=sys.stderr)
        return 2
    try:
        found = scan()
        if argv:
            counts = {
                name: dict(sorted(collections.Counter(v for v, _ in items).items()))
                for name, items in sorted(found.items())
            }
            BASELINE.write_text(json.dumps(counts, indent=1) + "\n", encoding="utf-8")
            return 0
        baseline = load_baseline()
    except (OSError, ValueError) as error:
        print(f"check_ui_tokens: {error}", file=sys.stderr)
        return 2
    failed = False
    for name, items in sorted(found.items()):
        counts = collections.Counter(value for value, _ in items)
        allowed = baseline.get(name, {})
        for value, line in items:
            if counts[value] > allowed.get(value, 0):
                failed = True
                print(f"{name}:{line}: {value} ({counts[value]} found, {allowed.get(value, 0)} allowed)")
    if failed:
        print("Use a token from tokens.css or a value on the scale.")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
