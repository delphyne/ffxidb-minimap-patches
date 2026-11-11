# Architecture: where the line is

The patch is three layers. Each has one job, and the rule for what goes
where is short enough to apply without thinking:

> **If it decides, parses, formats, measures, or remembers anything, it is
> Rust. If it has to run at a fixed address inside FFXIDB.dll with the stock
> code's registers and flags intact, it is assembly. If it edits bytes of
> the stock DLL on disk, it is the patcher.**

```
 build time                               run time (inside pol.exe)
 ─────────────────────────────            ──────────────────────────────────────────
 patch/patch_ffxidb.py  ─ writes ─▶  FFXIDB.dll (patched)
   HOOKS table                           .text: 13 hook sites branch into .sqmod
   NASM(cave.asm + rs_api.inc)           .sqmod: the shim (patch/cave.asm)
   relocations, help text                   │  rs_ensure: LoadLibraryW("<same dir>/ffxidb_rs.dll")
                                             │  stubs: save regs → call [table+slot] → replay
 rust/  (cargo zigbuild)  ─ builds ─▶  ffxidb_rs.dll                   displaced instructions
   api.rs      the slot table                exports ffxidb_rs_api(version) → ApiTable
   overlay.rs, command.rs, …  features       engine.rs: the plugin object, Hook.dll, FFXiMain
   engine.rs   raw-pointer glue                through raw pointers (offsets.rs)
```

## Layer 1: the patcher (`patch/patch_ffxidb.py`)

Python. Knows the exact stock bytes at every hook site, assembles the shim
with NASM at the new section's load address, writes base relocations for it,
repoints the help-text copies, and self-verifies. It knows nothing about
features. It changes when a hook site is added or moved, or when the stock
DLL version changes. Its own logic is unit-tested in
`patch/test_patch_ffxidb.py` (relocation classification, relocation table
encoding, help-length rule, hook table sanity).

## Layer 2: the shim (`patch/cave.asm`, ~440 lines)

Hand-written x86 that lives in the patched DLL's `.sqmod` section. It
contains exactly four kinds of thing, and nothing else should be added to it:

| what | why it cannot move |
|---|---|
| `rs_ensure` / `rs_load` | Something has to find and load `ffxidb_rs.dll`. It derives the path from FFXIDB.dll's own location (`STOCK(0)` is the relocated load address, i.e. the HMODULE), loads once, fetches the table through `ffxidb_rs_api(RS_API_VERSION)` and calls `init(base)`. A failure is remembered; every stub then falls through to stock behaviour and `cave_apply` prints one console line. |
| the hook stubs (`cave_apply`, `cave_command`, `cave_loadtex`, `tramp_mask`, `tramp_frame`, `co_render`, `cave_unload`, `co_load_hook`, `cave_save`, `cave_mapgate`, `cave_mouse`, `cave_pan`) | Each site has its own register and flag contract: `cave_apply` must leave the flags of a displaced `cmp`; `cave_mapgate` must return with ZF set or clear for the stock `jz`; the `tramp_*` stubs must leave a dword where a `push` would have, with `ecx`/`edx` untouched; `co_load_hook` and `cave_command` branch to one of two stock continuations. A stub pushes the arguments one slot needs, calls it, and replays the displaced instructions. |
| `cave_dotclip` | An in-window hook in the middle of an SSE computation with live `xmm` registers; a call out would clobber them. It only reads the square flag and picks a distance metric. |
| `co_help` | The stock help copy has its length baked into immediates the patcher rewrites, so the text must sit at an address known at patch time. Data, not logic. |

Register discipline: the slots are stdcall (`extern "system"`), so they
preserve `ebx`/`esi`/`edi`/`ebp` and clobber `eax`/`ecx`/`edx` and the
`xmm` registers. Every stub runs at a call boundary of the stock code, where
`xmm` registers are dead by ABI, or is wrapped in `pushad`/`popad`; stubs at
sites with live `ecx`/`edx` save them explicitly.

## Layer 3: the features (`rust/`)

A `cdylib` for `i686-pc-windows-gnu` with no dependencies. Two halves:

**Host-independent logic**, compiled and unit-tested on any machine with
`cargo test`:

| module | holds | tests pin down |
|---|---|---|
| `parse` | colours, ints, signed ints with the Shift-JIS dashes the chat input substitutes, bools, hex, grid cells | every accepted and rejected form |
| `settings` | the `<Coords>` values, names, order, set/format | defaults, round trips, every invalid value leaves state |
| `grid` | map px ↔ grid cell, `(x, y) L-N`, pointer → map px through the calibrated rect | the client's grid origin and truncation |
| `layout` | where the box goes: visible-frame insets, alignment signs, **UI-scale units** | the uiscale 2.5 regression (location 3481 → 8703), alignment conventions, pointer snapping |
| `mapcal` | the two-sample fit | recovers known rects, rejects close/reversed samples |
| `xml` | reading the `<Coords>` block from TinyXML nodes; writing it through a sink | fabricated trees incl. heap strings, the comment-value bug, save→load round trip |
| `msvc` | MSVC `std::string` / token vector layouts | SSO and heap strings, corrupt lengths |
| `menu` | FFXiMain guard bytes and the menu-list walk | guard relocation, dead nodes, closed state, cyclic lists |
| `hookdll` | Hook.dll base recovery and version guard | match / mismatch |
| `sig` | Windower-style byte signatures (`A1????????85C0`) over an image copy | wildcards, uniqueness, boundaries |
| `widescan` | FFXiMain's wide-scan tracking struct: signature -> addresses -> values | the real match bytes, the game's "active" rule |
| `marker` | the tracking plus: stock dot placement, pinning onto the middle of the frame line (circle/square; the overlay derives it from the frame quad, the art insets and the line's 5-of-248 thickness), triangles | scale/centre, pinning directions, no double-covered pixels |
| `poi` | FFXiMain's map points of interest: the loader signature -> addresses, entry layout, per-zone page fetch through a caller-supplied lookup, availability bits | the real match bytes, damaged matches, page parsing, fetch/retry/zone-change behaviour |
| `sprites` | the client's UI sprite parts: two signatures -> addresses, part/sprite/texture-list layouts, per-icon cache with per-frame texture refresh | the real match bytes, a fabricated group/part/texture list, dead nodes, cache behaviour |
| `icons` | the fallback glyphs: one per point kind, colours, dimming | every kind fits its box, outline first |
| `pad` | FFXiMain's gamepad state: the accessor signature -> the input object, the held mask, bit lists | agreeing/disagreeing matches, reading through the pointer |
| `full` | the full-screen map: the view fields that cover the screen at a zoom, fit zoom, drag-to-pan, wheel zoom about the pointer, the saved stock view | geometry, fit, enter/exit, drag deltas against the zoom, wheel notches |
| `overlay` | the per-frame logic, the marker and the map gate | every mode against a mock host |
| `command` | `//ffxidb square`, `//ffxidb coords …`, `//ffxidb track …`, `//ffxidb icons …`, `//ffxidb full …` | every subcommand against a mock host |
| `api` | the slot table | **matches `patch/rs_api.inc`** |

These never touch a raw pointer. Game memory is reached through two traits:
`mem::Mem` (read/write bytes at a 32-bit address; `FakeMem` in tests) and
`host::Host` (everything the features ask of the plugin object, the Windower
core and FFXiMain; `MockHost` in tests).

**Target-only glue**, compiled only for `windows`/`x86`:

| module | holds |
|---|---|
| `offsets` | every reverse-engineered number, restated from docs/plugin-internals.md |
| `engine` | `RealHost`: the plugin object's fields, stock FFXIDB routines resolved by signature at `init` (`stock`, thiscall), Hook.dll's element (stdcall vtable + its update/draw routines), the device wrapper (solid triangles), the chat service, the texture factory, TinyXML through the stock constructors, FFXiMain's image for the signature scan |
| `debug` | the reverse-engineering aids (`coords debug|mem|find|ptrs|dumpimg`) |
| `winapi` | hand-declared kernel32 imports |
| `exports` | `ffxidb_rs_api` and the slots; the state lock; `catch_unwind` at every boundary |

## The contract between the shim and the DLL

`patch/rs_api.inc` (asm) and `rust/src/api.rs` (Rust) describe the same
table. `cargo test` parses the `.inc` and fails if the order, offsets or
version differ. The rules:

- slots are stdcall, arguments are `u32`s, a slot never unwinds;
- adding a slot = append to `ApiTable`, append to `rs_api.inc`, bump
  `API_VERSION` in both;
- a version mismatch makes `ffxidb_rs_api` return null and the shim behaves
  as stock.

## Failure modes, by design

| failure | behaviour |
|---|---|
| `ffxidb_rs.dll` missing, or built for another API version | every hook falls through to stock; one console line from `ApplySettings` |
| a panic inside the DLL | caught at the slot boundary; all features switch off until `//load ffxidb`; one console line with the panic message |
| `//unload ffxidb` / `//load ffxidb` | `cave_unload` calls `unload(this)`, zeroes the API pointer and `FreeLibrary`s `ffxidb_rs.dll`, so the next load maps the file on disk afresh (a rebuilt Rust DLL needs no game restart). The Rust side must therefore leave nothing referenced from outside once `unload` returns: no threads, no callbacks handed to the game or Hook.dll, no open handles. The one pointer it does plant in the game (the XInput slot, `xhook.rs`, for the full map's sticks) is put back by `unload` before the `FreeLibrary`. |
| Hook.dll of another version | the element draws through the engine's own pass (visible only outside the map), as before |
| FFXiMain of another build | the map-window detection stays off (guard bytes), as before |
| square art not embedded at build time | square mode keeps the round frame and says so |

The stock save calls straight back into our `save_global` slot, so
`Host::save_settings` only *requests* a save and the export performs it
after the state lock is released; do not call the stock save from inside a
slot body.

## How to add a feature

1. Write the logic as a method on `Overlay` (or a new pure module) against
   `Host`/`Mem`. Write its tests against `MockHost`/`FakeMem` first.
2. If it needs something new from the game, add a `Host` method, implement
   it in `engine.rs` with the offsets added to `offsets.rs` (and the source
   of each number noted in docs/plugin-internals.md), and add it to
   `MockHost`.
3. If it needs a new hook site: add the row to `HOOKS` in the patcher, a
   stub to `cave.asm` that only moves registers, a slot to `ApiTable` and
   `rs_api.inc`, bump the version. Prefer reusing an existing slot
   (`render`, `command`, `map_loaded`) over adding one.
4. `cargo test`, `python3 -I patch/test_patch_ffxidb.py`, build, patch,
   `tools/smoke_test.sh`, then test in game.

## When this split stops being right

The shim depends on one FFXIDB version; the DLL depends on the stock
routines it calls back into (settings tree, TinyXML, sprite factory, map
transform) and on the documented slice of Hook.dll. If the next step is to
stop depending on FFXIDB.dll altogether, `engine.rs` is the inventory of
what a from-scratch plugin would have to provide itself, and everything
above `Host` carries over unchanged.
