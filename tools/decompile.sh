#!/usr/bin/env bash
#
# Decompile a Windower binary with Ghidra headless and dump readable C + a
# function/symbol index + a whole-program export. Produces the files the rest of
# this project's analysis relies on. Nothing here redistributes a binary: you
# point it at your own copy from your Windower install.
#
# usage:
#   tools/decompile.sh <binary> <out_dir> [names.tsv]
# examples:
#   tools/decompile.sh ~/pol/plugins/FFXIDB.dll out/ffxidb tools/ghidra/ffxidb_names.tsv
#   tools/decompile.sh ~/pol/Hook.dll          out/hook   tools/ghidra/hook_names.tsv
#
# Requires: GHIDRA_HOME pointing at a Ghidra install whose decompiler native
# binary exists for your platform (see docs/toolchain.md — on Apple Silicon you
# build it once). JAVA_HOME pointing at a JDK 21.
set -euo pipefail

BIN="${1:?binary path}"
OUT="${2:?output dir}"
NAMES="${3:-}"
HERE="$(cd "$(dirname "$0")" && pwd)"
: "${GHIDRA_HOME:?set GHIDRA_HOME to your Ghidra install}"

PROJ="$(mktemp -d)"
mkdir -p "$OUT"
NAME="$(basename "$BIN")"

POST=(-postScript DumpDecompiled.java "$OUT")
if [ -n "$NAMES" ]; then
  POST=(-postScript ApplyNames.java "$NAMES" "${POST[@]}")
fi

"$GHIDRA_HOME/support/analyzeHeadless" "$PROJ" proj \
  -import "$BIN" -overwrite \
  -scriptPath "$HERE/ghidra" \
  -preScript PreAnalysis.java \
  "${POST[@]}" \
  -analysisTimeoutPerFile 3600

rm -rf "$PROJ"

BASE="${NAME%.*}"
echo "annotating inlined strings..."
python3 -I "$HERE/analysis/annotate.py" \
  "$OUT/${BASE}_decompiled.c" "$OUT/${BASE}_decompiled.annotated.c"

echo "done -> $OUT/${BASE}_decompiled.annotated.c (+ _functions.tsv, _symbols.tsv, _export.c)"
