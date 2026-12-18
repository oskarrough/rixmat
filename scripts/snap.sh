#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export TZ=UTC LC_ALL=C
cargo build --locked -p rixmat-app --bin rixmat
app=${CARGO_TARGET_DIR:-target}/debug/rixmat
mkdir -p snaps
"$app" --snap snaps/default.png
for scene in controls controls-paper room join join-paper new-room new-room-paper new-space new-space-paper new-dm new-dm-paper pins pins-paper profile profile-paper room-prefs room-prefs-paper members members-paper feed feed-paper typing typing-paper invite settings settings-paper appearance appearance-paper compact advanced palette palette-paper paper sas gif mentions mentions-paper shortcodes shortcodes-paper viewer viewer-paper media media-paper files files-paper links links-paper actions actions-paper emoji emoji-paper reply reply-paper edit edit-paper debug signin signin-paper signin-password signin-keyring signing-in; do
  "$app" --snap "snaps/$scene.png" --scene "$scene"
done
# Narrow windows: the thread takes the room's place, then the room list hides behind "Rooms".
for size in 700x500 480x400; do
  "$app" --snap "snaps/default-$size.png" --size "$size"
  for scene in room join join-paper new-room new-room-paper new-space new-space-paper new-dm new-dm-paper pins pins-paper profile profile-paper room-prefs room-prefs-paper members members-paper rooms gif mentions shortcodes shortcodes-paper viewer viewer-paper media media-paper files files-paper links links-paper feed feed-paper typing typing-paper reply edit; do
    "$app" --snap "snaps/$scene-$size.png" --scene "$scene" --size "$size"
  done
done
