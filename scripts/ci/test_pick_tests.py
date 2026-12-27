import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

from pick_tests import EVERYTHING, SLOW_UI, pick

BRANCH = "refs/heads/claude/x"

assert pick(BRANCH, ["crates/calibr-cam/src/post.rs", "CHANGELOG.md"]) == SLOW_UI
assert pick(BRANCH, ["crates/calibr-app/src/lib.rs"]) == EVERYTHING
assert pick(BRANCH, ["crates/calibr-cam/src/post.rs", "crates/calibr-frame/src/lib.rs"]) == EVERYTHING
assert pick(BRANCH, ["crates/calibr-cam/Cargo.toml"]) == EVERYTHING
assert pick(BRANCH, ["Cargo.lock"]) == EVERYTHING
assert pick(BRANCH, [".github/workflows/test.yml"]) == EVERYTHING
assert pick(BRANCH, []) == EVERYTHING
assert pick("refs/heads/main", ["crates/calibr-cam/src/post.rs"]) == EVERYTHING
assert pick("refs/tags/v1.0.0", ["crates/calibr-cam/src/post.rs"]) == EVERYTHING
print("ok")
