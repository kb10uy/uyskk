#!/bin/sh
# Builds the debug addon and makes it known to Fcitx 5 for this user, as uyskk-dev.
# With --remove it is taken away again.
set -eu

root=$(cd "$(dirname "$0")/../../.." && pwd)
stage=$root/target/fcitx5-dev
share=${XDG_DATA_HOME:-$HOME/.local/share}
data=$share/fcitx5
icons=$share/icons/hicolor
icon=$icons/scalable/apps/fcitx_uyskk-dev.svg

if [ "${1:-}" = --remove ]; then
    rm -f "$data/addon/uyskk-dev.conf" "$data/inputmethod/uyskk-dev.conf" "$icon"
    exit
fi

cargo build --manifest-path "$root/Cargo.toml" -p uyskk-fcitx5

# Fcitx may be running the library in place, so it is replaced and not overwritten.
mkdir -p "$stage" "$data/addon" "$data/inputmethod"
cp --remove-destination "${CARGO_TARGET_DIR:-$root/target}/debug/libuyskk_fcitx5.so" "$stage/"

for kind in addon inputmethod; do
    sed -e "s|@NAME@|uyskk-dev|" -e "s|@LABEL@|uySKK (dev)|" -e "s|@LIBRARY@|$stage/libuyskk_fcitx5|" \
        "$root/apps/uyskk-fcitx5/data/$kind.conf" >"$data/$kind/uyskk-dev.conf"
done

install -Dm644 "$root/assets/icon.svg" "$icon"
# Caches of the icon theme are out of date once the directory is newer.
touch "$icons"

echo "Restart Fcitx to load it: fcitx5 -rd"
echo "If KWin started Fcitx, as on Plasma Wayland, that does nothing. Log out and in again."
