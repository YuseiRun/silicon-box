#!/usr/bin/env bash
# Build the silicon-box TUI for macOS.
set -euo pipefail
cd "$(dirname "$0")/.."

# Keep the build machine's home directory out of the compiled binary.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$(pwd)=/src --remap-path-prefix=$HOME=/build"

command -v cargo >/dev/null || { echo "cargo not found - install Rust from https://rustup.rs"; exit 1; }

cargo build --release

mkdir -p dist
cp target/release/silicon-box "dist/silicon-box-macos-$(uname -m)"
echo "built: dist/silicon-box-macos-$(uname -m)"
