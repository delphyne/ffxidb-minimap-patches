# Handoff: coordinate overlay

Status as of the last session. This is the live spec for the `//ffxidb coords`
feature — read it top to bottom to resume. The feature is being built in testable
slices because it is a hand-assembled HUD against a binary that can only be
validated by running it in-game.

## Where we are

**Slice 1 is built and statically verified, but not yet tested in-game.** It is
part of the combined patch (same `out/FFXIDB.dll` that carries square
mode). Build it with [docs/patching.md](docs/patching.md).

**2026-10-21: the first in-game attempt crashed at load, and the cause was not
the overlay code.** A Wine backtrace showed FFXIDB.dll loaded at `0x07670000`
instead of `0x10000000` (polhook owns that address), and the cave had no
relocation entries, so every absolute address in it was wrong. The patcher now
emits relocations for the cave (see "Relocation" in patching.md). A second
crash at the same spot then showed the cave passing the plugin object to the
settings lookup; stock passes `*(this+0x230)+0xb8` (fixed in all four sites in
`cave.asm`, see plugin-internals.md "Settings"). This also
means square mode had never really run either. The third run (no crash) showed
square mode as a solid white box and no overlay: the load hook sat on the
conditional `+0x239` store, which never ran, so neither the square sprites nor
the overlay element were ever created. The hook now sits on the unconditional
`+0x238` store at `0x10073ced`, and the square-flag reset in `cave_loadtex` is
first-load only (it runs on every zone load now). The fourth run crashed inside
Hook.dll from `co_create`: the `push EL_CONSOLAS` carried the unrelocated stock
address `0x100c5b60`. Stock addresses in `cave.asm` are now written
`STOCK(offset)` and the patcher relocates them too. The fifth run worked:
square mode renders and the overlay appears, but at the screen origin showing
`(0, 0) A-1`. Cause: vtbl `0x34` is GetSize(el, &w, &h), not SetPosition; the
real setter is vtbl `0x28` SetPosition(el, x, y) with floats by value (see
plugin-internals.md "Text element API"). `co_render` now measures the text with
GetSize and centres it with `0x28`. The square frame art also lost the ring arms
beside the "N" tab. The rebuilt DLL is installed
in the CrossOver bottle's `plugins/` but **has not been launched yet**; the test
below is still the next step, and it should start with `//ffxidb square`
(independent of the overlay) before `//ffxidb coords`.

Slice 1 = the plumbing:

- A `Coords` boolean setting and a `//ffxidb coords` (alias `co`) toggle, default
  **off**.
- A retained text element `__FFXIDB_COORDS__` created via the plugin's own text
  manager, white Consolas, placed centered just below the minimap frame.
- Each frame it formats `(x, y) F-7` from the player's map position and a
  best-guess grid, and updates the element.

Deliberately **not** in slice 1: the grey translucent background box, the
appearance/offset settings (`Font`, `FontSize`, `TextColor`, `BackgroundColor`,
`X`, `Y`), and a calibrated grid. Those are slices 2–4 below; the settings were
then restructured into a nested `<Coords>` block with a full command surface
(see **Config surface** below).

## THE NEXT STEP IS A TEST (do this first)

Install the built DLL (see patching.md) and in the Windower console type
`//ffxidb coords`. Report which happens:

1. **White text appears below the minimap** (wrong numbers are expected) →
   proceed to **Calibration** and then slices 2–4.
2. **Nothing appears** → the element isn't being created, isn't visible, or is
   positioned off-screen. Debug targets: `co_create` (does the manager path at
   `this+0x230` return a live element?), `co_render`'s visible/position calls,
   and the placement math in `co_position` (the Y may be far below the screen).
3. **Crash on load, or on enabling** → a calling-convention / vtable-index guess
   is wrong. Note whether it crashes at load (then suspect `co_create`, which
   runs every map load) or only when enabled (then suspect `co_render`'s element
   calls). Bisect by commenting the element calls in `co_render` and rebuilding.

Everything in slice 1 was verified by disassembly (7/7 hooks resolve, the
element-method calling convention matches the stock map-label code), but none of
it has executed.

## Calibration (done 2026-10-21)

The numbers are the player's map-space coordinates from the plugin's own entity
transform `FUN_10022620` (`scale*world/5 - offset`, pixels on the 512 px zone
map image), obtained exactly as the stock dot placement does it. They are
identical to what Windower's `windower.ffxi.get_map_data()` returns.

The grid was calibrated by sweeping x and y through Windower's own
`get_map_data` / `get_position` (the latter is the `<pos>` string) with a
throwaway Windower addon in Lower Jeuno (2,800 samples, zero mismatches):

```
letter = 'A' + trunc((px - 16) / 32)
number =       trunc((py - 16) / 32) + 1
```

i.e. 32 px cells whose origin sits 16 px in from the image edge, truncated
toward zero (the client happily produces `@`, `?` and `0`, `-1` outside the
map; the cave clamps the letter to A..Z). `CO_CELL = 32`, `CO_ORIGIN = 16` in
`patch/cave.asm`; the integer form `trunc((trunc(px) - 16) / 32)` is exact.

To re-check in another zone: a small addon that sweeps x and y through
`windower.ffxi.get_map_data(x,y,z)` and `windower.ffxi.get_position(x,y,z)`
and logs both is enough; compare the log against the formula.

If raw world coordinates are wanted instead of map pixels for the two numbers,
the entity pointer is already in hand in `co_render` (`eax` before the
`FUN_map_coords` call); the transform reads `entity+4` and `entity+0xc` as the
two horizontal world coordinates.

## Remaining slices

**Slice 2 — grey translucent background box: DONE (2026-10-21).** First
attempt drew a `TRIANGLESTRIP` quad from `co_render` with the device at
`this+0xd8` (copy of the range-ring draw `1006ddb0`). It rendered, but ON TOP
of the text: the engine draws its text objects before plugin `OnRender`, so no
quad drawn from `RenderImpl` can sit under them. Replaced by the text object's
own background, which the Lua `texts` library exposes as `bg_color` /
`bg_visible` / `bg_border`: `co_create` now calls element vtbl `0x38`
SetBgColor(a,r,g,b), `0x50` SetBgBorderSize(float), `0x3c` SetBgVisible(1).
The slots were recovered from `LuaCore.dll`'s `windower.text` bindings (full
table in `docs/plugin-internals.md`). Colour lives in `g_co_bg` (`0xA0202020`
ARGB) and the border in `co_pad` (4.0) until slice 3 wires `BackgroundColor`.

**Slice 3 — appearance settings: DONE (2026-10-21, awaiting in-game check).**
`co_read_style` (called from `cave_apply`, so it runs at load and on every
settings re-apply) reads four keys from the settings tree with the stock
lookup (`co_node` builds the SSO key string, `co_node_str` picks the value
string at node+0x20 / node+0x50 exactly as the stock getters do):

| key | type | default | applied via |
|---|---|---|---|
| `FontSize` | int (`FUN_10025f90`), clamped 1..72 | 12 | `0x10` SetFontSize(float) |
| `TextColor` | `#AARRGGBB` or `#RRGGBB` (own parser `co_parse_color`; bad value → default) | `#FFFFFFFF` | `0x18` SetColor |
| `BackgroundColor` | same | `#A0202020` | `0x38` SetBgColor |
| `Font` | string, 1..63 printable-ASCII chars, copied to `g_co_font` (anything else keeps Consolas) | Consolas | `0x08` SetFont(2, list) |

SetFont's signature turned out to be `SetFont(element, count, const char**)`:
the stock label passes 2 and the engine static `{"Consolas","Arial",0,0}` at
`100c5b60`; LuaCore's `set_font` binding pushes `nargs-1` and an array of the
Lua strings. The overlay owns `g_co_fontlist = {Consolas, Arial, 0, 0}` and
swaps entry 0 for `g_co_font` when `Font` is set, keeping Arial as fallback.
`co_style` pushes everything (plus the 4 px `co_pad` border and bg visible) to
the element; it is called from `co_create` and from `co_read_style` when the
element already exists. The per-frame SetColor(white) in `co_render` is gone.
Missing keys read as empty → defaults, so nothing needs to be in the XML.

**Unload fix (2026-10-21).** `//unload ffxidb` left the overlay text on
screen: the stock `OnUnload` (`1006a470`) deletes only `__FFXIDB_MAP_LABEL__`
through the text collection's `0x10` Delete(name). `cave_unload` (hook at
`1006a476`, call5 over the 9-byte `mov word [ecx+0x380],0`) deletes
`__FFXIDB_COORDS__` the same way, clears `g_co_label` and `g_lt_init`, then
replays the displaced store and restores `eax = [this+0x378]` for the stock
code. The hook was placed there rather than on the `push "__FFXIDB_MAP_LABEL__"`
because that push's imm32 carries a stock base relocation; overwriting it with
a rel32 would get "relocated" by the loader.

**Slice 4 — offsets (DONE 2026-10-21, awaiting in-game check).** `CoordX` /
`CoordY` are the screen-pixel position of the text's top-left. `co_read_style`
reads them through `co_node_str` + `co_parse_int` (own parser: empty, leading
`-`, non-digit or > 16383 → `-1`) into `g_co_cx` / `g_co_cy`. The stock int
getter was avoided on purpose: it returns 0 for an absent key, and 0 is a
legal screen coordinate. `co_position` takes each axis independently: `>= 0`
→ `cvtsi2ss` of the literal, `-1` → the automatic value (centered under the
frame). Changes apply on the next `ApplySettings` (`//ffxidb` reload or
settings save) and take effect on the next frame. Grid calibration is final.

## Config surface (restructured 2026-10-21, awaiting in-game check)

Everything lives under one `<Coords>` block in `settings/FFXIDB.xml`
(JSON view: `{Coords:{Enabled,Font,FontSize,TextColor,BackgroundColor,X,Y}}`):

| key | type | default | notes |
|---|---|---|---|
| `Enabled` | bool (`true/false`, `on/off`, `1/0`) | `false` | master switch (was the flat `Coords` key; a flat `<Coords>true</Coords>` is still read as Enabled) |
| `Font` | 1..63 printable ASCII | `Consolas` | empty = Consolas; Arial stays the engine fallback entry |
| `FontSize` | int 1..72 | `12` | |
| `TextColor` | `#AARRGGBB` / `#RRGGBB` (`#` optional) | `#FFFFFFFF` | |
| `BackgroundColor` | same | `#A0202020` | |
| `X` | int ≥ 0, or `-1`/`auto` | `-1` | screen px of the text's left edge; auto = centred under the map |
| `Y` | int ≥ 0, or `-1`/`auto` | `-1` | screen px of the top edge; auto = just under the frame |

Commands (`coords` or `co`; setting names are case-insensitive, values after
the setting are joined with spaces so `font Segoe UI` works):

```
//ffxidb coords                    show every setting
//ffxidb coords <setting>          show one
//ffxidb coords <setting> <value>  set, apply to the element, save the file
```

Bad values print `FFXIDB: invalid value …`; unknown settings print the list.
`//ffxidb square` / `sq` is unchanged. The stock `//ffxidb` help text now ends
with `sq|square` and `co|coords` lines.

**Why it is built the way it is.** The stock settings tree is flat and its
loader drops elements without a text child, and both stock writers rebuild the
file from the tree, so a nested block needs its own read and write paths
(details in `docs/plugin-internals.md` → Settings):

- `co_load_hook` (jmp at the section loader `0x1003b3eb`) consumes `Coords`
  elements straight into the `g_co_*` globals via `co_load_block` →
  `co_find_key` / `co_set_idx` (the same table-driven setters the command
  uses). Invalid file values are ignored, leaving the default.
- `cave_save` (call at `0x100239e2` in the full rewrite `FUN_100238d0`)
  appends `<Coords>` to `<global>` with the plugin's TinyXML (`co_save_block`,
  `co_xml_add_text`, `co_xml_elem_kill`). The command path saves by calling
  `FUN_100238d0` itself (what `//ffxidb save` does), so a set always goes to
  the global section.
- Output goes through the plugin's console service (`co_print`, `core+8` slot
  `0xc`); `co_show_line` formats `  Name: value` (`X`/`Y` add ` (auto)`).
- `cave_apply` no longer reads overlay keys from the tree; it only pushes the
  current globals with `co_style`.
- Help: `co_help` in the cave is the stock text plus two lines; the patcher's
  `HELP_SITES` repoints the two fixed-length copies and rewrites their length
  constants (length kept ≡ 3 mod 4 by `times` padding).

Things to check in game: `//ffxidb coords` prints 8 lines; `//ffxidb coords
enabled on` shows the overlay and the file gains the nested block (old flat
keys stay in the file until removed by hand — harmless); `//ffxidb coords font
NoSuchFont` falls back; `//ffxidb coords x 100` moves the text and `x auto`
restores it; `//ffxidb` shows the two new help lines; `//unload`/`//load`
re-reads the block.

## Code map

All overlay code is in `patch/cave.asm`:

| label | role | hook |
|---|---|---|
| `co_create` | create + configure the element | called from `cave_loadtex` (hook `0x10073ced`, every map load) |
| `co_render` | per-frame: compute, format, update element | hooked at `RenderImpl` `0x10071667` |
| `co_style` | push font/size/colours/background to the element | from `co_create`, `cave_apply`, the set command |
| `cave_unload` | delete the overlay element on plugin unload | hooked at `OnUnload` `0x1006a476` |
| `co_load_hook`, `co_load_block` | read the `<Coords>` block from the settings file | jmp at section loader `0x1003b3eb` |
| `cave_save`, `co_save_block`, `co_xml_add_text`, `co_xml_elem_kill` | write the `<Coords>` block on every full save | call at `FUN_100238d0` `0x100239e2` |
| `co_find_key`, `co_set_idx`, `co_set_*`, `co_parse_bool/pos/int/color`, `co_ieq` | table-driven setting lookup and validation (`co_key_tab`) | shared by loader and command |
| `co_fmt_value`, `co_show_line`, `co_print`, `co_hex8`, `co_strcpy`, `co_join` | formatting and console output | command path |
| `co_build` | assemble the `(x, y) L-N` string | — |
| `co_itoa` | signed int → ASCII | — |
| `co_position` | centered-below-frame x/y from `g_co_w`, or the `X`/`Y` literal per axis | — |
| `cave_apply` | reads `Square`, re-applies the overlay style | `ApplySettings` `0x10072479` |
| `cave_command` | `square`/`sq` toggle; `coords`/`co` show/set | dispatcher `0x10070a54` |
| `co_help` | help text (stock + 2 lines) | pointer/length patches at `0x1006a3e6..` and `0x10070195..` |

Globals live in `cave.asm`'s data section: `g_co_on`, `g_co_label`, `g_co_size`
/ `g_co_sizei`, `g_co_fg`, `g_co_bg`, `g_co_cx`, `g_co_cy`, `g_co_fontlist` /
`g_co_font`, the `co_key_tab` setting table, and the text buffers `g_co_out`,
`g_co_val`, `g_co_join`.

The text-element method table and the device method table are in
[docs/plugin-internals.md](docs/plugin-internals.md). The calling convention is:
push args, push the element/device last, `call [vtable + idx]`, stdcall (no
cleanup).
