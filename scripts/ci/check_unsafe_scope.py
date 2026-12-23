#!/usr/bin/env python3
import pathlib
import sys
import tomllib

EXEMPT_CRATE = "calibr-py"


def main(root):
    failed = False
    for manifest in sorted(pathlib.Path(root, "crates").glob("*/Cargo.toml")):
        crate = manifest.parent.name
        if crate == EXEMPT_CRATE:
            continue
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        if data.get("lints", {}).get("workspace") is not True:
            print(f"{manifest}: crate {crate} must set [lints] workspace = true (unsafe is allowed only in {EXEMPT_CRATE})")
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "."))
