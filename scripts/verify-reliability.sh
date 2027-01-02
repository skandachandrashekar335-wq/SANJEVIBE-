#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Reusable single-command playback reliability & security verification suite.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
cd "$(git rev-parse --show-toplevel)"

cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
npm run build
node --experimental-strip-types --test src/lib/*.test.ts
npm audit --omit=dev
python3 scripts/configure-android-release.py --self-test
python3 scripts/test_release_classifier.py
git diff --check

echo "verify-reliability.sh: ALL CHECKS PASSED"
