import os
import subprocess

SLOW_UI = (
    "not (package(calibr-app) and test(/^(screenshots::ui_defect_tests"
    "|studio_renderer::control_state_tests|studio_renderer::row_state_tests)::/))"
)
EVERYTHING = "all()"
UI_PREFIXES = (
    "crates/calibr-app/",
    "crates/calibr-frame/",
    "crates/calibr-studio-core/",
    "crates/calibr-view/",
    ".github/",
    "scripts/ci/pick_tests.py",
)


def touches_ui(path):
    return path.startswith(UI_PREFIXES) or path.endswith(("Cargo.toml", "Cargo.lock"))


def pick(ref, files):
    if ref == "refs/heads/main" or ref.startswith("refs/tags/") or not files:
        return EVERYTHING
    if any(touches_ui(path) for path in files):
        return EVERYTHING
    return SLOW_UI


def changed_files():
    done = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "origin/main...HEAD"],
        capture_output=True,
        text=True,
    )
    return done.stdout.split() if done.returncode == 0 else []


if __name__ == "__main__":
    print(pick(os.environ.get("GITHUB_REF", ""), changed_files()))
