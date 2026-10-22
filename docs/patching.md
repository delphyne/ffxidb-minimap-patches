# Building and applying the patch

The patch adds, to FFXIDB.dll **v1.2.3.14**, two optional minimap features that
are **off by default** (a stock-looking minimap until you enable them):

1. **Square minimap mode** — `//ffxidb square` (alias `sq`). Complete.
2. **Coordinate overlay** — `//ffxidb coords` (alias `co`). Slice 1 only; needs
   in-game calibration. See [../HANDOFF-coords.md](../HANDOFF-coords.md).

It works by appending one new code section (`.sqmod`) to the DLL and redirecting
a handful of sites in `.text` into it. The object size and the stock resources
are untouched, and the version string stays `1.2.3.14` so Windower's updater
leaves the file alone.

## Prerequisites

- `nasm` and `python3` (see [toolchain.md](toolchain.md)).
- Your own `FFXIDB.dll` v1.2.3.14 (md5 `9f2b05108d6ceed113fae1f1f2755498`). The
  patcher refuses any other input.

## Steps

From the repo root. Use a scratch `out/` directory (gitignored):

```sh
mkdir -p out

# 1. Pull the round frame out of your DLL and name it for the art generator.
python3 -I tools/analysis/extract_resources.py /path/to/FFXIDB.dll out/res
cp out/res/res_101.png out/round_frame_101.png

# 2. Generate the square frame + mask artwork from it.
python3 -I patch/make_square_art.py out/round_frame_101.png out

# 3. Build the patched DLL.
python3 -I patch/patch_ffxidb.py /path/to/FFXIDB.dll \
    out/square_frame.png out/square_mask.png out/FFXIDB.dll
```

A successful run prints `verify: 11/11 hooks reach their cave labels; 10 help
sites patched; .sqmod present; N cave relocations`. The patcher assembles `patch/cave.asm` with NASM at the new section's
load address, wires every hook against the assembled symbol map, and checks each
edit against the exact original bytes it replaces before writing anything.

## Install

Close FFXI and Windower, then (keeping a backup the first time):

```sh
cp /path/to/FFXIDB.dll /path/to/FFXIDB.dll.orig
cp out/FFXIDB.dll /path/to/plugins/FFXIDB.dll
```

Launch, and enable features from the Windower console:

- `//ffxidb square` (or `sq`) — toggle the square minimap.
- `//ffxidb coords` (or `co`) — show every overlay setting;
  `//ffxidb coords <setting>` shows one, `//ffxidb coords <setting> <value>`
  sets it, applies it and saves. Settings: `enabled`, `font`, `fontsize`,
  `textcolor`, `backgroundcolor`, `x`, `y`, `valign`, `halign`, `hideonmap`, `followonmap`, `mapx`, `mapy`, `mapw`, `maph`. The stock `//ffxidb` help now
  lists both commands.
- `//ffxidb coords mapcal [<L-N>|reset]` — with the game's full-screen map
  open, calibrates where the map image sits on screen so the pointer
  overlay can report the map pixel and grid cell under the mouse. Run it
  twice with the pointer on the top-left corners of two grid cells that are
  far apart (e.g. `mapcal B-2`, then `mapcal O-15`); with no cell name the
  pointer is taken to be on your own marker. The result is saved as
  `MapX`/`MapY`/`MapW`/`MapH`.

Revert: `cp /path/to/FFXIDB.dll.orig /path/to/plugins/FFXIDB.dll`.

## Updater

Windower 4 replaces a plugin only when the installed file's version differs from
the manifest. The patch keeps the version at `1.2.3.14`, so the file is left
alone. Windower 4 has no plugin-override folder, so this version-pinning is the
mechanism. If an official FFXIDB update bumps the version, the updater will
replace the patched file; re-run the patcher against the new DLL (the hook
addresses in `patch/patch_ffxidb.py` would need updating for a new version —
re-decompile and re-locate them).

## How it hangs together

`patch/patch_ffxidb.py` holds a `HOOKS` table: for each site, the exact original
bytes, whether it is a `call`/`jmp`, and the cave label it branches to. The cave
(`patch/cave.asm`, NASM) defines those labels. To change behavior you edit
`cave.asm` and, if you add a hook, add a row to `HOOKS`. The patcher re-resolves
all addresses from the freshly assembled symbol map each run, so you never
hand-compute an offset. See the hook table and function map in
[plugin-internals.md](plugin-internals.md).

## Relocation

The DLL is never loaded at its preferred base `0x10000000`: `polhook.dll` and
every plugin in `plugins/` prefer that same address, so FFXIDB is relocated on
every launch (a Wine backtrace showed it at `0x07670000`). The stock code is fine
because the loader applies its `.reloc` table, but the cave would not be, so the
patcher assembles `cave.asm` three times (at the real address, with the cave
address shifted, and with the stock image base `IMAGE_BASE` shifted), classifies
every dword by how it reacted (absolute cave address, absolute stock address, or
a rel32 into stock code), and writes a new relocation table (the stock table plus blocks for `.sqmod`) at
the end of `.sqmod`, repointing the PE base-relocation directory to it. `verify`
checks the table carries the stock entries unchanged plus exactly the cave's
references. Stock addresses in `cave.asm` must be written `STOCK(offset)` so the
second probe can see them: a bare `0x10xxxxxx` used as data (a `push` of an
engine object, say) would get no relocation and point into whatever DLL owns
`0x10000000` at run time (that bug was found the hard way with the Consolas
font object). If you add position-dependent tricks that are not plain 32-bit
absolute operands, the patcher refuses with "position-dependent bytes".
