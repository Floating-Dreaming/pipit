#!/usr/bin/env bash
# Local pre-release coverage helper. Does not fail the process on low coverage;
# it prints a summary so a release candidate can be inspected before tagging.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required" >&2
  exit 1
fi

rustup component add llvm-tools-preview >/dev/null
if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
  cargo install cargo-llvm-cov --locked
fi

mkdir -p target/coverage
cargo llvm-cov --workspace --locked --summary-only | tee target/coverage/summary.txt
cargo llvm-cov --workspace --locked --html --output-dir target/coverage/html
echo "Coverage summary: target/coverage/summary.txt"
echo "HTML report: target/coverage/html/index.html"
