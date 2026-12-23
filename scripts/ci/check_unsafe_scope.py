#!/usr/bin/env python3
import pathlib
import sys
import tomllib

EXEMPT_CRATE = "calibr-py"


def inherits_workspace_lints(data):
    return data.get("lints", {}).get("workspace") is True


def main(root):
    base = pathlib.Path(root)
    failures = []
    top = tomllib.loads((base / "Cargo.toml").read_text(encoding="utf-8"))
    if top.get("workspace", {}).get("lints", {}).get("rust", {}).get("unsafe_code") != "forbid":
        failures.append("Cargo.toml: [workspace.lints.rust] unsafe_code must be \"forbid\"")
    if "package" in top and not inherits_workspace_lints(top):
        failures.append("Cargo.toml: root package must set [lints] workspace = true")
    for manifest in sorted((base / "crates").glob("*/Cargo.toml")):
        crate = manifest.parent.name
        if crate == EXEMPT_CRATE:
            continue
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        if not inherits_workspace_lints(data):
            failures.append(f"{manifest}: crate {crate} must set [lints] workspace = true (unsafe is allowed only in {EXEMPT_CRATE})")
    for failure in failures:
        print(failure)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "."))
