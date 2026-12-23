#!/bin/sh
# Builds the addon and makes it known to Fcitx 5 for this user, as uyskk-dev, or as uyskk with --release.
# With --remove it is taken away again. The configuration and the personal dictionary stay.
set -eu

root=$(cd "$(dirname "$0")/../../.." && pwd)
profile=debug
remove=
for argument in "$@"; do
    case $argument in
    --release) profile=release ;;
    --remove) remove=1 ;;
    *)
        echo "usage: $0 [--release] [--remove]" >&2
        exit 2
        ;;
    esac
done

if [ $profile = release ]; then
    name=uyskk
    label=uySKK
    libraries=$HOME/.local/lib/fcitx5
else
    name=uyskk-dev
    label="uySKK (dev)"
    libraries=$root/target/fcitx5-dev
fi
share=${XDG_DATA_HOME:-$HOME/.local/share}
data=$share/fcitx5
icons=$share/icons/hicolor
icon=$icons/scalable/apps/fcitx_$name.svg
library=$libraries/libuyskk_fcitx5.so

if [ "$remove" ]; then
    rm -f "$data/addon/$name.conf" "$data/inputmethod/$name.conf" "$icon" "$library"
    exit
fi

set -- --manifest-path "$root/Cargo.toml" -p uyskk-fcitx5
[ $profile = debug ] || set -- "$@" --release
cargo build "$@"

# Fcitx may be running the library in place, so it is replaced and not overwritten.
mkdir -p "$libraries" "$data/addon" "$data/inputmethod"
cp --remove-destination "${CARGO_TARGET_DIR:-$root/target}/$profile/libuyskk_fcitx5.so" "$library"

for kind in addon inputmethod; do
    sed -e "s|@NAME@|$name|" -e "s|@LABEL@|$label|" -e "s|@LIBRARY@|${library%.so}|" \
        "$root/apps/uyskk-fcitx5/data/$kind.conf" >"$data/$kind/$name.conf"
done

install -Dm644 "$root/assets/icon.svg" "$icon"
# Caches of the icon theme are out of date once the directory is newer.
touch "$icons"

echo "Restart Fcitx to load it: fcitx5 -rd"
echo "If KWin started Fcitx, as on Plasma Wayland, that does nothing. Log out and in again."
