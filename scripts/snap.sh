#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export TZ=UTC LC_ALL=C
cargo build --locked -p rixmax-app --bin rixmax
app=${CARGO_TARGET_DIR:-target}/debug/rixmax
mkdir -p snaps
"$app" --snap snaps/default.png
for scene in palette paper sas debug minimal signin signin-password signing-in; do
  "$app" --snap "snaps/$scene.png" --scene "$scene"
done
