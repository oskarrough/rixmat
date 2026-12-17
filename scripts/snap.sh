#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export TZ=UTC LC_ALL=C
cargo build --locked -p rixmat-app --bin rixmat
app=${CARGO_TARGET_DIR:-target}/debug/rixmat
mkdir -p snaps
"$app" --snap snaps/default.png
for scene in settings appearance advanced palette paper sas gif debug signin signin-password signin-keyring signing-in; do
  "$app" --snap "snaps/$scene.png" --scene "$scene"
done
