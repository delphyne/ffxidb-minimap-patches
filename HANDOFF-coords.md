# Handoff: coordinate overlay

Status as of the last session. This is the live spec for the `//ffxidb coords`
feature — read it top to bottom to resume. The feature is being built in testable
slices because it is a hand-assembled HUD against a binary that can only be
validated by running it in-game.

## Where we are

**Slice 1 is built and statically verified, but not yet tested in-game.** It is
part of the combined patch (same `out/FFXIDB_square.dll` that carries square
mode). Build it with [docs/patching.md](docs/patching.md).

Slice 1 = the plumbing:

- A `Coords` boolean setting and a `//ffxidb coords` (alias `co`) toggle, default
  **off**.
- A retained text element `__FFXIDB_COORDS__` created via the plugin's own text
  manager, white Consolas, placed centered just below the minimap frame.
- Each frame it formats `(x, y) F-7` from the player's map position and a
  best-guess grid, and updates the element.

Deliberately **not** in slice 1: the grey translucent background box, the
appearance/offset settings (`Font`, `FontSize`, `TextColor`, `BackgroundColor`,
`CoordX`, `CoordY`), and a calibrated grid. Those are slices 2–4 below.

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

## Calibration (once text shows)

The two numbers and the F-7 cell are **first guesses** and will be wrong. They
come from the player map coordinates the plugin already stores at `this+0xa8`
(X) and `this+0xac` (Y), truncated to int, with the grid computed as
`col = x / CO_CELL`, `row = y / CO_CELL + 1`, `CO_CELL = 50`.

To derive the real formula, stand somewhere and record four things:

| source | value |
|---|---|
| what the overlay shows | `(ox, oy)` and its letter-number |
| the game's own coordinate readout (e.g. a coords addon or the map) | |
| the F7-map grid cell you're actually in | e.g. `F-7` |
| repeat at a second, distant spot | |

Two points let us solve the linear relation between `this+0xa8/0xac` and the real
coordinates, and between those and the grid. Then:

- Adjust the coordinate scale (if `ox`/`oy` are a constant factor off, scale the
  `cvttss2si` inputs in `co_render` — or divide before formatting).
- Set `CO_CELL` (and any grid origin offset) in `patch/cave.asm` so the
  letter/number match the F7 map.
- Rebuild and re-test.

If `this+0xa8/0xac` turn out not to be the right source (e.g. they lag or are in
screen space), the fallback is to read the player's world position directly from
the entity and run it through the plugin's own transform `FUN_10022620`
(`+0x230` MobArray → player entity → map coords); see
[docs/plugin-internals.md](docs/plugin-internals.md).

## Remaining slices

**Slice 2 — grey translucent background box.** Draw a colored quad behind the
text with the device at `this+0xd8`: `SetTexture(0,0)`, `SetFVF(0x44)`,
`DrawPrimitiveUP(5, 2, &verts, 0x14)` with 4 `{x,y,z=0,rhw=1,color}` vertices
(the range-ring draw `1006ddb0` is the template). Size the box from the text:
Consolas is monospace, so `width ≈ strlen * fontSize * 0.5`, `height ≈ fontSize *
1.4`. Draw it in `co_render` (which is hooked at the end of `RenderImpl`, so the
minimap's alpha-blend state is still set and the box composites under the
engine-drawn text). Color from `BackgroundColor` (slice 3).

**Slice 3 — appearance settings.** Read in `cave_apply` and apply:

- `FontSize` (int, via `FUN_10025f90`) → `SetSize` float + the width estimate.
- `TextColor`, `BackgroundColor` (`#AARRGGBB`, via the node-string→`ParseColor`
  sequence — copy the stock `ColorPC` read byte-for-byte to be safe) → the
  `SetColor` call and the box color.
- `Font` (string) → `SetFont(element, 2, &str)`. Highest-risk: the font arg is a
  string-object pointer; the default already uses the engine's `Consolas` static
  (`0x100c5b60`). Build an SSO `std::string` for a custom name, or defer.

**Slice 4 — offsets + polish.** `CoordX` / `CoordY` (int, `-1` = auto): in
`co_position`, use the computed center/below-frame value when `-1`, else the
literal. Finalize the grid calibration.

## Code map

All overlay code is in `patch/cave.asm`:

| label | role | hook |
|---|---|---|
| `co_create` | create + configure the element | called from `cave_loadtex` |
| `co_render` | per-frame: compute, format, update element | hooked at `RenderImpl` `0x10071667` |
| `co_build` | assemble the `(x, y) L-N` string | — |
| `co_itoa` | signed int → ASCII | — |
| `co_position` | compute centered-below-frame x/y | — |
| `cave_apply` | reads `Coords` (extend for slices 3–4) | `ApplySettings` `0x10072479` |
| `cave_command` | `coords`/`co` toggle + save | dispatcher `0x10070a54` |

Globals live in `cave.asm`'s data section: `g_co_on`, `g_co_label`, `g_co_size`,
`g_co_buf`, `co_name`, `co_key`, `CO_CELL`, and the `co_*` float constants. Add
`g_co_*` globals there for the slice-3 settings rather than growing the object.

The text-element method table and the device method table are in
[docs/plugin-internals.md](docs/plugin-internals.md). The calling convention is:
push args, push the element/device last, `call [vtable + idx]`, stdcall (no
cleanup).
