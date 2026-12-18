#!/usr/bin/env bash
# Build SolidCraft with the Gradiance "Physics" workspace.
#   SOLIDCRAFT_DIR   existing checkout to patch (default: ../../solidcraft-gradiance next to the repo)
#   CARGO_TARGET_DIR target dir (default: $HOME/sc-target)
# SolidCraft pins rustc 1.99.1 (its rust-toolchain.toml); rustup installs it on first use.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"            # .../rewrite/solidcraft-host
REWRITE="$(dirname "$HERE")"                     # .../rewrite
BASE=fd0647f8
SC="${SOLIDCRAFT_DIR:-$(dirname "$(dirname "$REWRITE")")/solidcraft-gradiance}"
if [ ! -d "$SC/.git" ]; then
  git clone https://github.com/tangency-labs/solidcraft "$SC"
fi
cd "$SC"
git checkout -q "$BASE"
git checkout -q -B gradiance-host
git apply --index "$HERE/gradiance-host.patch"
ln -sfn "$REWRITE" "$SC/gradiance"               # patch's Cargo.toml paths: ../../gradiance/crates/...
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/sc-target}"
cargo build -p solidcraft -j"${JOBS:-2}"
echo "built: $CARGO_TARGET_DIR/debug/solidcraft"
echo "run:   GRADIANCE_DEMO=nested GRADIANCE_PLAY=90 $CARGO_TARGET_DIR/debug/solidcraft"
