#!/usr/bin/env bash
# Build both DLLs and install them into the Windower plugins directory.
#
#   tools/install.sh            build + install what changed
#   tools/install.sh --no-build install the last build as it is
#
# Steps: the square art (only when out/ lacks it), the feature DLL
# (cargo zigbuild), the patched plugin (patch_ffxidb.py against the stock
# copy kept as plugins/FFXIDB.dll.orig), then each DLL whose bytes differ
# from the installed one is copied to a temporary name in plugins/ and
# mv'd over the old file: a new inode, so it is safe while the game has
# the old one mapped. Afterwards `//reload ffxidb` in game picks it up.
# PLUGINS_DIR overrides the Lumoria flatpak default.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
PLUGINS="${PLUGINS_DIR:-$HOME/.var/app/net.windower.Lumoria/data/prefixes/prefix-1/pfx/drive_c/Windower4/plugins}"
ORIG="$PLUGINS/FFXIDB.dll.orig"
RS_BUILT="$HERE/rust/target/i686-pc-windows-gnu/release/ffxidb_rs.dll"
DLL_BUILT="$HERE/out/FFXIDB.dll"

# the toolchain lives in brew's keg-only rustup and ~/.cargo/bin
[ -r /etc/profile.d/brew.sh ] && . /etc/profile.d/brew.sh
export PATH="/home/linuxbrew/.linuxbrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

[ -d "$PLUGINS" ] || { echo "no plugins directory at $PLUGINS (set PLUGINS_DIR)"; exit 1; }
[ -f "$ORIG" ] || { echo "no stock copy at $ORIG (cp the stock FFXIDB.dll there first)"; exit 1; }

if [ "${1:-}" != "--no-build" ]; then
    mkdir -p "$HERE/out"
    if [ ! -f "$HERE/out/square_frame.png" ]; then
        if [ ! -f "$HERE/out/round_frame_101.png" ]; then
            python3 -I "$HERE/tools/analysis/extract_resources.py" "$ORIG" "$HERE/out/res"
            cp "$HERE/out/res/res_101.png" "$HERE/out/round_frame_101.png"
        fi
        python3 -I "$HERE/patch/make_square_art.py" "$HERE/out/round_frame_101.png" "$HERE/out"
    fi
    # the stamp `//ffxidb version` prints (build.rs reads it)
    FFXIDB_RS_STAMP="$(date -u +'%Y-%m-%d %H:%M UTC') $(git -C "$HERE" describe --always --dirty 2>/dev/null || echo no-git)"
    export FFXIDB_RS_STAMP
    (cd "$HERE/rust" && cargo zigbuild --release --target i686-pc-windows-gnu)
    python3 -I "$HERE/patch/patch_ffxidb.py" "$ORIG" "$DLL_BUILT"
fi

install_dll() {
    local src="$1" dst="$2"
    if [ -f "$dst" ] && cmp -s "$src" "$dst"; then
        echo "unchanged: $(basename "$dst")"
        return
    fi
    cp "$src" "$dst.new"
    mv "$dst.new" "$dst"
    echo "installed: $(basename "$dst")"
}
echo "build stamp: ${FFXIDB_RS_STAMP:-(not built this run)}"
install_dll "$DLL_BUILT" "$PLUGINS/FFXIDB.dll"
install_dll "$RS_BUILT" "$PLUGINS/ffxidb_rs.dll"
if pgrep -f pol.exe >/dev/null 2>&1; then
    echo "the game is running: //reload ffxidb to load the new build"
fi
