# Handoff: coordinate overlay

Status as of the last session. This is the live spec for the `//ffxidb coords`
feature — read it top to bottom to resume. The feature is being built in testable
slices because it is a hand-assembled HUD against a binary that can only be
validated by running it in-game.

## Where we are

**2026-10-30, later: the full map on the sticks, built, not run.** Left
stick pans, right stick zooms (plugin-internals.md "Gamepad (panning and
zooming)"). The sticks come from an intercept of the game's XInput call
(`xhook.rs`: the `XInputGetState_` slot in the game's import table is
pointed at the plugin while the map is on, and the thumbs are zeroed in
what the game sees). To check in game: open the full map, the left stick
pans it and the character does not move, the right stick zooms it and the
camera does not turn; `full debug` shows a non-zero `xinput slot`,
`installed 1`, `capturing 1` while open, `seen 1` once the pad has been
polled, and the thumbs; `//unload ffxidb` with the map open does not
crash (the slot is restored first). If the slot resolves to 0 the loader
signature missed (a DirectInput pad or a changed client) and the sticks
fall back to the input object's bytes, whose axis order is a guess.

**2026-10-30, the full map verified in game (size, pan, zoom), then
closing it from the keyboard and a gamepad, built, not re-run.** Escape
(`<Full> CloseKey`, DirectInput code) closes it through a new `OnKey`
override: the patcher's first `ptr` hook rewrites the FfxiDB vtable slot
`+0x78` to `cave_key` → the `key` slot (API v3). The gamepad reads the
game's own logical-button mask (plugin-internals.md "Gamepad"); the
cancel bit is not known statically, so `full pad` prints the index of
each press and `full cancelbutton <index>` sets it. To check: Escape
closes the map and the game does not also react to it; `full pad` prints
a bit when a pad button is pressed; `full debug` shows `pad checked 1`
and a non-zero `stateptr`/`obj`.

**2026-10-29, second run of the full map, three fixes, not re-run:** the
map opened off-centre (the view was centred on the player; now on the map
image, `full center`/`full player`), everything on it was 7× too big (the
pixels per unit had been raised; now the quad grows in units at the stock
scale), and the icon art was half transparent (the game draws sprites with
MODULATE2X; now the same, plus `icons opacity <0..100>`).

**2026-10-29, crash on `//unload` with the full map on, fixed.** OnUnload
is a virtual override and gets the *plugin object*, not the minimap state
(which sits 0x148 bytes in; plugin-internals.md "Plugin SDK"); the unload
slot treated it as the state, so `full_exit`'s view restore wrote floats
over the plugin object's vtable and core pointer, and the label deletion
that followed faulted on `[[P+0x378]+4]` = the frame's Y. The slot now
adds 0x148 and deletes the label through `M+0x230` like everything else.
Rebuilt, not re-run.

**2026-10-29, first run of the full map:** the frame vanished and the
drag worked, but the map did not resize (the screen size was read off the
wrong object; now from the graphics-info object the text service hands
out, as LoadMapForZone does) and the player marker stayed at the screen
centre while the map panned (now the frame origin is shifted by minus the
pan just before the marker is drawn, at the frame-texture bind). Rebuilt,
not yet re-run; `full debug` prints `info+0x3160..0x3174`, which must
hold 3840 and 2160 at `+0x3164`/`+0x3168`.

**2026-10-29, later: full-screen map added (`//ffxidb full`), not yet run
in game.** The stock minimap grown to the screen (plugin-internals.md
"The full-screen map"): two new hooks (MouseImpl entry, RenderImpl's
view-centre store), API version 2, so **both** DLLs changed. First check:
`//ffxidb full`, then `full debug` (the `core+3164..3170` dwords must be
the back buffer's width and height, 3840 2160 here; if `+0x3168` is not
the height, `screen_size` needs the right field), drag, wheel, `full
off` must put the minimap back where it was. The pan hook sits at an
untested site; a crash on the first frame with the full map on points at
it (the stub replays `mov eax,[eax]; call [eax+0xc8]`).

**2026-10-29: first in-game run of the icons.** Everything resolved (all
20 pages, 576 entries in Whitegate, every icon's texture) but nothing was
drawn: the entry coordinates are world yalms, not map pixels, so every
point was clipped. Fixed by converting through the plugin's map record
for the entry's zone and submap (`Entry::map_px(&MapRecord)`, the stock
`100225d0` lookup, the formula from the transform's disassembly). Not yet
re-run: `icons debug` now prints the record and each entry's computed
map px next to the raw values; compare with a known home point.

**2026-10-23, later: the icons now use the client's own art.** The map
window draws its icons from a global UI sprite group (`sprites.rs`,
plugin-internals.md "Map icon art"); the patch reads the part for each
icon id and binds the game's texture with the sprite's UVs. In game, after
`icons on`, `icons debug` lists one line per icon id `0c..13`: `no art`
means the part or its texture was not found (then the glyphs are drawn);
check that first with the map never opened in the session, then after
opening it once. `icons style glyph` switches back to the shapes.

**2026-10-23: map points of interest (`//ffxidb icons`) added, not yet run
in game.** The icons the game's full-screen map draws (home points,
guides, waypoints, maws, exits) come from per-zone client resources; the
map window fetches them through the game's resource lookup and the patch
now does the same (`rust/src/poi.rs`, `icons.rs`; everything decoded from
one signature on the window's page loop, see plugin-internals.md "Map
points of interest"). Reuses the `render` slot, a third settings block
`<Icons>`, API version unchanged; only `ffxidb_rs.dll` and the help text
changed. Both DLLs are built and installed in the Lumoria prefix. First
in-game check: `//ffxidb icons on`, then `//ffxidb icons debug`: the first
line must show non-zero addresses (signature matched), the second a
non-zero `pages`/`entries` count after a moment, then compare glyph
positions with the full map (`showexits false` to declutter). If the
glyphs are offset or scaled wrong, the entry coordinates are not in the
plugin's map-pixel space; the raw `x y` in the debug lines against a known
home point's map pixel will say by how much. The tracking marker from the
22nd is still unverified in game too.

**2026-10-22, late: wide-scan tracking marker added, not yet run in game.**
Separate feature (`//ffxidb track`, `<Track>` block, `rust/src/widescan.rs`,
`sig.rs`, `marker.rs`), reusing the `render` slot — no new hook, API version
unchanged, so only `ffxidb_rs.dll` and the help text in the patched DLL
changed. The game's tracking struct is found with LuaCore's own byte
signature (`A1????????85C0742AF780`, decoded like LuaCore: `[imm32] +
disp32 - 0x10`), the target is placed with the stock entity transform fed a
bare position record, and the plus is drawn through the device wrapper with
the range-ring drawer's state sequence (plugin-internals.md "Wide scan",
"Device"). First in-game check: `//ffxidb track on`, track something with
wide scan, then `//ffxidb track debug` (resolved addresses, struct, marker
position). Unverified assumptions: the device slots take the device as a
stdcall stack argument (as the ring drawer's disassembly shows), and the
tracking struct's floats are in entity order (x, z, y), as LuaCore labels
them.

**2026-10-22, night: the map view state is found.** `//unload` + `//load`
with a rebuilt Rust DLL works in game (free-on-unload verified, no crash).
`coords watch` ran through open / pan / pan back / zoom in / zoom out /
close, then a zoom-only session (log copied to the session scratchpad;
the facts are in plugin-internals.md "FFXiMain menus"). Result: the view
state is a heap struct at `[mapframe+0x0c]`; `+0x24`/`+0x28` are pan,
`+0x58` is the zoom (3.0 min … 12.0 max, continuous, limits at
`+0x60`/`+0x64`), `+0x3c`/`+0x40` also move with zoom. Nothing else in
the object or its pointer targets moves with the view. FFXiMain also keeps
the live object pointer at `.data` RVA `0x621890`. From the user: pan is
the left stick (numpad 2/4/6/8 unconfirmed), zoom the right stick or
numpad 9/3 or `,`/`.`, smooth not stepped; the map is never fully visible,
min zoom is edge-to-edge horizontally with the top/bottom cut off; the
window itself does not move. The
units were then read from the decompiled dump (Ghidra headless on
`ffximain_dump.bin`, `tools/ghidra/DumpRefs.java` + `FindFieldUsers.java`;
the analysis took 4 minutes): pan is in map px with the visible top-left
at `pan - base` (`base` = shorts at `+0x54`/`+0x56`), zoom is UI units per
map px, and the UI ("menu") size is 1536×864 here = back buffer / Windower
uiscale. Full field list in plugin-internals.md. **Verified in game ("perfect"):** `menu::read_map_view` + `grid::map_px_from_view`; the
pointer branch of `Overlay::overlay` now uses the live view (`image =
mouse / ui_scale / zoom + pan - base`), hides the box when the pointer is
off the image, and falls back to the `mapcal` rect only when the view is
unreadable. The remaining assumption is `ui_scale` (`this+0xc4`) as
screen px per menu unit: correct on this 3840-wide setup (3840 / 2.5 =
1536) but not yet checked at another window size; `coords watch`'s
`dwell` lines (mouse, player map px, view floats) are the tool to check
it with. The image dump and the watch log are kept outside the repo
(scratchpad of the 2026-10-22 session; regenerate with `dumpimg` /
`watch`).

**2026-10-22, evening: `coords watch` added for the pan/zoom hunt.** The
in-game check of the Rust build is clean (no crashes; pointer-follow and the
saved rect work). Inputs, from the user: **pan** = controller left stick
(numpad 2/4/6/8 reportedly, unconfirmed); **zoom** = right stick up/down,
numpad 9/3, or `,` / `.`. Plan step 1 (dump the mapframe object while
panning) could not be done by hand: the object exists only while the map is
open, and the chat input is unavailable then, so `coords debug` reports it
as `00000000` and `coords mem #addr` can never see it (`coords mem 0` also
armed a zero-frame delay that never fired; now rejected). New unlisted
subcommand `coords watch` (toggle, `debug.rs` `watch`): armed from chat, it
runs every frame from `map_gate`; when the mapframe object appears it logs
the object (0x100 bytes), its header, every pointer found in it with 0x80
bytes behind each, and the image locations pointing at the object; then
every 5 frames it logs each changed dword (object and pointer targets) with
the mouse position; on close it logs how often each offset changed.
Everything appends to `C:\ffxidb_watch.txt` in the Wine prefix
(`drive_c/ffxidb_watch.txt`); chat only gets open/close one-liners. The
shim used to leak `ffxidb_rs.dll`'s module reference, so `//load ffxidb`
reused the stale copy and a rebuilt Rust DLL needed a game restart;
`cave_unload` now zeroes the API pointer and `FreeLibrary`s it (see
docs/architecture.md for the lifetime rule this imposes on the Rust side).
Untested in game at the time of writing. Next: confirm `//unload` +
`//load` works, run the watch (open, rest, pan, zoom, close), then diff
the log.

**2026-10-22, later: the Rust hybrid is verified in game.** Two crashes on
the first launch, both in `map_loaded` code that had never executed in the
port: (1) `this+0x210` is a *pointer to* the texture-factory holder, not the
holder (one indirection dropped in the port; offsets.rs/plugin-internals.md
now say so); (2) the stock `sprite_create` (`0x100675a0`) is stdcall (`ret
0x10`), not cdecl as the old shim's comment claimed — the shim's `add
esp,0x10` was masked by its `mov esp,ebp` epilogue, the Rust cdecl
declaration was not, and `map_loaded` returned into garbage with ESP 32
bytes high. Every stock RVA in offsets.rs was then checked against its `ret
imm` in the stock DLL; all match. After the fixes: launch, square mode,
overlay placement, `coords` setting changes + save, zoning, and `//load
ffxidb` all work. **`mapcal` ran for the first time:** on Western Adoulin
with the map zoomed in and panned (visible rows 5–12, image ~2000 px tall,
top 515 px above the screen) two corner samples (D-8, I-10) gave `MapX
MapY MapW MapH = 1 -515 1924 2023`. The 512 px image is square, so W≠H by
5% is sample error: the fit is per axis and the samples were only two rows
apart. Cheap improvement not yet done: fit one uniform scale (the game
never stretches the image) in `mapcal.rs`. Still unanswered, and needed
for the live-view work: what the overlay reads when hovering a known cell
in that calibrated view; how pan/zoom are driven (keys/drag/wheel, fixed
steps?), and whether a whole-image fitted view exists. The screenshot
confirms the default/first view is already zoomed and panned, so a static
rect is only ever right for one view.

**2026-10-22: ported to the Rust hybrid (branch `rust-hybrid`).** All
overlay, square-mode, settings, command and map-gate logic moved from
`patch/cave.asm` (3,100 lines) into `rust/` (`ffxidb_rs.dll`), with unit
tests for every piece that needed an in-game fix before (UI-scale layout,
the TinyXML text-vs-comment save, Shift-JIS dashes, the frame insets, the
menu walk). The cave is now a 440-line shim. Behaviour is meant to be
identical; the hybrid build was first run in game later the same day (see
the note above; see "Code map" for where things live now, and
docs/architecture.md for the split).

**2026-10-21, late: overlay invisible at Windower `uiscale 2.5` — fixed and
verified in game, as is pointer-follow (the box tracks the pointer on the
full-screen map reading `coords: run mapcal`; `mapcal` itself is still
untried).** With the dev profile switched to `uiscale 2.5`
(+ `supersampling 2`), the box vanished although `coords debug` showed a
healthy, visible element placed at the frame: a `coords mem` dump of the
element's vertex quads showed them at 2.5× the location (x 8703, off a
3840-wide back buffer). Hook.dll text elements work in UI units and scale
by the plugin's `this+0xc4` factor (plugin-internals.md, `+0xc4`).
`co_position` now scales GetExtents up into pixels for the layout and
divides the final location by that factor (both the frame and the pointer
branch), and `X`/`Y` are now UI units like `FontSize` (`y -10` = 25 px at uiscale 2.5; a raw-pixel offset was imperceptible on a 4K buffer); at uiscale 1 the math is unchanged. Also that evening: two game
crashes during login with a clean rebuild of the HideOnMap commit, cause
unknown (no backtrace; Lumoria log keeping is now on), and one on alt-tab
with the current build.

**The "NEXT: pointer coordinates on the full-screen map (pan/zoom)" section
below is done as of 2026-10-22 (live view); it is kept as the record of how.** Everything through the pointer-follow plumbing and
the `mapcal` stopgap is built, installed and run in game (Rust hybrid);
`mapcal` works but is only as good as its two samples; the open
problem is reading the map's live pan/zoom view from FFXiMain. The notes
that follow are the running history, oldest first.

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

**2026-10-21 (pointer coordinates on the full-screen map; pointer-follow
verified in game, `mapcal` untried):** new `FollowOnMap` setting (default on): while the game's
full-screen map is open, the overlay is drawn just below the mouse pointer
and shows the map pixel and grid cell *under the pointer* (`(x, y) L-N`,
same font/size/colours/background as under the minimap). The pointer comes
from the plugin's own `this+0xbc`/`+0xc0` (stored by `MouseImpl` on every
mouse event, the same pixel space the stock hover label uses); the box is
placed at `round(mouseX - ew/2 + 0.5)`, `round(mouseY + 20)` (`co_ptr_gap`,
clears the arrow cursor).

The screen→map conversion needs the screen rect of the 512 px map image
inside the game's map window, which the plugin cannot see (FFXiMain's map
drawing has not been reverse-engineered; the live image dump from the last
session is gone, `//ffxidb coords dumpimg` regenerates it). Until that is
done the rect is **calibrated by the user**: `coords mapcal` (`co_mapcal`)
records (mouse, map px) pairs, where map px is either the player's own
position (`mapcal`, pointer on the player marker) or the top-left corner of
a named grid cell (`mapcal L-N` → `(16 + 32*(L-'A'), 16 + 32*(N-1))`, the
client's grid lines; see Calibration). The second sample fits
`scale = Δmouse/Δmap` per axis, `left/top = mouse1 - map1*scale`,
`w/h = 512*scale`, rounds them into `MapX/MapY/MapW/MapH`, saves, and
prints the rect; samples must be ≥ 32 map px apart on both axes with
positive scales, else it says so and discards them. Pointer mode then does
`px = trunc((mouseX - MapX) * 512 / MapW)` (same for y) and the usual grid
math; with `MapW`/`MapH` ≤ 0 the overlay reads `coords: run mapcal`.
This assumed the map image is drawn at a fixed place and scale; **it is
not — the map pans and zooms**, so the static rect is only a stopgap. See
"NEXT: pointer coordinates on the full-screen map" above for the plan.
Multi-page maps need no special handling: the grid is a property of the
512 px image.

Plumbing: `cave_mapgate` evaluates the map state whenever `HideOnMap` or
`FollowOnMap` is on, and when the minimap draw is being skipped it draws
the overlay itself (via `co_overlay`, the body split out of `co_render`),
since RenderImpl's tail never runs in that case; with `HideOnMap off` the
normal `co_render` path places it at the pointer instead of the frame.
`coords debug` gained `follow ptr mx my` on the fifth line and a sixth
line `map rect x y w h cal_n gx gy` (the rect, pending samples, and the
last computed map x/y).

**2026-10-21:** VAlign/HAlign placement against the visible frame
line, overlay drawn after the map via Hook.dll's element routines, settings
persistence fixed, square frame kept across `//load`, and the minimap +
overlay hidden while the game's full-screen map is open (`HideOnMap`) — all
verified in game. Diagnostic subcommands (`debug`, `mem`, `find`, `ptrs`,
`dumpimg`, `hook`) remain for future reverse engineering. Earlier status
notes follow for history.

**2026-10-21: vertical placement reworked.** `Y` is now a signed
offset from a frame edge picked by the new `VAlign` setting; see "Vertical
placement" under Remaining slices. First in-game run: (1) `y -1` was
rejected as an invalid value although the parser accepts `-1` by inspection
(FFXIDB's own tokenizer at `10077820` splits on spaces only), so
`co_parse_sint` now also accepts the Shift-JIS dashes (`81 5B..5D`, `81 7C`)
and spaces after the sign in case the chat input rewrites the hyphen; which
form actually arrives is still unknown. (2) The overlay is invisible at every
setting: anchoring the box to the frame edges puts it inside the frame, and
the engine draws text elements BEFORE plugin `OnRender`, so `RenderImpl`'s
map quad paints over it (the slice-2 finding, now the other way round). Fixed
(2026-10-21, awaiting in-game check) by drawing the element ourselves:
Hook.dll's element update (`FUN_100789b0`) and draw (`FUN_100796e0`) are
plain thiscall routines on the element (see plugin-internals.md, "Hook.dll
text elements"). `co_create` resolves them from the element's vtable pointer
(`co_hook_resolve`, with a version guard; on mismatch the engine draws as
before). `co_render` now: SetText → update (rasterize) → GetSize/GetExtents →
place → SetLocation → update (vertices) → set `+0xe2` → draw → clear `+0xe2`,
so the engine's own text pass, which runs before `OnRender`, skips the
element and the only copy is the one drawn after the map. The on-screen
position math was confirmed against the update routine: the location is the
box's top-left and GetExtents is the box size.

Second in-game run (same day): `y -1` now accepted, but still nothing
visible. Added two unlisted subcommands for remote debugging: `//ffxidb
coords debug` prints four `co dbg:` lines (element, vtable, resolved
routines, hook flag / element flags, text size, location, device, texture /
computed px py, text w h, box ew eh / frame x y ppu w h, device, valign, y,
enabled), all as raw hex dwords (floats as IEEE bits). `//ffxidb coords hook
off|on` disables/enables the cave's own draw so the engine path can be
compared (with hook off and `y -40` the box should appear under the frame).
Neither is persisted.

**Root cause found from the debug dump + the settings file (2026-10-21):**
the overlay was simply disabled — `Enabled` (and every other `<Coords>`
value) was being saved as an XML *comment* (`<Enabled><!--true--></Enabled>`)
because `0x13990`, used as the TiXmlText ctor, is TiXmlComment's; the loader
saw no text child and left every default. Nothing had ever persisted, so
each launch started with `Enabled = false`. `co_xml_add_text` now re-types
the temp to TiXmlText before inserting (plugin-internals.md, "TinyXML from
the cave"). The Hook.dll routines resolved correctly in the dump
(`upd/drw = base + 0x789b0 / 0x796e0`). Existing files with comment values
are read as defaults and rewritten correctly on the next save.

## NEXT: pointer coordinates on the full-screen map (pan/zoom) — resume here

**Goal.** With the game's full-screen map open, the overlay follows the
mouse pointer and shows the map pixel and grid cell *under the pointer*
(`(x, y) L-N`), same style as under the minimap.

**What is built (2026-10-21; pointer-follow verified in game, `mapcal` untried).** `FollowOnMap` (default
on) switches the overlay to pointer mode while the map is open; the box
sits 20 px under the hotspot; the text is the map pixel under the pointer
computed through a *static* screen rect of the 512 px image
(`MapX/MapY/MapW/MapH`), which the user calibrates once with
`coords mapcal` (two samples, see the status note above and
"Config surface"). Code: `co_overlay` (pointer branch), `co_position`
(pointer branch), `co_mapcal`, `cave_mapgate`.

**Why that is not enough.** The map is not static: the user can **pan and
zoom** the full-screen map (reported 2026-10-21). A rect calibrated in one
view is wrong as soon as the view changes, so `mapcal` is at best a
fallback for the default view. The real feature needs, every frame, the
current view transform: where the visible part of the 512 px image sits on
screen and at what scale (equivalently: image origin on screen + px/map-px
scale, or the pan offset + zoom level + window rect). Nothing in the plugin
knows this; it has to be read from FFXiMain.

**Unknowns to pin down in game first** (cheap, no code): how panning and
zooming are driven (mouse drag? arrow keys? wheel? fixed zoom steps or
continuous?), whether the window itself moves, whether the image is clipped
to the window when zoomed, and what the default view is (whole image
fitted, or 1:1). Note also the client's UI scaling: the game draws menus at
its "menu resolution" and stretches them to the window, so any coordinates
found in the menu object are likely in UI space, and the plugin's mouse
values (`this+0xbc`/`+0xc0`, window client px) need a UI→screen factor
(window size / menu resolution; reportedly stored in the FFXI registry
config — verify, do not trust this note).

**Plan, in order of expected payoff.**

1. **Diff the mapframe menu object while panning/zooming.** It is the 0xd4
   byte object `co_map_find` returns (its address is the second value on
   `coords debug`'s fifth line; `coords mem #<hex>` dumps 0x100 bytes at
   any address, `coords mem <frames>` dumps the LuaCore menu structure a
   few frames later). Dump it at rest, after a pan, after a zoom; whatever
   changes is the view state, or a pointer to it. Also dump the header at
   `+4` (name at `+0x46`, so it is the menu definition) and any heap
   pointers in the object (`coords ptrs #<addr>` finds image pointers to an
   address). Known fields so far: `+0x10` state (`0xe` = closed), `+0x34`
   flags, `+0x6e`/`+0x70`/`+0x75` bytes. Menu objects are freed when the
   window closes, so re-read the address after reopening.
2. **Static analysis of the live image.** `//ffxidb coords dumpimg` writes
   the unpacked FFXiMain image RVA-indexed to `C:\ffximain_dump.bin`
   (`drive_c/ffximain_dump.bin` in the Wine prefix; the on-disk DLL is
   packed and useless) and prints the base. Load it in Ghidra as a raw x86
   32-bit binary at that base (absolute pointers inside it are for that
   base), auto-analyze, then: xrefs to the name constant
   `"menu    mapframe"` (RVA `0x35d2c0`) and to the guard site `0xb25b4`
   lead to the map window's open/show code; the window's mouse handler
   (panning) and key handler (zoom) write the view state; the draw routine
   reads it and builds the map quad — look for a `512`/`0.5` texture-coord
   computation or a scale multiply near a `DrawPrimitive`. Record every
   RVA found in plugin-internals.md "FFXiMain menus" and guard it in
   `co_ffx_init` like the existing ones (byte-pattern check, feature off on
   mismatch).
3. **Last resort: read the quad.** The game's own draws go through the same
   Direct3D device Windower wraps; hooking `DrawPrimitive(UP)` to catch the
   call that binds the map texture would give the on-screen quad directly,
   but it means intercepting the device vtable from the cave, which nothing
   here does yet. Avoid unless 1–2 fail.

**Once the view state is known:** replace the `MapX..MapH` lookup in
`co_overlay`'s pointer branch with the live transform (keep the fields as
an override/fallback or drop them), delete or keep `mapcal`, and show
nothing (or a hint) when the pointer is outside the visible image. The
rest — pointer placement, text, style, the draw path while the minimap is
hidden — is already in place and only needs the in-game check below.

**In-game check of what exists** (do this once the game can be reloaded):
`//load ffxidb`, enable coords, open the map: the box should follow the
pointer reading `coords: run mapcal`; `mapcal B-2` then `mapcal O-15` on
the cells' top-left corners should print a rect and the text should then
match the edge labels in that view (and go wrong after panning/zooming —
the point of this section).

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
`__FFXIDB_COORDS__` the same way, clears `g_co_label` (and, until the reload fix below, `g_lt_init`), then
replays the displaced store and restores `eax = [this+0x378]` for the stock
code. The hook was placed there rather than on the `push "__FFXIDB_MAP_LABEL__"`
because that push's imm32 carries a stock base relocation; overwriting it with
a rel32 would get "relocated" by the loader.

**Slice 4 — offsets (DONE 2026-10-21).** Both axes are now signed offsets
from a frame edge; see "Vertical placement" and "Horizontal placement"
below. Values are parsed by the cave's own parsers (the stock int getter
returns 0 for an absent key, and 0 is a legal value). Changes apply at once
from the command, or on the next `ApplySettings` from the file. Grid
calibration is final.

**Vertical placement (reworked 2026-10-21, awaiting in-game check).** `Y` is
no longer a screen coordinate: it is a signed pixel offset from a frame edge
chosen by the new `VAlign` setting (`top` / `bottom` / `center`, default
`bottom`). "Frame" is the quad `RenderImpl` draws the ring or square frame
into: top-left `this+0`/`this+4`, size `ppu*this+0xa0` × `ppu*this+0xa4` px
(see plugin-internals.md, object fields). "Box" is the element's background
rectangle, measured each frame with vtbl `0x30` GetExtents into
`g_co_ew`/`g_co_eh` (the text-only GetSize is still used to centre X):

| VAlign | Y = 0 | Y = +1 | Y = -1 |
|---|---|---|---|
| `bottom` | box bottom row = frame bottom row | one px higher (into the frame) | one px lower |
| `top` | box top row = frame top row | one px lower (into the frame) | one px higher |
| `center` | box centred on the frame's vertical midpoint | one px lower | one px higher |

`co_position`: `py = top + Y` (top), `top + H - eh - Y` (bottom),
`top + (H - eh)/2 + Y` (center), where `top`/`H` are the **visible** frame:
the frame art has transparent margins plus a faint 5 px outer glow (alpha
46) around the solid navy line, and the engine stretches the whole texture
over the quad. The line is what reads as the frame, so the quad is inset by
the solid (alpha ≥ 200) extent: stock ring rows/cols 19..228 of 248, square
art 19..229 (measured by the patcher's `frame_insets`, passed as
`SQ_INS_*`; `co_ins_round` / `co_ins_square`, picked by the square flag).
Found 2026-10-21 from screenshots at scale 0.5/1/2 plus `coords debug`
dumps: first the box sat `13 * scale` px below the frame (quad edge), then
`5 * scale` (glow edge). `Y` is parsed by `co_parse_sint` (optional
`-`, then `co_parse_int`, so `|Y| <= 16383`); an old file's `<Y>-1</Y>`
reads as the offset `-1`, harmless. **Unverified assumption:** SetLocation's
point is the top-left of the background box and GetExtents includes the
`co_pad` border (how LuaCore's `get_extents` is used by texts.lua's hover
test). If in-game the box sits exactly 4 px off the edge, the point is the
text corner instead; fix in `co_position` by subtracting `co_pad` from `py`
for top/center and adding it for bottom. 
**Horizontal placement (2026-10-21, awaiting in-game check).** The same
scheme with `HAlign` (`left` / `right` / `center`, default `center`, which
reproduces the old auto-centred placement) and a signed `X`, against the
frame's left edge `this+0` and width `ppu*this+0xa0`, using the box width
`g_co_ew`:

| HAlign | X = 0 | X = +1 | X = -1 |
|---|---|---|---|
| `left` | box left column = frame left column | one px right (into the frame) | one px left |
| `right` | box right column = frame right column | one px left (into the frame) | one px right |
| `center` | box centred on the frame's horizontal midpoint | one px right | one px left |

`co_position`: `px = left + X` (left), `left + W - ew - X` (right),
`left + (W - ew)/2 + X` (center), with `left`/`W` the visible frame as above. The old `-1`/`auto` form and `co_parse_pos`
are gone; an old file's `<X>-1</X>` reads as the offset `-1`.

## Config surface (restructured 2026-10-21, awaiting in-game check)

Everything lives under one `<Coords>` block in `settings/FFXIDB.xml`
(JSON view: `{Coords:{Enabled,Font,FontSize,TextColor,BackgroundColor,X,Y,VAlign,HAlign,HideOnMap,FollowOnMap,MapX,MapY,MapW,MapH}}`):

| key | type | default | notes |
|---|---|---|---|
| `Enabled` | bool (`true/false`, `on/off`, `1/0`) | `false` | master switch (was the flat `Coords` key; a flat `<Coords>true</Coords>` is still read as Enabled) |
| `Font` | 1..63 printable ASCII | `Consolas` | empty = Consolas; Arial stays the engine fallback entry |
| `FontSize` | int 1..72 | `12` | |
| `TextColor` | `#AARRGGBB` / `#RRGGBB` (`#` optional) | `#FFFFFFFF` | |
| `BackgroundColor` | same | `#A0202020` | |
| `X` | signed int, `|X| ≤ 16383` | `0` | offset (UI units, scaled like `FontSize`) of the background box from the `HAlign` frame edge; positive moves into the frame (right for `center`) |
| `Y` | signed int, `|Y| ≤ 16383` | `0` | offset (UI units, scaled like `FontSize`) of the background box from the `VAlign` frame edge; positive moves into the frame (down for `center`). See "Vertical placement" |
| `VAlign` | `top` / `bottom` / `center` | `bottom` | which frame edge `Y` is measured from |
| `HAlign` | `left` / `right` / `center` | `center` | which frame edge `X` is measured from |
| `HideOnMap` | bool | `true` | skip drawing the minimap and overlay while the game's full-screen map is open |
| `FollowOnMap` | bool | `true` | while the game's full-screen map is open, draw the overlay just below the mouse pointer showing the map pixel and grid cell under the pointer (same style as under the minimap) |
| `MapX`, `MapY`, `MapW`, `MapH` | signed int px | `0` | screen rect of the 512 px map image inside the game's full-screen map window; width/height 0 = not calibrated (the overlay then reads `coords: run mapcal`). Set by `coords mapcal`, editable by hand |

Commands (`coords` or `co`; setting names are case-insensitive, values after
the setting are joined with spaces so `font Segoe UI` works):

```
//ffxidb coords                    show every setting
//ffxidb coords <setting>          show one
//ffxidb coords <setting> <value>  set, apply to the element, save the file
//ffxidb coords mapcal [<L-N>]     record a calibration sample for the full-screen map (two complete it)
//ffxidb coords mapcal reset       discard a pending first sample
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
  `0xc`); `co_show_line` formats `  Name: value`.
- `cave_apply` no longer reads overlay keys from the tree; it only pushes the
  current globals with `co_style`.
- Help: `co_help` in the cave is the stock text plus two lines; the patcher's
  `HELP_SITES` repoints the two fixed-length copies and rewrites their length
  constants (length kept ≡ 3 mod 4 by `times` padding).

Things to check in game: `//ffxidb coords` prints 10 lines; `//ffxidb coords
enabled on` shows the overlay and the file gains the nested block (old flat
keys stay in the file until removed by hand — harmless); `//ffxidb coords font
NoSuchFont` falls back; `halign left` / `right` put the box flush with the
left / right frame edge and `x 1` nudges it one px inward; with the default `valign bottom` / `y 0` the box's bottom edge
sits exactly on the frame's bottom edge, `y 1` lifts it one pixel, `y -1`
drops it one pixel, `valign top` puts it flush with the top edge and
`valign center` centres it (if any of these are off by exactly 4 px see the
assumption under "Vertical placement"); `//ffxidb` shows the two new help
lines; `//unload`/`//load` re-reads the block.

## Hide while the main map is open (DONE 2026-10-21, verified in game)

Goal: skip drawing the minimap and the overlay while the game's full-screen
map is open. Windower's `get_info().menu_open` comes from a game structure
LuaCore locates: `[[LuaCore+0x1ca420]+0x38]` → structure, byte `+0x74` =
any menu open. Confirmed with `coords mem` (map closed vs open: `+0x74`
0 → 1, `+0x50` 0 → 0x100; the structure sat at `0x082CE148`, a heap
address, FFXiMain at `0x02390000`). The 0x100 bytes hold no menu name, so
the map still has to be told apart from other menus. FFXI keeps the active
menu's name as a 16-byte string of the form `menu    map     ` (Ashita
tooling reads it); finding where is the next step.

Diagnostic subcommands (unlisted, not persisted, Windower console works with
the map open):

- `coords mem` — bases of LuaCore/FFXiMain, LuaCore's context, the menu
  structure, and 0x100 bytes of it; `coords mem <frames>` fires it from the
  render loop N frames later; `coords mem #hexaddr` dumps any address.
- `coords find` — scans every committed readable page (VirtualQuery via
  GetProcAddress) for `menu    ` and prints up to 12 hits with 32 bytes of
  text; hits inside FFXiMain's image show their RVA (`img+`), others `heap`.
  Freezes the game for a second or two.
- `coords dumpimg` — writes FFXiMain.dll's live, unpacked image to
  `C:\ffximain_dump.bin` in the bottle (RVA-indexed, unreadable pages as
  zeros) for offline disassembly; the on-disk DLL is packed (`.text` has no
  raw data, the code lives in the `POL1` section until the loader unpacks
  it), so this is the only way to read the menu code. First `coords find`
  run (2026-10-21) hit only FFXiMain's `.rdata` string table at RVA
  `0x35xxxx`: `menu    chdummy `, `menu    ok      `, … `menu    mapframe`
  — the map window's menu is **`mapframe`**; the live state is presumably a
  pointer to one of these constants (identical output map open/closed).
- `coords ptrs #hexaddr` — scans FFXiMain's image for dwords within ±0x400
  of the address (to find a static pointer to a heap object); prints
  `img+rva -> value`.

**Reload fix (2026-10-21):** `//unload`/`//load ffxidb` came back round
because `cave_loadtex` reset the square flag on the first map load after a
load (a leftover guard against an uninitialised `+0x383`), undoing the value
`ApplySettings` had just read from the file; square only returned at the
next zone, when the zone-in path re-applied settings. The reset and
`g_lt_init` are gone: `ApplySettings` runs from `OnSettingsLoaded` before
anything is drawn, so the flag is always set before the first frame.

**Located (2026-10-21, from the image dump):** the game's menu manager is a
static singleton at FFXiMain RVA `0x621838` whose first dword heads a list
of menu objects; each object's header (`+4`) holds the 16-byte name at
`+0x46`, and the map window is `menu    mapframe` (constant at RVA
`0x35d2c0`). Full table in plugin-internals.md "FFXiMain menus". Built as
`cave_mapgate` (hook on RenderImpl's `cmp byte [esi+0x238],0` at
`0x10070bbc`): walks the list each frame (`co_map_find`), and when the
mapframe object exists with state ≠ 0xe and byte `+0x6e` set, returns with
ZF set so the stock `jz` skips the whole draw (minimap, dots and, since
`co_render` sits inside, the overlay). Guarded by `co_ffx_init` (the
`push name; mov ecx,mgr` bytes at RVA `0xb25b4` must match) and by the
`HideOnMap` setting. Verified with `coords debug`'s fifth line (`ffx map 10
34 6e 70 75 focus hide open`): map closed → the mapframe object is not in
the list at all; map open → object present, state `0`, flags `0x20042`,
`+0x6e`/`+0x70`/`+0x75` all `0`, and the manager's focus points at a
*different* object (a sub-panel), so focus must not be used. The test is
therefore "object present and state ≠ 0xe" (the first build also required
`+0x6e ≠ 0`, which is wrong). Verified in game: the minimap, dots and overlay
disappear while the map is open and return when it closes;
`//ffxidb coords hideonmap off` disables it.

Earlier plan, superseded: if it is at a fixed RVA, read it directly
from the FFXiMain base each frame; if it is on the heap, follow the static
pointer found by `ptrs`. Then RenderImpl's hook (`co_render`) and the map
draw need a gate: the cleanest is a hook at the top of `RenderImpl`
(`10070bbc`, the `+0x238` loaded check) that jumps to the epilogue when the
map menu is open, plus hiding the overlay element.

## Code map

Logic lives in `rust/src/`; the shim in `patch/cave.asm` only forwards. The
asm labels in the hook table are unchanged.

| Rust | role | reached from (asm stub → slot) |
|---|---|---|
| `exports.rs` | `ffxidb_rs_api`, the slots, the state lock, `catch_unwind` | all stubs via `rs_ensure` |
| `overlay.rs` `Overlay::render` / `overlay` | compute (player position, or the pointer's map pixel through the calibrated rect), format, place and draw (or hide) the element | `co_render` → `RS_RENDER`; `cave_mapgate` → `RS_MAP_GATE` while the minimap is hidden |
| `overlay.rs` `Overlay::map_gate` | per-frame map-open test; hides the minimap (`HideOnMap`) and draws the overlay at the pointer while hidden (`FollowOnMap`) | `cave_mapgate` (`RenderImpl` `0x10070bbc`) |
| `overlay.rs` `Overlay::apply_settings` | reads `Square`, re-applies the overlay style | `cave_apply` (`ApplySettings` `0x10072479`) |
| `command.rs` | `square`/`sq` toggle; `coords`/`co` show/set; `mapcal`, `debug`, `hook`, `mem`, `find`, `ptrs`, `dumpimg` | `cave_command` (dispatcher `0x10070a54`) |
| `mapcal.rs` | two-sample fit of the map image's screen rect into `MapX/MapY/MapW/MapH` | `command.rs` |
| `layout.rs` | y from `VAlign`/`Y` and x from `HAlign`/`X` against the visible frame and the box extents; pointer mode 20 px below the mouse; UI-scale units | `overlay.rs` |
| `grid.rs` | map px → `(x, y) L-N`; pointer → map px through the rect | `overlay.rs` |
| `settings.rs` | the 15 settings, names, parse/format | everything |
| `xml.rs` | read the `<Coords>` block; write it through `XmlSink` | `co_load_hook` → `RS_LOAD_ELEM` (loader `0x1003b3eb`); `cave_save` → `RS_SAVE_GLOBAL` (`FUN_100238d0` `0x100239e2`) |
| `engine.rs` | `RealHost`: element create/style/delete, sprites, settings tree, console, FFXiMain, TinyXML | `cave_loadtex` → `RS_MAP_LOADED` (`0x10073ced`); `cave_unload` → `RS_UNLOAD` (`0x1006a476`); `tramp_mask`/`tramp_frame` → `RS_TEXTURE` |
| `menu.rs` | FFXiMain guard + `mapframe` menu walk (`co_ffx_init`/`co_map_find`/`co_map_open` before) | `engine.rs` |
| `hookdll.rs` | Hook.dll base recovery and update/draw routine addresses (`co_hook_resolve` before) | `engine.rs` |
| `debug.rs` | the diagnostic dumps | `command.rs` via `Host::diagnostic` |
| `patch/cave.asm` `co_help` | help text (stock + 2 lines) | pointer/length patches at `0x1006a3e6..` and `0x10070195..` |
| `patch/cave.asm` `cave_dotclip` | round/square clip metric (live xmm; stays in asm) | `0x1006f23c` |

State that used to be `g_co_*` globals is `Overlay` (settings, calibrator,
`hook_on`, `map_open`, `pointer_mode`, `mem_delay`, the last frame's values)
and `engine::Glue` (element pointer, Hook.dll routines, sprites, FFXiMain
state, the font list). The text-element method table and the device method
table are in [docs/plugin-internals.md](docs/plugin-internals.md) and
restated as constants in `rust/src/offsets.rs`.
