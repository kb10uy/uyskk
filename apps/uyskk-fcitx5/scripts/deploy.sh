#!/bin/sh
# Builds the debug addon and makes it known to Fcitx 5 for this user, as uyskk-dev.
# With --remove it is taken away again.
set -eu

root=$(cd "$(dirname "$0")/../../.." && pwd)
stage=$root/target/fcitx5-dev
data=${XDG_DATA_HOME:-$HOME/.local/share}/fcitx5

if [ "${1:-}" = --remove ]; then
    rm -f "$data/addon/uyskk-dev.conf" "$data/inputmethod/uyskk-dev.conf"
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

echo "Restart Fcitx with: fcitx5 -rd"
