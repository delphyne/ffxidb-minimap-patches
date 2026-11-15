# FFXIDB internals (reverse-engineering reference)

Facts recovered from FFXIDB.dll **v1.2.3.17** (md5 `06ac62fec291e6a4c3b6939731287363`) and Hook.dll 4.7.9.8, for continuing work. Until 2026-11-11 this file described v1.2.3.14; see "The 1.2.3.17 port" at the end for what moved.
Addresses are the DLL's preferred VA (`0x10000000` base). Regenerate the readable
C with [decompiling.md](decompiling.md); this file is the map to it.

There is no source — the Windower `Plugins` GitHub repo is private — and the
plugin's PDB path (`D:\a\Plugins\Plugins\...`) confirms it. Everything below was
read out of the binary. The object and vtable offsets the patch uses are
restated as constants in `rust/src/offsets.rs` and at the top of
`patch/cave.asm`; the code addresses it does not use at all: the patcher and
`ffxidb_rs` find every site and routine by byte signature ("Signatures" at
the end), and the addresses here are where those signatures were cut. This
file is where the derivation of all of it lives.

## Plugin SDK (how Windower loads the plugin)

The DLL exports `CreateInstance` and `GetInterfaceVersion` (must return
`0x04070300` = 4.7.3.0). Hook.dll's `PluginManager::LoadPlugin` (`Hook.dll` @
`1006eba0`) does `LoadLibraryW` → version check → `CreateInstance`, then drives
the object through a **stdcall COM-style vtable** (`this` passed on the stack)
whose slots forward to **thiscall virtuals** that the plugin overrides. Both
vtables live in the plugin.

`CreateInstance` (@`100691c0`) allocates `0x390` bytes and runs `FfxiDB::FfxiDB`
(@`1006a3f0`). **Two `this` pointers live in that allocation** (worked out
2026-10-29 from a crash): the **plugin object** `P` at its start (the
thiscall vtable with the overrides below at `+0`, the Windower core at
`+4`, the chat service at `+8`, the settings tree at `+0xb8`: what
`IPlugin::Initialize` fills and what the overrides get in `ecx`), and the
**minimap state** `M = P + 0x148` (the constructor runs the base ctor on
`P + 0x148`; `OnCommand` calls the dispatcher with `P + 0x148`): every
offset in "Object fields" below is relative to `M`, and `M+0x230` holds
`P` (so OnUnload's `[P+0x378]` is `P` itself). RenderImpl, MouseImpl, the
dispatcher, ApplySettings and LoadMapForZone run on `M`; OnLoad, OnUnload,
OnCommand, OnMouse and the other overrides on `P`. The patch's hooks all
sit in `M` code except `cave_unload`, whose Rust side adds `0x148`
(`offsets::this::PLUGIN_TO_MINIMAP`).

### FfxiDB virtual overrides

| virtual slot | FfxiDB override | what it does |
|---|---|---|
| OnLoad `+0x48` | `10069a70` | build default settings, then `LoadMapForZone` |
| OnUnload `+0x4c` | `10069870` | delete the map label text element |
| OnUpdate `+0x54` | `UpdateImpl` `10070ba0` | per-frame: track zone/map, reload on change |
| OnRender `+0x58` | `RenderImpl` `10070080` | draw the minimap |
| OnCommand `+0x5c` | `100695a0` | `//ffxidb …` parser (dispatch in `1006f6e0`) |
| OnIncomingPacket `+0x6c` | `100698a0` | zone-in (0x0A) / logout (0x0B) handling |
| OnMouse `+0x74` | `MouseImpl` `10071a30` | drag to move, Ctrl+wheel to rescale |
| OnKey `+0x78` | *(stock: `WindowerPlugin::OnKey` `10076cb0`, `return 0`)* | the patch repoints the slot (`100b453c` in the thiscall vtable at `100b44c4`) at `cave_key`: thiscall `(key, flags, blocked)`, `ret 0xc`; `al != 0` blocks the key |
| OnSettingsLoaded `+0x84` | `ApplySettings` `10071040` | re-read all settings |

`Initialize` runs OnLoad, then `LoadSettingsFile`, then OnSettingsLoaded — so the
map loads (and textures/label are created) **before** settings are applied.

## Key functions

| addr | name | notes |
|---|---|---|
| `10071ed0` (+`10072ad1`) | `LoadMapForZone` (+ `_tail`) | resolve `plugins/FFXIDB/map/...`, read `scales.json`/`scaling.json`/`zoom.json`, build the map texture + the `__FFXIDB_MAP_LABEL__` text element |
| `100769c0` | `FindGameSignatures` | pattern-scan `FFXiMain.dll` for MobArray/TargetArray/ChatInput/Server → `this+0x10..0x38` |
| `10070080` | `RenderImpl` | draws map quad (stage0 map tex, stage1 mask), ring frame, entities, ranges, target line, cursor |
| `1006e6e0` | dot + label drawer | draws one entity dot and (re)uses the text element; circular clip |
| `1006d630` | per-entity placement | world→map transform for a dot |
| `1006d2a0` | range rings | circular outlines |
| `100225c0` | entity → map coords | `mapX = scale*e[+4]/5 - offX`, `mapY = -scale*e[+0xc]/5 - offY` (from the disassembly, 2026-10-29; the decompiler had the two swapped); the submap comes from the core's resolver `[core+0x10+0x10](x, z)` |
| `10022570` | map record lookup | per-(zone,submap) 14-byte record: scale `+5`, offsetX `+10`, offsetY `+12` |
| `1006a5f0` | `ParseColor` | thiscall(this, `std::string*` "#AARRGGBB", int default) → ARGB |

## Object fields (offsets from `this`)

| offset | meaning |
|---|---|
| `+0x00`/`+0x04` | minimap X / Y (screen): top-left of the frame quad |
| `+0x08` | pixels-per-unit |
| `+0x14` | texture u per map pixel: `1/512` (`0x3b000000`), set on map load |
| `+0x18` | texture u per screen pixel: `(1/512 / zoom) * 0.5`; screen px per map px = `+0x14 / +0x18`. The dot placement (`1006d630`) puts map pixel `m` at `(+0x14 * m - +0xa8) / +0x18 + +0x1c` (same for y with `+0xac`, `+0x20`); the patch's tracking marker uses the same formula |
| `+0x24`/`+0x28` | map quad width / height (units): RenderImpl draws the map quad `+0x24 * ppu` by `+0x28 * ppu`, centred in the frame quad, and uses `+0x24` for the UV window on both axes; clip radius = `+0x24 * +0x08 * 0.5` |
| `+0xa0`/`+0xa4` | frame width / height (units). `RenderImpl` stores `+0x08 * +0xa0` and `+0x08 * +0xa4` at `100701f4`/`1007021c` and draws the ring/square frame quad from `(+0x00 - 0.5, +0x04 - 0.5)` to `(+0x00 + w - 0.5, +0x04 + h - 0.5)` at `10070736`, i.e. pixel rows `+0x04 .. +0x04 + h - 1`; `+0x1c`/`+0x20` = `+0x00 + w/2`, `+0x04 + h/2` |
| `+0x1c`/`+0x20` | minimap center X / Y (screen) |
| `+0x24` | map diameter (units); clip radius = `+0x24 * +0x08 * 0.5` |
| `+0x10..+0x38` | game pointers from `FindGameSignatures` |
| `+0x30` | **opacity byte** (alpha 0..255): `FfxiDB::SetOpacity` (`1006a5f0`) clamps the percentage to 0..100 and stores `floor(percent * 2.55)` (`roundsd` imm 9 then `_ftol2`; 100 gives 254 since 2.55 is inexact); `ApplySettings` stores the same from the `Opacity` key. RenderImpl reads it once per frame (`1007027d`) and uses `alpha << 24 \| 0xffffff` as the map and frame quads' diffuse. The full-screen map saves and overrides it like the view floats (`full.rs` `View::opacity`), writing each frame a byte eased over 500 ms between the `<Full>` `Opacity` and `MovingOpacity` settings; "moving" is the player's map position (the same `player_map_pos` the dots use) having changed within the last 150 ms, the grace covering frames the client does not step the position on (`full.rs` `Motion`, `Fade`, 2026-11-14) |
| `+0x94` | map-name text element |
| `+0xa8`/`+0xac` | **player map coordinates in texture units** (map px × `+0x14`; RenderImpl stores them each frame and centres the map on them) |
| `+0xbc`/`+0xc0` | **last pointer position** (floats, screen px). `MouseImpl` stores every event's x/y here before dispatching (`+0xb8` = dragging, `+0xb0`/`+0xb4` = drag offset); the dot/label drawer (`1006e6e0`) uses them to put the hover label at `(mouseX - w/2 + 0.5, mouseY - h - 5 + 0.5)`, i.e. the same pixel space as text-element `SetLocation`. The patch's pointer-follow mode reads them |
| `+0xc4` | **UI scale**: back-buffer pixels per UI unit (Windower's `uiscale`; 2.5 on the dev profile), set in `LoadMapForZone` as `[core+0x3164] / [core+0x316c]`; the map's pixels-per-unit at `+0x08` is `Scale * this`. Hook.dll text elements take their location and report their sizes in UI units and multiply by this factor when building vertices, so the cave divides every frame/pointer-derived pixel coordinate by it in `co_position`, and treats the `X`/`Y` offsets as UI units (like `FontSize`) by multiplying them up first (a location of 3481 px fed in raw landed at 8703, off screen). The stock hover label does not, so it drifts at any uiscale other than 1 |
| `+0xd8` | the Direct3D device wrapper (see "Device wrapper" below) |
| `+0xdc` | circular mask sprite (11-dword struct) |
| `+0x108` | ring frame sprite |
| `+0x160`/`+0x18c`/`+0x1b8`/`+0x1e4` | dot sprites (res 104/105/106/103) |
| `+0x210` | **pointer to** the texture-factory holder: `holder = [this+0x210]`, `factory = [holder]`, `device = [holder+8]`; factory vtbl `+0x38` = create decoder, decoder vtbl `+0x40` = init from memory, `+0x08` = release |
| `+0x230` | core/render context (also reaches the text manager) |
| `+0x238` | "map loaded" byte, stored unconditionally at the end of `LoadMapForZone_tail` (`0x100731dd`; the patch's load hook): the map subsystem is set up, **whether or not the area has a map** |
| `+0x239`/`+0x23a` | zone-ready / map-ready bytes. `UpdateImpl` (`10070ba0`) clears `+0x239` while zoning (core `+0x2400` set, no player entity, or no submap) and sets it once the submap at `+0x22c` is resolved; the `+0x239` store at `0x10073210` is guarded by player-entity checks and does **not** run on the first load. `+0x23a` is cleared by `UpdateImpl` before each reload and set only by `CreateMapTexture` (`1006ec70`) once the texture exists, so it stays clear in an area the client has no map for. `RenderImpl` draws only when all three bytes are set (the `+0x238` compare at `100700ac` the patch's gate replaces, then `+0x239` and `+0x23a`); the patch's `map_loaded` (`engine.rs`) reads the three together, after a first version read `+0x238` alone and opened the full map in a map-less area (2026-11-01) |
| `+0x230` | the plugin object `P` (the "core" of the getters below): `P+4` the Windower core, `P+8` the chat service, `P+0xb8` the settings tree. The same pointer is what OnUnload reads as `[P+0x378]` (= `M+0x230`) |
| `+0x383` | **square-mode flag** (added by the patch; was unused padding) |

Each sprite is a 44-byte (`0x2c`) struct; its dword[0] is the texture bound via
`SetTexture`.

Sprite construction (the path resources 101..106 take): `FUN_100669a0`
`sprite_create(out, device, factory, decoder)` is **stdcall** (`ret 0x10`;
the stock callers do no cleanup after it), `FUN_10066be0`
`sprite_store(ecx=dest, &tmp)` is thiscall (`ret 4`). Decoder: factory vtbl
`+0x38` create(factory, &decoder), decoder vtbl `+0x40` init(decoder, ptr,
len), `+0x08` release(decoder), all stdcall.

## Device wrapper (at `this+0xd8`)

Stdcall methods with the device as the first stack argument: the stock code
does `push args…; push eax (device); mov eax,[eax]; call [eax+slot]` and
cleans nothing up afterwards (range-ring drawer `1006d3bc..1006d445`). The
slots the stock minimap uses, with the Direct3D 8/9 meaning their arguments
match:

| slot | call | used as |
|---|---|---|
| `0xc8` | SetRenderState(dev, state, value) | RenderImpl's blend setup: `0x13` SRCBLEND=5, `0x14` DESTBLEND=6, and nothing else: no `push 7`/`0xe`/`0x1b` precedes any SetRenderState call in the image (checked in the 1.2.3.17 disassembly, 2026-11-15; an earlier version of this row claimed ZENABLE=0 and ALPHABLENDENABLE). Alpha blending and the **depth test** are whatever the game's UI pass left on, and the depth test is live: the stock quads (frame, player marker) carry z 0.5, and a patch quad drawn at z 0 before the marker blocked it (see "Drawing order") |
| `0xf4` | SetTexture(dev, stage, texture) | `(0, 0)` to unbind |
| `0xfc` | SetTextureStageState(dev, stage, type, value) | colour/alpha op and args: `(0,1,2)` COLOROP=SELECTARG1, `(0,2,0)` COLORARG1=DIFFUSE (2 = TEXTURE), `(0,4,2)` ALPHAOP, `(0,5,0)` ALPHAARG1 |
| `0x120` | DrawPrimitiveUP(dev, type, count, vertices, stride) | 3 = line strip (rings), 2 = line list (target line), 5 = triangle strip (quads, dots), 4 = triangle list (patch marker) |
| `0x130` | SetVertexShader/FVF(dev, fvf) | `0x44` XYZRHW\|DIFFUSE (20-byte vertices; rings, target line), `0x104` XYZRHW\|TEX1 (frame), `0x144` XYZRHW\|DIFFUSE\|TEX1 (dots), `0x344` +TEX2 (map quad) |

Vertices are `x y z rhw` floats then the diffuse ARGB dword; the stock
quads subtract 0.5 from x and y. The range-ring drawer (`1006d2a0`) is the
reference for solid-colour drawing: the four stage states above, texture 0,
FVF `0x44`, one DrawPrimitiveUP; the patch's tracking marker
(`engine.rs` `draw_triangles`) repeats that sequence.

## Text element methods (Hook.dll element vtable)

The slots below are those of a Hook.dll **text element** (the overlay's
`__FFXIDB_COORDS__`, the stock map label), called stdcall with the element
as the first argument via `[vtable + idx]`:

| idx | method | source |
|---|---|---|
| `0x00` | SetText(element, `char*`) — plain C string | stock, LuaCore `set_text` |
| `0x04` | SetVisible(element, int) | stock, `set_visibility` |
| `0x08` | SetFont(element, 2, `&fontStringObject`) | stock, `set_font` |
| `0x10` | SetFontSize(element, float) | stock, `set_font_size` |
| `0x14` | SetWeight(element, int) e.g. 400/700 | stock |
| `0x18` | SetColor(element, a, r, g, b) | stock, `set_color` |
| `0x1c` | SetStrokeWidth(element, float) — stock label uses 1.0 | stock, `set_stroke_width` |
| `0x20` | SetStrokeColor(element, a, r, g, b) — stock label uses (ff,1d,30,43) | stock, `set_stroke_color` |
| `0x28` | SetLocation(element, `float x`, `float y`) — **by value** | stock, `set_location` |
| `0x2c` | GetLocation(element, `float* x`, `float* y`) | `get_location` |
| `0x30` | GetExtents(element, `float* w`, `float* h`) | `get_extents` |
| `0x34` | GetSize(element, `float* w`, `float* h`) — what the stock dot/label drawer (`1006e6e0`) uses to centre a label; zeroes two locals, calls this, then calls `0x28` with `(mouseX - w/2 + 0.5, mouseY - h - c)`. An earlier reading of this slot as "SetPosition(&x,&y)" left the overlay stuck at (0,0). | stock |
| `0x38` | SetBgColor(element, a, r, g, b) | `set_bg_color` |
| `0x3c` | SetBgVisible(element, int) | `set_bg_visibility` |
| `0x44` | SetBold(element, int) | `set_bold` |
| `0x48` | SetItalic(element, int) | `set_italic` |
| `0x4c` | SetRightJustified(element, int) | `set_right_justified` |
| `0x50` | SetBgBorderSize(element, float) | `set_bg_border_size` |

Slots `0x0c`, `0x24`, `0x40` (Hook.dll `10078550`, `10078390`, `10077f10`) are
not bound by LuaCore and are unused here.

The "LuaCore" column comes from `plugins/LuaCore.dll`'s `windower.text.*`
bindings (registered at `1007eeb3`, each `push fn / mov edx,name`): every
binding fetches the text service via `core+4` → vtbl `0x10` → collection, looks
the element up with collection vtbl `0x08` Get(name) (stock FFXIDB uses vtbl
`0x00` GetOrCreate), then calls the slot above. The text objects, including
their background box, are drawn by the engine **before** plugin `OnRender`, so
anything a plugin draws in `RenderImpl` lands on top of them.

## FFXiMain menus (client of 2026-10-21; RVAs from a live image dump)

The on-disk `FFXiMain.dll` is packed (`.text` has no raw data; the code sits
in the `POL1` section until the loader unpacks it), so these came from
`//ffxidb coords dumpimg`, which writes the live image RVA-indexed.

| what | RVA / offset | notes |
|---|---|---|
| menu manager singleton | `0x621838` (`.data`) | `+0` head node of the menu list, `+0x54` focused menu, `+0x58` previous focus (`024ee850` SetFocus) |
| menu name constants | `.rdata` `0x3502e8..` | 16-byte padded, e.g. `menu    mapframe` at `0x35d2c0` = the full-screen map window; `menu    frames`, `menu    comwin`, … |
| FindMenu | `024edc10` | thiscall(mgr, key): walk the list, `memcmp([[item+4]+0x46], key, 16)` |
| list node | `+0` next, `+0x10` menu object, `+0x14` byte "dead" (skipped) | iterators `024b6500` (head) / `024b6520` (next); a second list uses `+4`/`024b6510`/`024b6550` |
| menu object (0xd4 bytes) | `+4` header (name at `+0x46`), `+0x10` state (`0xe` = closed), `+0x34` flags, `+0x6e` byte (0 while the window is shown), `+0x70`, `+0x75`, `+0x99` | the object exists only while its window is open: created by `024ee350`, freed by `024ee8a0` |
| Show by name | `024ee910` | thiscall(mgr, name): key → FindMenu → `024ee790(menu, 1)` |
| Open/close by name | `024ee350` | thiscall(mgr, name, flag, x): creates the 0xd4 object when missing |
| guard bytes | `0x0b25b4` | `68 <name VA> B9 <mgr VA> E8 …` (push "menu    mapframe"; mov ecx, manager; call Show) — the cave checks these before using any of the above |

| current mapframe object | `0x621890` (`.data`) | holds the live object pointer while the map is open (`0x62188c` holds `object+0xf0`); found by `coords watch`'s image scan, 2026-10-22 |
| map view state | `[object+0x0c]` (heap, ≥ 0x80 bytes) | found 2026-10-22 by diffing the object while panning/zooming (`coords watch`), then read in the decompiled image dump: open routine `img+0x1f9a50` (`FUN_0bed9a50` at base `0x0bce0000`), pan clamp / scroll-to `img+0x1ef990`, zoom step `img+0x1edee0`, limits recompute `img+0x1ee040`. Floats: `+0x24`/`+0x28` **pan** (map px; the image pixel at the visible top-left is `pan - base`), `+0x2c`/`+0x30` scroll target, `+0x34`/`+0x38` pan min (= `base`), `+0x3c`/`+0x40` pan max (= `base + 512 - ui_size/zoom`), `+0x58` **zoom** = UI units per map px (min `+0x60` = UI width / 512 = 3.0 at 1536 wide, max `+0x64` = 12.0, continuous), `+0x68` the zoom the window opened with, `+0xbc`/`+0xc0` the zoom animation's centre, `+0xe8` its progress. Shorts: `+0x1c`/`+0x1e` (600, 432), `+0x20`/`+0x22` the point to centre on at open, `+0x54`/`+0x56` **base** (-239, -256 observed; the pan value for image pixel 0), `+0x6c`/`+0x6e` (20, 1), `+0x7c..+0x82` margins (0). `+0x14` state byte (0x2b/0x03 open, 0x63/0xc3 closing). So for a mouse point `m` in screen px: `image = m / ui_px / zoom + pan - base`, with `ui_px` = screen px per menu unit (the plugin's `this+0xc4` factor on this setup; verify on other window sizes). |
| menu-space size | `0x3018b8` (`.data`, two i16 w,h; origin pair at `0x3018b4`) | 1536×864 with Windower `uiscale 2.5` on a 3840×2160 buffer, i.e. buffer / uiscale |

The LuaCore `menu_open` structure (`[[LuaCore+0x1ca420]+0x38]`, byte `+0x74`)
is a different, heap-allocated object and carries no name.

## Wide scan (FFXiMain, client of 2026-10-21)

When the player tracks a wide-scan result, the server keeps sending packet
0x0F5 (x, z, y floats, level, index, status) and the game's full-screen map
draws a large plus at that position. The client keeps the tracked state in
its game-state block, reached from a static pointer in FFXiMain's `.data`.
Windower's LuaCore locates both for `windower.ffxi.wide_scan_get_tracking_info`
with a byte signature (LuaCore.dll `.rdata` `0x193aa8`, name
`WideScanTracking`), and the patch uses the same one
(`offsets.rs` `widescan::TRACK_SIG`, `widescan.rs`):

```
A1 ????????  85 C0  74 2A  F7 80 <disp32> FF FF 00 00
mov eax,[state]; test eax,eax; jz …; test dword [eax+disp], 0xffff
```

The match is the game's own "is tracking active?" routine (`FUN_0bdd94d0` in
the 2026-10-22 dump at RVA `0xf94d0`; the pointer is `.data` RVA `0x4dfd98`,
the block it points at was inside the image at RVA `0x4b2a84`, `disp` =
`0x3aea8`). LuaCore computes `tracking = [imm32] + disp32 - 0x10`
(decompiled `FUN_100889e0`); the patch does the same, scanning a copy of the
live image once per process (the on-disk DLL is packed) and insisting on a
unique match. The struct (LuaCore's field names; `widescan::Tracking`):

| offset | field |
|---|---|
| `+0x00` | status, u32: 1 while a tracked position is live |
| `+0x04` / `+0x08` / `+0x0c` | x, z (height), y floats — entity order, so a bare `{0, x, z, y}` record can be handed to the stock `FUN_100225c0` transform (which reads only `+4`, `+8`, `+0xc` of an entity) |
| `+0x10` | tracked entity index, u16; 0 = not tracking |
| `+0x12` | level, u8; 0 until the first 0x0F5 arrives |
| `+0x14` | tracking-mode flag (the client's own, set when a track request is pending) |

The game draws its marker when `index != 0 && level != 0 && status == 1`
(`FUN_0bdd94d0`); `Tracking::active` mirrors that. The client zeroes the
struct and sets the index when it sends 0x0F5 (`FUN_0bdd93c0`) and zeroes the
index on cancel (`FUN_0bdd9430`). The companion `WideScanEntities` signature
(`A1????????85C0741A8B4C24048D14498D84D0`, same pointer, 24-byte entries) is
the scan result list and is not used.

## Map points of interest (FFXiMain, client of 2026-10-21)

The full-screen map marks home points, survival guides, waypoints, maws,
zone lines and floor changes with icons. They are **client data**: each
zone ships 20 resources (ids `0xf600 .. 0xf613`), a 0x280-byte page of 32
entries each, and the map window (`menu    mapframe`) copies the pages
into its own table when it opens. Found 2026-10-23 from the label strings
(`Home Point`, `Survival Guide`, ...; Ghidra on the live image dump, base
`0x0bce0000`); the patch reads the same pages (`rust/src/poi.rs`).

| what | where | notes |
|---|---|---|
| label table | `.data` RVA `0x382190`, 12 × 8 bytes `{u8 icon, u8 greyed-palette, u16, char* name}` | kind order: Home Point, Telepoint, Survival Guide, Waypoint, Beginner, ZoneChange, Atmos (a cavernous maw), Up, Down, Atmos(S), Eschan Portal, Ethereal Ingress; icon ids `0c 0c 0d 13 10 0e 0f 11 12 0f 13 13` |
| map window fields | `+0x6b4` icon element list (16 × 0x20, built by `FUN_0bed97a0`), `+0x6b8` loaded-pages bitmask, `+0x6bc` the 0x3200-byte table, `+0x100` i16 zone shown, `+0x102` u16 submap shown | allocated by `FUN_0bed92e0`, freed by `FUN_0bed9370` |
| page loader | `FUN_0bed9420` (RVA `0x1f9420`) | for each page bit not set: `res = lookup(mgr, 0xf600 + i)`; if `res`, copy 0x280 bytes from `[res + 0x1580]`; sets the bit; re-filters when all 20 are in |
| resource lookup | `FUN_0be3b9e0`, thiscall(`mgr = [.data 0x621808]`, id) | an MRU cache of 100 resource objects (id at `+0x14b0`, `FUN_0be3b970` walks it): returns the object when loaded, else starts an **asynchronous** file read (`FUN_0bea46e0` with a callback) into a slot and returns 0; 0 forever for an id the zone has no file for |
| ready routine | `FUN_0bd79210`: `mov al,[0xc165824]; and al,8; neg al; sbb eax,eax; and eax,0xc1658c4; ret` | the game-state block, or 0 before login; the block also holds the "unlocked" bitmaps |
| entry (20 bytes) | `+0` u16 id, `+2` u16 kind, `+4` u16 zone (0 = empty), `+6` u8 submap, `+7` u8 unlock bit, `+8` i32 x, `+0xc` i32 y, `+0x10` unknown | x, y are **world yalms × 1000** (`fild; fmul [0xc00a22c] = 0.001`) in entity order (`+4`, `+0xc`): the window converts them with `FUN_0bed7570` (x scaled, y scaled and negated, through the client's own copy of the map records at `.rdata 0x3821f0`, 14 bytes each like the plugin's), and the plugin's transform treats `e[+4]`/`e[+0xc]` the same way. Seen in game 2026-10-29 (Whitegate: values −21 .. 134). The patch places them through the plugin's record for the entry's zone and submap (`map_record`); the window filters `zone == +0x100 && submap == +0x102` |
| availability | kinds 0, 1, 2, 3, 9, 10 → `FUN_0beabc70/cb0/cf0/d30/d70/db0`: `test [block + off + (bit/32)*4], 1 << (bit%32)` with `off` = `0x00, 0x30, 0x10, 0x20, 0x34, 0x38` | the icon is drawn greyed when the bit is clear (unregistered home point, unread guide); other kinds are always available |

The patch finds all of this with one signature on the loader's page loop
(`offsets.rs` `poi::LOADER_SIG`, 94 bytes from RVA `0x1f9437`): it
decodes the ready routine (`call rel32`, then its bytes are checked
against the shape above), the manager pointer, the lookup routine, the
base id and the data offset, and insists on a unique match. Per frame
with icons on, `poi_visible` runs the game's own fetch for pages not yet
copied (throttled to every 30 frames while incomplete), filters by the
plugin's zone (`[[core+0x40]+2]`) and submap (`this+0x22c`, what
UpdateImpl stored), and evaluates the availability bit. **Built
2026-10-23, not yet run in game.** Unverified: that the entry coordinates
land in the same map-pixel space as the plugin's transform (the game's
image is 512 px like the plugin's, and the window's pan is in the same
units, so they should), and that calling the lookup from the plugin's
render hook (the game's main thread, where the window calls it from its
update) behaves. `//ffxidb icons debug` prints the resolved addresses,
the table state and the first entries on the current submap.

Not the same thing: `M%03d%02d.MRK` / `M%03d%02d_%08d.MRK` (`FUN_0bed80b0`,
magic `KMIX`) are the **player's own placed markers**, 2 × 10 per map,
stored under `USER/<id>/` — a possible later feature.

### Map icon art (the client's UI sprites)

The map window's icons are drawn by the generic menu renderer from the
client's **UI sprite parts**, which live outside the window, so the patch
borrows them at run time (`rust/src/sprites.rs`); no DAT reading or
texture decoding. Traced 2026-10-23 from the window's icon elements:

| what | where | notes |
|---|---|---|
| icon elements | view object `+0x9c` → `+0x6b4` list (16 × 0x20: `+0` flags `0x81`, `+2` icon id, `+4` palette, `+6`/`+8` i16 x/y, `+0x18` name), count `+0xa1` | built by `FUN_0bed97a0`/`FUN_0bed99a0`, drawn by `FUN_0becebd0` → `FUN_0bece7b0` (one element) → `FUN_0bece650` (the icon's part, optional palette part) |
| the view object | `[mapframe menu + 0x0c]`, vtable `0xc01a8b8` (derived from `0xc01a000`, ctor `FUN_0bece230`) | the same object that holds pan/zoom, the POI table (`+0x6bc`) and the zone/submap shown (`+0x100`/`+0x102`) |
| part setup | `FUN_0bed8549..` (RVA `0x1f8549`), `sprites::VIEW_SETUP_SIG` | `push 2; call parts_of_group` → `arr = [[table + 2*4]]`; 20 parts `arr[idx[i]]` with `idx` the i16 table at `.rdata 0x38214c` (`64 96 00 97 9f 96 98 9a 9b 00 16b 146 147 69 204 205 20a 20b 20c 20d`), stored at `view+0x114..` with `+0x84` pointing at it and `+0x74 = 20`; a palette part (`idx 0x20e`) at `+0x88` |
| `parts_of_group(n)` | `FUN_0bea8c30`: `[0xc342e50 + n*4]` for `n < 0x12` | the global sprite groups (`.data` RVA `0x662e50`); group 2 holds the common UI icons |
| part (sprite group) | `+0x04` list head (node `+0` next, `+0x10` item, `+0x14` dead byte), `+0x14` count, `+0x20..+0x26` i16 extent x0 x1 y0 y1 | `FUN_0bdffb60`/`FUN_0bdffc80` draw every sprite of the list |
| sprite | `+0x2d..+0x30` blend-mode bytes, `+0x32` texture name (16 bytes), `+0x4c` texture node (0 until first drawn), `+0x50` four `XYZRHW|DIFFUSE|TEX1` vertices (0x1c each: colour `+0x10`, u `+0x14`, v `+0x18`), `+0xc0` four i16 x corners, `+0xc8` four i16 y corners | `FUN_0bdfe980`: on first draw `strlwr`s the name (`FUN_0bff5ae8`), finds the texture node (`FUN_0bd1ac80`); positions = corner × UI scale + origin − 0.5; draws a 2-triangle strip of the 4 vertices through `FUN_0bdff300` (`SetTexture(0, [node+0x40])`, modulate) |
| texture manager | pointer at `.data` RVA `0x47b970` (`sprites::SPRITE_DRAW_SIG` decodes it), list head `[mgr+8]`; node: `+0xc` name (16, lower case), `+0x2c` flags (bit 3 = dead), `+0x38` next, `+0x40` the Direct3D texture (`+0x44` alternate) | names are compared on all 16 bytes |

The device the game draws with (`[[0xc13666c]+0xc]`) uses the same vtable
slots as the plugin's "device wrapper" (`0xc8`, `0xf4`, `0xfc`, `0x120`,
`0x130`), i.e. both are the IDirect3DDevice8 Windower hooks, so the game's
texture pointer can be bound from the plugin's render hook as it is.
`icon_art` reads a part once per icon id (`icons 0x0c..0x13` for the map
kinds: the label table's byte 0), looks each sprite's texture up by name
when its node is missing or dead, and reads the texture pointer every
frame; the overlay centres the part's extent box on the point and scales
it so the larger side is `2 × Size` minimap units. The game draws its
sprites with `D3DTOP_MODULATE2X` and 0x80 vertex colours (`FUN_0bdff300`
sets `(0, COLOROP, 5)`), i.e. its textures' alpha is on a 0..0x80 scale:
drawn with a plain modulate they came out half transparent (seen
2026-10-29), so the patch uses MODULATE2X with a neutral 0x80 diffuse
colour and a diffuse alpha of 0xff × the `Opacity` setting (the doubling
has to lift a 0x80 texel to opaque; an 0x80 diffuse alpha cancelled it and
left the icons half transparent again, seen 2026-10-30); a locked point is
dimmed to 0x48 at 60 % of that alpha. `//ffxidb icons style glyph`
falls back to the patch's shapes; so does an unmatched client build.
**First in-game run 2026-10-29:** both signatures matched, all eight map
icons resolved to live textures (`menu    maphp`, `mapsg`, `mapat`,
`ustats`, `anc`, `photobut`; 16-ish px parts). Still to confirm visually:
the corner/UV reading against a live sprite (the first quad of each icon
is in `icons debug`) and the result before the map has been opened in a
session.

## The full-screen map (the stock renderer, resized)

`//ffxidb full` does not draw a second map: it rewrites the stock view
fields every frame so RenderImpl's own map quad is a centred square on
the screen's height, or the `<Full>` `Mask` fraction of it
(`rust/src/full.rs`, `Overlay::apply_full` from the `map_gate` hook at
RenderImpl's start), binds a 1×1 white mask and a 1×1 transparent frame
through the existing texture hooks, and sets the square flag so the dot
clip is a square (the whole quad). Fields and formulas (RenderImpl,
`1007012d..`, and ApplySettings `10071040`):

| what | where | the full map writes |
|---|---|---|
| frame quad top-left | `+0x00`/`+0x04` | centred: `W/2 - side/2`, `H/2 - side/2` with `side = H * Mask` (the `<Full>` `Mask` setting, 1 = the screen's height; 0.5 = half of it; the dot clip, Chebyshev with the square flag, is the quad) |
| pixels per unit | `+0x08` | **unchanged** (the stock renderer sizes every dot, label and the marker by it; a first version raised it and blew them up 7×); instead the map quad size `+0x24`/`+0x28` and the frame size `+0xa0`/`+0xa4` are set to `side / ppu` units (a version that set only `+0x24` drew a 3840 × 280 px strip, 2026-10-29; until 2026-11-01 `side` was `max(W, H)`, the whole screen, with the black border filling the strips the image did not) |
| texture u per screen px | `+0x18` (stock: `(1/512 / zoom) * 0.5`) | `1 / (512 * z)`, `z` = screen px per map px; fit = `min(W, H) / 512` |
| centre | `+0x1c`/`+0x20` | `W/2`, `H/2` |
| view centre (texture units) | `+0xa8`/`+0xac`, stored by RenderImpl at `10070155`/`1007015e` as `mapPos * +0x14` | the `pan` hook (`cave_pan`, jmp at `0x10070166`, displaced `mov eax,[eax]; call [eax+0xc8]`) adds `pan * +0x14` right after the store; the map quad's UV window and every dot use the shifted value |
| screen size | the graphics-info object `info = [[svc]+0](svc)` with `svc = [core+4]` (the text service; LoadMapForZone gets it this way and divides `[info+0x3164]`, the back-buffer width, by `[info+0x316c]`, the UI width, for the UI scale); the height is taken from `[info+0x3168]` (**assumed**; `full debug` prints `info+0x3160..+0x3174`). A first build read these off the core context and got nothing, so the map never resized (2026-10-29) | |
| player marker | drawn last, at the frame's centre computed from `+0x00`/`+0x04` + `ppu * frame/2`, rotated by the player entity's heading (`+0x18`), scaled by `ppu` | the frame-texture bind (`tramp_frame`, after the frame quad's vertices and before the marker) moves `+0x00`/`+0x04` by `-pan * z` so the marker lands on the player; the render tail writes the view back. The points of interest are drawn from the same bind, so they come out under the marker (drawn from the render tail, after RenderImpl, they covered it, 2026-11-15; see "Drawing order" below) |

RenderImpl samples the map texture with `D3DTADDRESS_BORDER` on both
axes and an opaque black border colour (`SetTextureStageState(0, 13/14,
4)` and `(0, 15, 0xff000000)` at `100704bd..100704e3`), and takes the
quad's alpha from the diffuse alone (stage 0 `ALPHAOP = SELECTARG1`,
`ALPHAARG1 = DIFFUSE`; stage 1 modulates it by the mask), so the quad
outside the 512 px image is solid black. While the full map is on, the
mask bind (`engine.rs` `full_map_blend`, the last call before the quad
is drawn) sets the border colour to `0` and uses the texture's alpha to
tell the image from the border: stage 0 `ALPHAOP = MODULATE4X` with both
arguments `TEXTURE` (`4 × alpha²` saturated: 1 for any alpha of half or
more, 0 at the border), and stage 1 (stock `MODULATE CURRENT, TEXTURE`,
the mask) with `ALPHAARG2 = DIFFUSE` instead, so the opacity byte is
applied after the saturation. A first version modulated the diffuse by
the texture's alpha in stage 0 alone and the map drew at about half the
opacity set: the client's map textures carry `0x80` as their opaque
alpha, like its sprites (seen 2026-11-01). The frame bind puts stage 1's
argument back to the mask; stage 0 the dot drawer re-sets before the
frame quad (drawn, FVF `0x104` without diffuse, with the dot drawer's
states) and RenderImpl sets every state again next frame. The dots are
drawn between the two binds with stage 1 multiplying by their diffuse
alpha, which the stock colours have at `0xff`.

**Drawing order.** RenderImpl's sequence from the dots on: the entity
dots → the range rings / target line (`1006ddb0`) → the frame quad's
vertices → stage 0 set to `SELECTARG1 TEXTURE` for colour and alpha
(`SetTextureStageState(0, 1/2/4/5, 2)`) → **the frame-texture bind**
(`tramp_frame`) → `SetFVF(0x104)` → the frame quad → the player marker
(its texture at `+0x1e4`, the same FVF and stage states) → return into
the `co_render` tail. The patch draws its points of interest from the
bind, so they lie under the frame line like the dots and under the
marker, and then puts stage 0 back to the four states above
(`engine.rs` `frame_quad_states`): its draw helpers leave stage 0
modulating by the diffuse, and the frame quad's vertices carry none, so
without the reset the frame would draw doubled. The FVF and the texture
need no care, RenderImpl sets both right after the bind. The patch's
vertices carry the stock z of 0.5 (`offsets::device::STOCK_Z`): the
depth test is on and the plugin never turns it off, so a first version
at z 0 wrote 0 into the depth buffer under every icon's square and the
marker, drawn after at 0.5, failed the test there. The square includes
the sprite part's transparent padding, so the marker came out cut off
along a straight edge above the visible book with the map showing
through the gap (screenshot of 2026-11-15; it looked like the icon was
drawn on top, which the disassembly ruled out). The tracking
marker stays at the tail: pinned, it sits on the frame line and would
hide under it. Until 2026-11-15 the icons were drawn from the tail too,
over the player marker, which went missing under a book or a crystal.

The view centre is kept as a map position (`full.rs` `Full::center`),
pinned: RenderImpl centres on the player every frame, and the `pan` hook
moves the centre from there to the pinned point (the difference, map px,
is kept as `Full::pan` for the frame bind to undo under the marker). A
first version kept the offset from the player instead, so the view
walked with the player (2026-11-01). It opens centred on the map image
(so at the fit zoom the whole map sits top-to-bottom, centred
horizontally); `full center` returns there, `full player` puts the
player at the centre once. The frame is kept on the image as the game's
own map keeps its window (`Full::constrain`, after every pan and zoom
and at `apply_full` each frame): the zoom no less than `min_zoom(side)`
= frame side / 512, the centre within half the frame (map px) of the
image's edges, so no gap shows inside the frame (2026-11-01; before,
the border past the image showed through, transparent). The stock
view is saved on entry and written back on exit (`//ffxidb full off`,
unload); a stock `pos`/`scale`/`zoom` command issued while the full map
is on is overwritten each frame and not reflected in the saved copy.

**Mouse.** `FfxiDB::MouseImpl` (`10071a30`) is thiscall `(this, kind,
delta, flag, x, y)`, `ret 0x14`, where kind 0 = move, 1 = left down, 2 =
left up, 10 = wheel; it stores `x`/`y` at `+0xbc`/`+0xc0` first, then
drags the window (`SetPosition`, which with its save flag writes the X/Y
settings) and rescales on Ctrl+wheel through the Scale setting. Both
would corrupt the saved settings while the full map is on, so the
`mouse` hook (`cave_mouse`, jmp at the entry, displaced `push ebx; mov
ebx,esp; sub esp,8`) hands every event to the Rust side first: with the
full map on, a left drag pans (`pan -= delta / z`), the wheel zooms about
the pointer (`z *= 1.15^notches`, the map point under the pointer kept
still), both as far as the frame stays on the image, the consumed event is answered "handled" (`al = 1`, as the stock
does) without the stock handler, and the pointer position is stored by
the patch so hover labels and pointer coordinates keep working. The
`delta` argument's scale is unverified (treated as notches of 120, or
±1 when smaller).

**Naming the points of interest.** The stock hover labels name only the
entity dots; the patch's icons are its own quads, so the point-of-interest
pass (`Overlay::pois`) hit-tests them against the stored pointer while the
full map is on: the nearest icon whose square (its half size plus
`ICON_HOVER_SLACK_PX`, Chebyshev) holds the pointer is kept in
`IconsLast::hover`, and the coordinate label, which follows the pointer
on the full map, leads with the kind's name (`Overlay::hover_text`, the
client's own label table names, "(locked)" when the game shows the point
as unavailable). The test runs before the blink skip, so a locked
point's name holds while its icon blinks. Entries carry no destination,
so a zone line is named `ZoneChange`, not where it leads.

**Naming the entity dots.** The stock dot + label drawer (`1006e6e0`,
thiscall `(colour, kind, &name, x, y)`, the name a `std::string` the
caller builds from the entity's `+0x7c`) hit-tests the pointer (`+0xbc`/
`+0xc0`) against each dot it draws: within `(+0x48 + 4) / 2 * ppu` it
shows the shared label element (`+0x94`, which RenderImpl hides as its
first act every frame) with the name, in the dot's colour, at `(mouseX -
w/2, mouseY - h - 5)` in raw screen px, which the element takes as UI
units, so the label drifts at any uiscale but 1. The `hover` hook
(`cave_hover`, jmp at `0x1006eaff`, the first instruction of that branch,
displaced `mov eax,[edi+0x94]`; `edi` = this, `ebx` = the colour, the
name's `std::string` at `[esp+0x48]`, where the prologue copied the third
argument) hands the name to the Rust side (`Overlay::hover_entity`,
2026-11-01): with the full map on it is kept for the frame
(`Overlay::entity_hover`, cleared in `map_gate` before the dots) and the
pointer label leads with it, and the cave jumps past the stock label
(`R_hover_skip` = `0x1006ec09`, its closing `SetRenderState`), which stays
hidden; with it off the branch runs as stock, so the minimap's own hover
label is unchanged. Several dots under the pointer: the last drawn wins,
as in the stock. The stock radius (the dot's own plus two units) is too
exact a target, so the `radius` hook (`cave_radius`, jmp at `0x1006eaed`,
displaced `mulss xmm1,[edi+8]`, the scaling of that radius by the pixels
per unit) multiplies it by `hover_grow` (2.0, cave data) before the
compare, on the minimap and the full map alike (2026-11-01). The icons'
own slack is `ICON_HOVER_SLACK_PX`.

**Keyboard (closing it).** Windower's window-procedure hook (Hook.dll
`10061870`) maps each `WM_KEYDOWN`/`WM_KEYUP` virtual key to a DirectInput
key code (a table at `10083a20` in the 4.7.3-era Hook.dll; not re-derived for 4.7.9.8), builds a flags byte (bits 0..4 the modifier keys,
bit 5 the chat input being active, bit 6 pressed / 0 released) and calls
every plugin's `IPlugin::Key` COM slot (`+0x38`, the thunk `10077ae0`),
which forwards to the thiscall virtual `OnKey` at `+0x78` as `(key, flags,
blocked)` and ORs the returned `al` into the blocked byte. `flags` and
`blocked` are `unsigned char`s: the hook writes each as a byte into a stack
slot (`[ebp-0x1c]`, `[ebp-0x10]`) and pushes the whole dword, so their upper
24 bits are stack leftovers and the Rust side masks them (before the mask,
the garbage read as "already blocked" and Escape never closed the map); a set byte
makes the hook return 1 without the original window procedure. The stock
FfxiDB never overrides `OnKey`, so the patcher's `ptr` hook rewrites the
vtable slot (which already carries a base relocation) to `cave_key` →
`key(plugin, key, flags, blocked)`. With the full map on, the `<Full>`
`CloseKey` (DirectInput code, default 1 = Escape, 0 = none) closes it and
is reported blocked, press and release both; everything else passes.
`full keys` prints the events as they arrive. Whether a key blocked here
is also withheld from the game's DirectInput reads is **unverified**
(2026-10-30).

**Gamepad (closing it).** Windower hands plugins no pad events, so the
game's own pad state is read (`rust/src/pad.rs`, client of 2026-10-30,
image base `0bce0000`). The pad poll `FUN_0bce5a40` (called from the
per-frame input routine `0bcf1a00`) reads XInput through the pointers
`0c136550..58` (`XInputGetState_` etc., loaded by `0bce8e10`) or
DirectInput, and maps raw buttons to *logical* buttons through the tables
`padsin000` builds (`0bce5130`: 32 tokens, token `p` assigns a raw button
to logical index `order[p]` with `order` at `0c02f930` = `8 9 14 13 10 3 1
0 2 16 25 26 15 23 24 22 21 19 20 18 17 6 7 5 4 12 31..36`; per raw button
a 64-bit mask `1 << index` at `0c135c48`). The result lands in the input
object `[0c1c1d44]`: `+0x220` held (u64), `+0x228` presses this poll
(consumed by menus through the accessors), `+0x238` presses with
auto-repeat (timer `+0x248`), `+0x230` releases, `+0x250..+0x253` the
sticks; bits 4..7 are stick directions, buttons start at bit 8. One
accessor per logical bit (`0be00d70`..`0be020a0`, mode switch 0 = `+0x238`,
1 = `+0x228`, 4 = `+0x220`, ...; `0be01db0` is the direction one) embeds the
object pointer, which is how it is found (`offsets::pad::ACCESSOR_SIG`,
22 matches that must agree). Bits 9 and 13 are the two held with a
direction for macros (`0be028f0..`), so the padsin order is not
confirm-cancel-first; **which bit is the game's cancel is not known
statically**, and the logical mask is no longer what the cancel button
is read from: `full cancelbutton <name>` (saved in `<Full>`, default
none) takes a raw XInput button by the same names as `HoldButton`, and
`full pad` prints the names as they are pressed (it installs the
intercept below without capturing, `Host::pad_listen`). Presses are the
raw buttons' rising edges frame to frame (`Overlay::pad_tick`, from
`map_gate`); the first state the intercept reports seeds rather than
counts, so a button already down when the map opens is not a press. A
first version used the logical bit index (`full cancelbutton 3`); such
a saved value fails to parse and leaves the default. The game has acted
on the press by then, so it is not blocked (with no menu open, cancel
drops the target). With a DirectInput pad (no intercept) there is no
cancel button.

**Gamepad (panning and zooming).** The game's own map pans with the left
stick and zooms with the right, so the full map does too
(`Overlay::stick_tick`, from `map_gate`: left stick = the map slides the
way the stick points, as a drag does, `PAD_PAN_PX_PER_S` screen px per
second at full deflection (so the view centre moves the other way), right stick's
vertical axis = zoom by `PAD_ZOOM_PER_S` per second about the screen
centre, a radial dead zone of `PAD_DEADZONE`, frame time from
`GetTickCount` capped at `PAD_MAX_DT_MS`), but only as a chord: while the
`<Full>` `HoldButton` (a raw XInput `wButtons` bit, `pad::XINPUT_BUTTONS`
by name, the right bumper by default, `none` = always) is down. The
intercept (`xhook::filter`) then zeroes the thumbs and clears the hold
button's bit in the state the game sees; with the button up it changes
nothing, so the sticks walk and turn as usual under the open map. The
button is only visible through the intercept, so with a DirectInput pad
(no XInput wrapper) and a hold button set the sticks are left alone.
`full holdbutton` while the map is open re-applies the chord at once.
The sticks are read, and kept from the game, through its XInput call: the pad poll (`0bce5a40`) gets the
pad from the game's own XInput wrapper (`xinputdll.dll`, loaded by
`0bce8e10`, which `GetProcAddress`es `XInputGetState_`, `XInputSetState_`
and `XInputEnable_` into `.data 0c136550..58`) via the thunk `0bce8ea0`:
`push state; push user; call [0c136550]; add esp,8` (cdecl, a standard
16-byte `XINPUT_STATE`: buttons `+4`, triggers `+6`/`+7`, thumbs `+8..+0xf`
as i16 left x, left y, right x, right y). While the full map is on the
plugin points that slot at its own `xhook::get_state`, which calls the
original, keeps the thumbs, and zeroes them in the game's copy (so the
character does not walk and the camera does not turn); buttons pass
through, and are kept for the cancel and hold buttons.
`offsets::pad::XINPUT_LOADER_SIG` finds the slot from the loader (the
match whose pushed name is `XInputGetState_`); the slot is restored on
unload and when the game has no XInput wrapper loaded (DirectInput pads)
nothing is installed and the sticks fall back to the input object's bytes
`+0x250..+0x253` (axis order and sign **unverified**: the raw axes are
assigned to the logical sticks through the pad configuration, `bce641b..`;
with that fallback the sticks also still reach the game). After the
XInput thumbs the poll scales each by 127/32768 into the raw-axis slots
`[pad+0xa44..+0xa54]` (`bce6f45..`), applies the configuration, a radial
dead zone of about 98 (`bce6753`), and stores value + 0x80 as bytes
(`bce67eb..`). Built 2026-10-30, not yet run in game.

**Pointer-mode idle fade.** On either map the overlay is hidden from the
frame pointer mode is entered until the stored pointer position (`+0xbc`)
changes, then fades out after `POINTER_IDLE_MS` without a change over
`POINTER_FADE_MS`, by re-setting the element's text and background colours
with their alpha scaled (`el_set_colors`; the setters mark the re-rasterize
flag, so the colour is only pushed when the alpha byte changes). Time comes
from `GetTickCount`. `ApplySettings` pushes the unscaled colours again, so
the overlay forgets its applied alpha there and re-applies it next frame.

## Hook.dll text elements (Hook.dll 4.7.9.8, md5 `80fd0105c1eaea3221dfd9b8bee947dd`)

The element object behind the vtable above lives in Hook.dll (vtable at RVA
`0x1871d4`; the interface pointer *is* the object, vtable at `+0`). Relevant
fields and routines, from the decompiled `Hook.dll`:

| what | where | notes |
|---|---|---|
| alive | `+0x1c` byte | 0 after Delete; the manager's update pass compacts dead entries out |
| visible (requested) | `+0x30` byte | set by SetVisible (`10077ce0`), which also marks both dirty flags |
| bg visible (requested) | `+0x35` byte | |
| text | `+0x38` std::string | SetText (`10077d40`) compares and only dirties on change |
| location | `+0x50`/`+0x54` floats | SetLocation (`10078000`) compares, dirties `+0xe0` only |
| fixed size | `+0x58`/`+0x5c` | `< 0` = auto (text size) |
| borders | `+0x84` L, `+0x88` T, `+0x8c` R, `+0x90` B floats | SetBgBorderSize sets them |
| right-justified | `+0x94`/`+0x98` | 0 = location is the top-left |
| element mutex | `+0xb0` | locked by every method |
| dirty | `+0xe0` byte | anything changed → update rebuilds vertices |
| re-rasterize | `+0xe1` byte | text/font/colour/visibility changed → GDI+ raster + new texture |
| draw-visible / draw-bg | `+0xe2` / `+0xe3` bytes | **what the draw routine checks**; copied from `+0x30`/`+0x35` at the end of each update |
| text size | `+0xe4`/`+0xe8` floats | rasterized text width/height (0 while invisible) |
| text quad / bg quad | `+0x10c` / `+0x17c` | 4 × 0x1c-byte XYZRHW+diffuse+uv vertices |
| device | `+0x20` | the same device wrapper layout FFXIDB uses at `this+0xd8` |
| update | `FUN_100789e0` thiscall(ecx=el) | returns at once unless `+0xe0`; rasterizes when `+0xe1`; rebuilds both quads; sets `+0xe2/+0xe3` |
| draw | `FUN_10079710` thiscall(ecx=el) | requires `+0xe2 && +0x1c`; sets its own FVF/render/texture-stage states; bg quad then text quad via device `0x120` DrawPrimitiveUP |

Geometry (no right-justify): bg box from `(X, Y)` to `(X + textW + L + R,
Y + textH + T + B)`, text quad at `(X + L, Y + T)`; both with the `-0.5`
pixel-centre offset. GetExtents (`10078420`) returns the bg box size,
GetSize (`100784c0`) the text size plus `T + B` on both axes.

Per-frame order (device wrapper `1005e5c0` → `1005ee30`, then `1005e640` →
`1005f080`): plugins' `OnUpdate` → text manager update pass (`10076fe0`:
compact the list, then update every element) → … → text draw pass (every
element's draw, under the manager mutex) → **plugins' `OnRender`** → console /
FPS elements. This is why a plugin quad covers text objects, and why the
coordinate overlay drives the update and draw routines itself from the tail of
`RenderImpl` and clears `+0xe2` afterwards (see `co_render`). Hook.dll is
relocated at load and updated by Windower, so `hookdll.rs` takes its base
from `GetModuleHandleW("Hook.dll")`, requires the element's vtable to lie in
that image with its `SetLocation` slot (`+0x28`) pointing at that routine's
known head, and finds the update and draw routines by signature
(`offsets::text::*_SIG`, cut from 4.7.9.8: `078000`, `0789e0`, `079710`;
4.7.3-era Hook.dll had them 0x30 earlier).

The engine default font object `"Consolas"` was the static at `0x100c5b60` in v1.2.3.14 (`0x100c4b60` by the `.data` shift in 1.2.3.17; not re-derived).

## Settings (`plugins/settings/FFXIDB.xml`)

Stock keys (per-character sections override `global`): `X`, `Y`, `Opacity`,
`ShowPC`/`ColorPC`, `ShowNPC`/`ColorNPC`, `ShowMob`/`ColorMob`,
`ShowMarker`/`ColorMarker`, `ShowTargetLine`, `Ranges`, `Scale`, `ZoomDefault`.

Getters (all thiscall on the node returned by `FUN_100145c0(tree, &key)`, where
`tree = *(this+0x230) + 0xb8` is the settings tree inside the core context, **not**
the plugin object; stock code does `mov ecx,[esi+0x230]; add ecx,0xb8` before
every call, and passing `this` crashes on `**(this+0x40)`):
`FUN_10026080` → bool, `FUN_10025db0` → int, color via extracting the node string
then `ParseColor`. The value string of a node is the `std::string` at
`node+0x20`, or at `node+0x50` when the byte at `node+4` is set (per-character
override present). Missing keys yield an empty node: int → 0, bool → false.

The patch adds `Square` (bool, flat, read through the stock getter) and a
nested `<Coords>` block that the stock tree cannot hold:

```xml
<Coords>
  <Enabled>false</Enabled>
  <Font>Consolas</Font>
  <FontSize>12</FontSize>
  <TextColor>#FFFFFFFF</TextColor>
  <BackgroundColor>#A0202020</BackgroundColor>
  <X>0</X>
  <Y>0</Y>
  <VAlign>bottom</VAlign>
  <HAlign>center</HAlign>
  <HideOnMap>true</HideOnMap>
  <FollowOnMap>true</FollowOnMap>
  <MapX>0</MapX>
  <MapY>0</MapY>
  <MapW>0</MapW>
  <MapH>0</MapH>
</Coords>
```

### How the file is read and written (and why the block needs hooks)

The tree is a flat case-insensitive map (red-black tree at `tree+0x40`, key
`std::string` at map-node `+0x10`, value record at `+0x28`). A value record is
`{parent, modified byte, name, global value, comment, character value, flag}`
with the four `std::string`s at `+0x08/+0x20/+0x38/+0x50` — no children.

- **Load**: `WindowerPlugin::LoadSettingsFile` calls the section loader
  `FUN_1003ac00(thiscall tree, TiXmlElement* section)` once for `global` and
  once for the character section. For each child node it keeps comments
  (type 2) and, for elements (type 1), **only those whose first child is a
  text node** (`vtbl+0x30` ToText) — `<Coords><Enabled>…` has an element as
  first child and is silently skipped. `co_load_hook` (jmp at `0x1003ac6b`,
  with `edi` = element, `esi` = node) consumes any element named `Coords`
  there: each child element with a text child is applied through the same
  setters the command uses, a bare text child (`<Coords>true</Coords>`, the
  old flat key) is read as `Enabled`, then it jumps to the next-sibling path
  (`0x1003ad9d`). Everything else re-runs the displaced instructions.
- **Save**: there are two writers. `FUN_10023d70(key)` (called by the stock
  setters after every `//ffxidb` command) and `FUN_10023870` (the full
  rewrite behind `//ffxidb save`): load the file into a `TiXmlDocument`,
  delete every child of `<settings>`, recreate `<global>` and the character
  sections from the tree, save. Foreign elements do not survive, so
  `cave_save` (call at `0x10023982`, right after `<global>` is created and
  its `TiXmlElement*` lands in `eax`/`[ebp-0x244]`) appends the `<Coords>`
  block from the cave's globals, and the coords command persists by calling
  `FUN_10023870(thiscall tree)` — the same call `//ffxidb save` makes.
- **TinyXML from the cave** (copied from how `FUN_10023870` writes
  `global`): build a stack temp, `InsertEndChild` clones it, destroy the
  temp. `FUN_10075360(thiscall temp, const char*)` TiXmlElement temp (0x8c
  bytes); `FUN_10013950(thiscall temp, const char*)` is the **TiXmlComment**
  ctor (vftable `0x100af18c`, type 2) — there is no TiXmlText ctor in the
  image, the stock save fills a TiXmlText temp inline (vftable `0x100af01c`,
  type 4, 0x44 bytes with a cdata flag at `+0x40`). The cave builds the
  comment temp and re-types it (vftable, `+0x14 = 4`, `+0x40 = 0`) before
  inserting, because `InsertEndChild` clones through the virtual `Clone()`;
  the first version skipped this and wrote every value as `<!--…-->`, which
  the loader then read as empty. `FUN_10075600(thiscall parent, const
  TiXmlNode*)` InsertEndChild → new node, `vtbl+0x14` ToElement. Destroy an
  element temp with the vftable reset to `0x100b62c4` then `FUN_10074e00`
  (element part), `FUN_1003a2f0` on `temp+0x40` (attribute set),
  `FUN_100756d0` (node part); a text temp with `FUN_100756d0`. TiXmlNode
  layout: `+0x14` type (1 element, 2 comment, 4 text), `+0x18` first child,
  `+0x20` value `std::string`, `+0x3c` next sibling.

The patch also writes a second block, `<Track>` (`Enabled` false, `Color`
`#FFFF2020`, `Size` 8), a third, `<Icons>` (`Enabled` false, `Size` 5,
`ShowLocked` true, `ShowExits` true, `Style` game, `Opacity` 100, `Blink`
true, `ZoomCurve` 0.75, `ShrinkCurve` 0.35), and a fourth, `<Full>`
(`Zoom` 0 = fit, `CloseKey`, `CancelButton`, `Opacity` 100 while the
player stands, `HoldButton`, `IconSize`, `Mask`, `MovingOpacity` 50 while
they walk), read and written by the same hooks (`xml.rs`
`load_element` / `write_blocks`).

Flat keys the cave used before the block (`Coords`, `FontSize`, `TextColor`,
`BackgroundColor`, `Font`, `CoordX`, `CoordY`) are no longer read; a flat
`<Coords>true</Coords>` still enables the overlay and is rewritten nested on
the next save.

## Console output and help text

Plugin → chat: `core = [this+0x230]`, `service = [core+8]`, then
`push text; push service; call [vtbl+0xc]` (stdcall, callee cleans). That is
what the stock code does for `FFXIDB: Invalid Color {}` (`0x1006a750`) and
`FFXIDB map error` (`0x1006dc5f`). `co_print` wraps it.

The `//ffxidb` help text is a 0x43f-byte string at `.rdata 0x100ac5f8`,
copied into a `std::string` with a fixed `mov ecx,0x10f; rep movsd; movsw;
movsb` at two sites: `OnLoad` (`0x100697d8`, registered with the core through
`FUN_10024120`) and the help getter `FUN_1006f670`. The patcher repoints the
`mov esi, imm32` at both sites to the cave's `co_help` (the imm32 already
carries a base relocation, which now relocates the cave address) and rewrites
the four length constants per site; the cave pads the text so its length stays
3 mod 4 for the `movsw`/`movsb` tail.

The command dispatcher `FUN_1006f6e0(thiscall this, vector<std::string>*
tokens)` keeps `this` at `[ebp-0x2c]`, `&tokens` at `[ebp-0x34]` and the
token count at `[ebp-0x30]`; tokens are 0x18-byte MSVC SSO strings, token 0
is the sub-command (the `ffxidb` word is already stripped). `ebx` is not saved
by its prologue, so cave code reached from it must preserve `ebx`.

## Statically-linked libraries (not plugin logic)

nlohmann::json 3.12.0, TinyXML (`TiXml*`), `{fmt}`-style formatting, MSVC CRT/STL.
~2,900 functions total; the plugin's own code is the ~60 named ones plus helpers.

## Signatures (how the patch finds all of the above at run time)

Since 2026-11-11 nothing the build uses is an address: the patcher locates
its sites and `ffxidb_rs.dll` its routines by byte signature, exactly once
each ([patching.md](patching.md), "Signatures"). The signatures were cut
from 1.2.3.17 with `tools/analysis/sigs.py` (rel32s and image addresses
wildcarded) and fit 1.2.3.14 as well, whose hooked code is byte-identical
(2026-11-13: `cave_save`'s signature had kept the first byte of a trailing
`call rel32`, so it missed 1.2.3.14 until that byte was wildcarded too; a
signature that ends inside a rel32 or an image address must end in `??`):

| what | where the table is | found by |
|---|---|---|
| 15 hook sites | `patch_ffxidb.py` `HOOK_SITES` | signature starting with the displaced instructions, 40 bytes (the dot clip: its 44-byte window) |
| the OnKey vtable slot | `VTABLE_HOOK` | `.?AVFfxiDB@@` RTTI → vftable, slot `+0x78` holding `xor al,al; ret 0xc` |
| 10 cave return addresses | `RETURNS` | after a hook's replaced bytes, a displaced branch's target, or (the dispatcher epilogue) a signature of its own |
| 2 import slots | `IMPORTS` | the PE import directory |
| the help text and its 10 constants | `HELP_MARKER` | the string by its first line; the two code references; the length constants around each by value |
| 14 stock routines | `rust/src/offsets.rs` `stock::ROUTINES` | 40-byte heads (`set_bool` 96, `xml_comment_ctor` 128: MSVC gives sibling constructors the same first 80 bytes) |
| 2 TinyXML vftables | `stock::VT_*_RTTI` | RTTI, as the vtable hook |
| Hook.dll's 3 element routines | `offsets::text::*_SIG` | `SetLocation` checked where the vtable slot points; update and draw by unique match |

Re-cutting one: find the routine in a fresh decompile (its strings, callers
and the descriptions above), take `sigs.py <dll> <va> 40`, lengthen until
it matches once, paste it with its 1.2.3.17-style address in the comment.
`//ffxidb stock` prints what the Rust side resolved; the patcher prints its
sites.

## The 1.2.3.17 port (2026-11-11)

Windower installed FFXIDB 1.2.3.17 (md5 `06ac62fec291e6a4c3b6939731287363`)
and Hook.dll 4.7.9.8 (md5 `80fd0105c1eaea3221dfd9b8bee947dd`); this file,
the name map and the patch had described 1.2.3.14. Every hooked instruction
and every routine the patch calls is byte-identical in 1.2.3.17, only moved;
the port was a pure address shift, which is what prompted the signatures.
What moved, by region (new = old + shift):

| region (1.2.3.14 addresses) | shift | examples |
|---|---|---|
| `TiXmlComment` ctor .. `~FfxiDB` (`13990`..`149d0`) | −0x40 | `SETTINGS_NODE` 14600 → 145c0 |
| map records / saver (`225d0`..`239e2`, `23dd0`, `24180`) | −0x60 | `cave_save` 239e2 → 23982 |
| settings getters/setters (`25f90`..`262d0`) | −0x250 | `GET_BOOL` 262d0 → 26080, `SET_BOOL` 26170 → 25f20 |
| `ThreadProc` (`2ad00`) | −0x320 | → 2a9e0 |
| settings loader, `~TiXmlAttributeSet` (`3aa70`..`3b7f0`) | −0x780 | `co_load_hook` 3b3eb → 3ac6b |
| `operator new/delete`, sprites, `CreateInstance`, `OnLoad`..`OnIncomingPacket`, `FfxiDB::FfxiDB`, `ParseColor` (`43280`..`6b1f0`) | −0xc00 | `cave_unload` 6a476 → 69876 |
| `SetOpacity` .. the whole minimap (`6bd00`..`76040`), TinyXML (`74e00`..), `WindowerPlugin` virtuals, `IPlugin` slots 11..16 | −0xb10 | `RenderImpl` 70b90 → 70080, `OnKey` default 777c0 → 76cb0 |
| `IPlugin` slots 0..10 (`78870`..`78a50`) | −0xa80 | `Initialize` 78940 → 77ec0 |
| `.rdata` (vtables, help text, IAT) | −0x1000 | FfxiDB vftable b54c4 → b44c4; TiXmlElement vftable b7294 → b62c4 (−0xfd0) |
| `.data` | −0x1000 (section) | |

So 1.2.3.17 removed about 0xc00 bytes before `OnLoad` (0x40 + 0x20 + 0x1f0
+ 0xd0 + 0x460 + 0x480, in those gaps), added 0xf0 between `ParseColor`
and `SetOpacity`, and 0x90 in the `IPlugin::IncomingPacket` thunk (503 →
647 bytes); no plugin logic the patch touches changed. The vtable layout,
the object layout (`0x390` bytes, `+0x383` still padding) and the settings
code are the same. Hook.dll 4.7.9.8: the text object's vtable is at
`+0x1871d4` (was `+0x1861c4`) and its routines 0x30 later; the device
wrapper's per-frame routines and the window-procedure hook 0x10 later;
`PluginManager::LoadPlugin` at `1006eba0`. The old numbers are in the git
history before this date (commit `e47b4b8` is the last 1.2.3.14 state).
