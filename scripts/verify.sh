#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# scripts/verify.sh — the repo's verify contract. The powers verify-gate runs
# this when the implementer agent finishes; non-zero exit blocks it. CI runs it
# on Linux, macOS and Windows (Git Bash). Keep it fast, deterministic, offline,
# and compatible with bash 3.2 (macOS /bin/bash): no mapfile, and no "${a[@]}"
# on possibly empty arrays under `set -u`.
set -euo pipefail
cd "$(dirname "$0")/.."

# Must be safe in a fresh checkout: isolation:worktree agents start with no
# deps installed. rust-toolchain.toml selects the toolchain and cargo fetches
# crates (pinned by Cargo.lock) on demand, so no bootstrap step is needed.

# 1. Licence headers. Every .rs/.py/.sh file, tracked or new (untracked but not
#    ignored), names its licence on line 1, or on line 2 after a shebang.
spdx='SPDX-License-Identifier: GPL-3.0-or-later'
missing=''
while IFS= read -r -d '' f; do
  [ -f "$f" ] || continue # tracked but deleted in the working tree
  line=$(head -n 1 "$f")
  case $line in '#!'*) line=$(sed -n 2p "$f") ;; esac
  case $line in *"$spdx"*) ;; *) missing="$missing  $f"$'\n' ;; esac
done < <(git ls-files -z --cached --others --exclude-standard -- '*.rs' '*.py' '*.sh')
if [ -n "$missing" ]; then
  printf 'verify: missing "%s" on line 1 (line 2 after a shebang):\n%s' "$spdx" "$missing" >&2
  exit 1
fi

# 2-4. Rust: formatting, lints, tests.
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
