#!/usr/bin/env bash
# Build tools/smoke/smoke.c with the mingw cross compiler and run it with the
# built ffxidb_rs.dll under Wine. Defaults to the Lumoria flatpak's wine and
# its game prefix; override with WINE_CMD (a command taking a .exe path) and
# STAGE_DIR (a directory the Wine process can see).
#
#   tools/smoke_test.sh [path/to/ffxidb_rs.dll]
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
DLL="${1:-$HERE/rust/target/i686-pc-windows-gnu/release/ffxidb_rs.dll}"
PREFIX="${WINEPREFIX_DIR:-$HOME/.var/app/net.windower.Lumoria/data/prefixes/prefix-1/pfx}"
STAGE="${STAGE_DIR:-$PREFIX/drive_c/ffxidb_smoke}"
CC="${CC_WIN32:-i686-w64-mingw32-gcc}"
[ -f "$DLL" ] || { echo "no DLL at $DLL (build it first)"; exit 1; }
mkdir -p "$STAGE"
"$CC" -O1 -Wall -o "$STAGE/smoke.exe" "$HERE/tools/smoke/smoke.c"
cp "$DLL" "$STAGE/ffxidb_rs.dll"
if [ -n "${WINE_CMD:-}" ]; then
    $WINE_CMD "$STAGE/smoke.exe"
else
    flatpak run --command=wine --env=WINEPREFIX="$PREFIX" --env=WINEDEBUG=-all \
        net.windower.Lumoria 'C:\ffxidb_smoke\smoke.exe'
fi
