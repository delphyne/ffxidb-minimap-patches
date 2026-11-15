# Building and applying the patch

The patch adds, to FFXIDB.dll (the build Windower installs; 1.2.3.17 as of
2026-11-11), optional minimap features that are **off by default** (a
stock-looking minimap until you enable them):

1. **Square minimap mode** — `//ffxidb square` (alias `sq`).
2. **Coordinate overlay** — `//ffxidb coords` (alias `co`), with the game-map
   hide/follow modes. See [../HANDOFF-coords.md](../HANDOFF-coords.md).

It is two files that go side by side in `plugins/`:

- **`FFXIDB.dll`** — the stock DLL with one new code section (`.sqmod`)
  appended and a handful of sites in `.text` redirected into it. The section
  is only a shim: it loads the second file and forwards every hook to it.
- **`ffxidb_rs.dll`** — the features, built from `rust/` for 32-bit Windows.

The split and the reasons for it are in [architecture.md](architecture.md).
The object size and the stock resources are untouched, and the version string
stays the input's so Windower's updater leaves the file alone.

## Prerequisites

- `nasm`, `python3`, the Rust toolchain with the `i686-pc-windows-gnu`
  target, `zig` and `cargo-zigbuild` (see [toolchain.md](toolchain.md)).
- Your own `FFXIDB.dll`. Nothing in the patch is tied to one build: the
  patcher finds every site it edits by byte signature ([Signatures](#signatures))
  and refuses, naming the signature, when one does not match exactly once.
  Builds it has been applied to: 1.2.3.14 (md5 `9f2b05108d6ceed113fae1f1f2755498`)
  and 1.2.3.17 (md5 `06ac62fec291e6a4c3b6939731287363`, the current one).

## Steps

From the repo root. Use a scratch `out/` directory (gitignored):

```sh
mkdir -p out

# 1. Pull the round frame out of your DLL and name it for the art generator.
python3 -I tools/analysis/extract_resources.py /path/to/FFXIDB.dll out/res
cp out/res/res_101.png out/round_frame_101.png

# 2. Generate the square frame + mask artwork (and its measured insets).
python3 -I patch/make_square_art.py out/round_frame_101.png out

# 3. Build the feature DLL. build.rs embeds the art from FFXIDB_ART_DIR
#    (default: ../out relative to rust/).
(cd rust && cargo zigbuild --release --target i686-pc-windows-gnu)

# 4. Build the patched plugin.
python3 -I patch/patch_ffxidb.py /path/to/FFXIDB.dll out/FFXIDB.dll
```

A successful patcher run prints the input's md5 (and the build name when it
is a known one), every resolved site, and `verify: 16/16 hooks reach their
cave labels; 10 help sites patched; .sqmod present; N cave relocations`. The
patcher assembles `patch/cave.asm` (with `patch/rs_api.inc`) at the new
section's load address, with the stock addresses it found passed in as
defines, wires every hook against the assembled symbol map, and verifies
every edit before reporting.

### Tests

```sh
(cd rust && cargo test)                      # the feature logic, on the host
python3 -I patch/test_patch_ffxidb.py        # the patcher's relocation/help/signature logic
FFXIDB_DLL=/path/to/FFXIDB.dll python3 -I patch/test_patch_ffxidb.py   # + resolve against a real DLL
tools/smoke_test.sh                          # the built DLL in a 32-bit Wine process
```

The smoke test compiles `tools/smoke/smoke.c` with the mingw cross compiler,
stages it with the DLL under the Lumoria prefix's `C:\ffxidb_smoke\`, and runs
it with the flatpak's `wine`: it checks that the DLL loads with every import
resolvable, exports `ffxidb_rs_api` undecorated, rejects a wrong API version,
that `init` on an image that is not FFXIDB.dll disables the features instead
of crashing, and that a stdcall slot (`load_element`) walks a TinyXML tree.
Set `WINE_CMD` and `STAGE_DIR` to use another Wine.

## Install

`tools/install.sh` does the build steps above and the install below in one
go (it wants the stock DLL kept as `plugins/FFXIDB.dll.orig` and installs
only the DLLs whose bytes changed, each via a temporary name and `mv`, so it
is safe with the game running; `//reload ffxidb` then loads the new build).
`PLUGINS_DIR` overrides the Lumoria flatpak default. By hand: close FFXI and
Windower, then (keeping a backup the first time):

```sh
cp /path/to/plugins/FFXIDB.dll /path/to/plugins/FFXIDB.dll.orig
cp out/FFXIDB.dll /path/to/plugins/FFXIDB.dll
cp rust/target/i686-pc-windows-gnu/release/ffxidb_rs.dll /path/to/plugins/ffxidb_rs.dll
```

If the game is running, copy each file to a temporary name in `plugins/` and
`mv` it over the old one (a new inode), never overwrite a mapped file in place.

Launch, and enable features from the Windower console:

- `//ffxidb square` (or `sq`) — toggle the square minimap.
- `//ffxidb coords` (or `co`) — show every overlay setting;
  `//ffxidb coords <setting>` shows one, `//ffxidb coords <setting> <value>`
  sets it, applies it and saves. Settings: `enabled`, `font`, `fontsize`,
  `textcolor`, `backgroundcolor`, `x`, `y`, `valign`, `halign`, `hideonmap`,
  `followonmap`, `mapx`, `mapy`, `mapw`, `maph`. The stock `//ffxidb` help
  lists both commands.
- `//ffxidb track` (or `tr`) — show the wide-scan tracking marker settings;
  `//ffxidb track on|off` enables or disables it, `//ffxidb track <setting>
  <value>` sets `enabled`, `color` (`#AARRGGBB`) or `size` (arm half-length
  in minimap units, 2–64). `//ffxidb track debug` prints the resolved game
  addresses and the last frame's marker position.
- `//ffxidb coords mapcal [<L-N>|reset]` — with the game's full-screen map
  open, calibrates where the map image sits on screen so the pointer
  overlay can report the map pixel and grid cell under the mouse. Run it
  twice with the pointer on the top-left corners of two grid cells that are
  far apart (e.g. `mapcal B-2`, then `mapcal O-15`); with no cell name the
  pointer is taken to be on your own marker. The result is saved as
  `MapX`/`MapY`/`MapW`/`MapH`.

- `//ffxidb stock` — prints where the patch found the stock routines it
  calls in this plugin build (and Hook.dll's text-element routines), as
  RVAs. The first thing to run after a Windower update.
- `//ffxidb version` (`ver`) — prints the build stamp of the `ffxidb_rs.dll`
  the game is running: the UTC time and git revision `tools/install.sh`
  passed to the build (`FFXIDB_RS_STAMP`, read by `rust/build.rs`; a plain
  `cargo build` prints "unstamped build"). Compare it with what
  `install.sh` printed to be sure a reload picked the new DLL up.

If `ffxidb_rs.dll` is missing or was built for another API version, the
patched plugin behaves as stock and prints one line saying so when settings
are applied. If it loads but cannot find the stock routines in the plugin
build (a routine changed), every hook behaves as stock too and it prints
which signature failed, once.

Revert: `cp /path/to/FFXIDB.dll.orig /path/to/plugins/FFXIDB.dll` (and
delete `ffxidb_rs.dll`).

## Updater

Windower 4 replaces a plugin only when the installed file's version differs from
the manifest. The patch keeps the input's version string, so the file is left
alone. Windower 4 has no plugin-override folder, so this version-pinning is the
mechanism. When an official FFXIDB update bumps the version, the updater
replaces the patched file with the new stock one: copy it to
`plugins/FFXIDB.dll.orig` and run `tools/install.sh` again. A build that only
moved code patches unchanged, and `ffxidb_rs.dll` (not in any manifest, never
touched by the updater) finds its routines in it at load; 1.2.3.14 → 1.2.3.17
(2026-11-11) was such a build. A build that changed a hooked routine makes the
patcher refuse with the signature's name, or the Rust DLL report it in game:
re-decompile ([decompiling.md](decompiling.md)), find the routine again and
re-cut that one signature ([Signatures](#signatures)).

## How it hangs together

`patch/patch_ffxidb.py` holds a `HOOK_SITES` table: for each site, a byte
signature that starts with the instructions the hook displaces, how many
bytes are replaced, whether it is a `call`/`jmp`, and the cave label it
branches to. The cave (`patch/cave.asm`, NASM) defines those labels as stubs
that call one slot of the Rust DLL's table (`patch/rs_api.inc` ↔
`rust/src/api.rs`). To change behaviour you edit `rust/`; you touch
`cave.asm` and `HOOK_SITES` only for a new hook site. The patcher re-resolves
all addresses from the freshly assembled symbol map each run, so you never
hand-compute an offset. See the hook table and function map in
[plugin-internals.md](plugin-internals.md).

## Signatures

No address of the stock DLL is written down anywhere the build uses. The
patcher, at run time, and `ffxidb_rs.dll`, at load, find what they need in
the image by content, in the Windower style LuaCore and the stock plugin use
for the game client: a signature is hex pairs with `??` for a byte that is
not pinned, and it must match exactly once (`find_unique`); two matches are
as much a refusal as none.

The patcher (`patch_ffxidb.py`):

- `HOOK_SITES` — one signature per hook, starting with the displaced
  instructions; the site is the match. Only the dot-clip window's closing
  `call` and the settings loader's displaced `jz` are wildcarded inside the
  replaced bytes, because the cave recomputes them.
- `RETURNS` — where the cave resumes the stock code, as cave.asm names them
  (`R_*`): `('after', label)` is right after that hook's replaced bytes;
  `('branch', label, off, opcode)` decodes the rel32 branch at `hook + off`
  (the loader's `jz`, the `jb` before the hover branch); `('sig', at, sig)`
  is its own site (the dispatcher's success epilogue). The patcher passes
  each to NASM as `RVA_<name>`, and the import slots (`IMPORTS`, from the
  PE import directory) the same way.
- `VTABLE_HOOK` — the OnKey slot: `FfxiDB`'s vtable through its RTTI type
  descriptor (`.?AVFfxiDB@@` → complete object locator → vftable), slot
  `+0x78`, which must still hold the base class's `xor al,al; ret 0xc`.
- `HELP_MARKER` — the stock help text, by its first line; its two copies
  are the code references to the string, and the length constants around
  each (three of the length, one `mov ecx` of the rep count) are found by
  value.

The Rust DLL (`rust/src/offsets.rs` `stock` and `text`, `rust/src/stock.rs`,
`rust/src/hookdll.rs`): fourteen routine signatures over FFXIDB.dll's loaded
image, the two TinyXML vftables through RTTI, and three Hook.dll routines
(the element's `SetLocation`, checked where its vtable slot points, then
update and draw by unique match). `//ffxidb stock` prints the result.

To cut a signature: `tools/analysis/sigs.py <dll> <va> <nbytes>` disassembles
from `va` (an instruction boundary), wildcards every rel32 and every
immediate that is an image address, and reports how often the result
matches; lengthen the window until it matches once (40 bytes usually do; the
bool setter needed 96 and the TiXmlComment constructor 128, because MSVC
emits the same prologue for siblings). The 1.2.3.17 addresses the current
signatures were cut at are in each table's comments and in
[plugin-internals.md](plugin-internals.md).

## Relocation

The DLL is never loaded at its preferred base `0x10000000`: `polhook.dll` and
every plugin in `plugins/` prefer that same address, so FFXIDB is relocated on
every launch (a Wine backtrace showed it at `0x07670000`). The stock code is fine
because the loader applies its `.reloc` table, but the cave would not be, so the
patcher assembles `cave.asm` three times (at the real address, with the cave
address shifted, and with the stock image base `IMAGE_BASE` shifted), classifies
every dword by how it reacted (absolute cave address, absolute stock address, or
a rel32 into stock code), and writes a new relocation table (the stock table plus
blocks for `.sqmod`) at the end of `.sqmod`, repointing the PE base-relocation
directory to it. `verify` checks the table carries the stock entries unchanged
plus exactly the cave's references. Stock addresses in `cave.asm` must be written
`STOCK(offset)` so the second probe can see them: a bare `0x10xxxxxx` used as
data would get no relocation and point into whatever DLL owns `0x10000000` at
run time (that bug was found the hard way with the Consolas font object). If
you add position-dependent tricks that are not plain 32-bit absolute operands,
the patcher refuses with "position-dependent bytes". The Rust DLL needs none
of this: it is an ordinary relocatable PE and reaches the stock routines at
the addresses it resolved in the image the shim's `init` names.
