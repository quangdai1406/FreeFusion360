#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/../.." || exit
base="${1:-origin/main}"
failed=()
skipped=()
step() {
  echo "== $*"
  "$@" || failed+=("$*")
}
optional() {
  if command -v "$1" >/dev/null 2>&1; then
    step "$@"
  else
    skipped+=("$1")
  fi
}
step cargo fmt --all --check
step cargo clippy --workspace --all-targets -- -D warnings
step cargo check -p calibr-web --target wasm32-unknown-unknown
step env RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
step cargo test --workspace --doc
optional shellcheck scripts/ci/*.sh
step scripts/ci/check_file_sizes.sh
step python3 scripts/ci/check_no_comments.py "$base"
step python3 -I scripts/ci/check_key_hints.py
step python3 -I scripts/ci/check_ui_tokens.py
step python3 -I scripts/ci/test_check_ui_tokens.py
step python3 -I scripts/ci/test_pick_tests.py
if command -v cargo-deny >/dev/null 2>&1; then
  step cargo deny check licenses
else
  skipped+=(cargo-deny)
fi
for s in "${skipped[@]:-}"; do [ -n "$s" ] && echo "SKIPPED (not installed): $s"; done
if [ "${#failed[@]}" -gt 0 ]; then
  printf 'FAILED: %s\n' "${failed[@]}"
  exit 1
fi
echo "local lint passed"
