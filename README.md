# FFXIDB minimap patches

Tooling and documentation for reverse-engineering and patching **FFXIDB**, the
closed-source minimap plugin for Windower 4 (Final Fantasy XI). It adds optional
in-game features to the plugin as a binary patch, since there is no source and
the DLL cannot be rebuilt.

Current features (both **off by default** — a patched plugin looks stock until
enabled):

- **Square minimap mode** — `//ffxidb square`. Complete.
- **Hide on the main map** — the minimap and overlay are skipped while the
  game's full-screen map is open (`//ffxidb coords hideonmap off` to keep
  them). Detected through the game's own menu list; see
  docs/plugin-internals.md "FFXiMain menus".
- **Coordinate overlay** — `//ffxidb coords enabled true`. Shows `(x, y) F-7`
  under the map. `//ffxidb coords` lists its settings (`enabled`, `font`,
  `fontsize`, `textcolor`, `backgroundcolor`, `x`, `y`, `valign`, `halign`, `hideonmap`), `//ffxidb coords
  <setting> <value>` sets one; they persist as a `<Coords>` block in
  `settings/FFXIDB.xml`. See [HANDOFF-coords.md](HANDOFF-coords.md).

## No binaries here

This repo contains **no game or plugin binaries and no decompiled output**. Those
are copyrighted and/or derivative, and the decompiled C is large and fully
regenerable. You supply your own `FFXIDB.dll` (and, to dig deeper, `Hook.dll` /
`Windower.exe`) from your own Windower 4 install, and the scripts here regenerate
everything from it.

## Layout

```
docs/
  toolchain.md        what to install (Ghidra, NASM, JDK, Python, ILSpy)
  decompiling.md      regenerate the readable C from your own binaries
  patching.md         build and apply the patch
  plugin-internals.md the reverse-engineered API: functions, offsets, vtables
tools/
  decompile.sh        drive Ghidra headless -> decompiled C + indexes
  ghidra/             Ghidra scripts + the recovered function-name maps
  analysis/           helpers: resource extractor, xref/string/vtable tools
patch/
  cave.asm            the injected code (NASM)
  patch_ffxidb.py     the PE patcher (assembles the cave, wires the hooks)
  make_square_art.py  generates the square frame/mask from the stock round frame
HANDOFF-coords.md     spec and build notes for the coordinate overlay
```

## Quickstart

1. Install the toolchain: [docs/toolchain.md](docs/toolchain.md).
2. To just build and use the patch: [docs/patching.md](docs/patching.md).
3. To change behavior or add features: regenerate the decompilation
   ([docs/decompiling.md](docs/decompiling.md)), read
   [docs/plugin-internals.md](docs/plugin-internals.md), edit `patch/cave.asm`.

## Target version

Everything targets FFXIDB.dll **v1.2.3.14** (md5
`9f2b05108d6ceed113fae1f1f2755498`). The hook addresses and the function-name
map are version-specific; a different plugin version needs them re-derived.

## Scope and intent

This is interoperability/modding work on a plugin for software you own, for
personal use. It redistributes none of the original binaries or their
decompiled form — only original tooling, documentation, and a byte-level patch
expressed as source.
