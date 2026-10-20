# FFXIDB internals (reverse-engineering reference)

Facts recovered from FFXIDB.dll **v1.2.3.14** and Hook.dll, for continuing work.
Addresses are the DLL's preferred VA (`0x10000000` base). Regenerate the readable
C with [decompiling.md](decompiling.md); this file is the map to it.

There is no source — the Windower `Plugins` GitHub repo is private — and the
plugin's PDB path (`D:\a\Plugins\Plugins\...`) confirms it. Everything below was
read out of the binary.

## Plugin SDK (how Windower loads the plugin)

The DLL exports `CreateInstance` and `GetInterfaceVersion` (must return
`0x04070300` = 4.7.3.0). Hook.dll's `PluginManager::LoadPlugin` (`Hook.dll` @
`1006eb70`) does `LoadLibraryW` → version check → `CreateInstance`, then drives
the object through a **stdcall COM-style vtable** (`this` passed on the stack)
whose slots forward to **thiscall virtuals** that the plugin overrides. Both
vtables live in the plugin.

`CreateInstance` (@`10069dc0`) allocates `0x390` bytes and runs `FfxiDB::FfxiDB`
(@`1006aff0`). The `WindowerPlugin` base is `0x144` bytes; FfxiDB's own fields
follow.

### FfxiDB virtual overrides

| virtual slot | FfxiDB override | what it does |
|---|---|---|
| OnLoad `+0x48` | `1006a670` | build default settings, then `LoadMapForZone` |
| OnUnload `+0x4c` | `1006a470` | delete the map label text element |
| OnUpdate `+0x54` | `UpdateImpl` `100716b0` | per-frame: track zone/map, reload on change |
| OnRender `+0x58` | `RenderImpl` `10070b90` | draw the minimap |
| OnCommand `+0x5c` | `1006a1a0` | `//ffxidb …` parser (dispatch in `100701f0`) |
| OnIncomingPacket `+0x6c` | `1006a4a0` | zone-in (0x0A) / logout (0x0B) handling |
| OnMouse `+0x74` | `MouseImpl` `10072540` | drag to move, Ctrl+wheel to rescale |
| OnSettingsLoaded `+0x84` | `ApplySettings` `10071b50` | re-read all settings |

`Initialize` runs OnLoad, then `LoadSettingsFile`, then OnSettingsLoaded — so the
map loads (and textures/label are created) **before** settings are applied.

## Key functions

| addr | name | notes |
|---|---|---|
| `100729e0` (+`100735e1`) | `LoadMapForZone` (+ `_tail`) | resolve `plugins/FFXIDB/map/...`, read `scales.json`/`scaling.json`/`zoom.json`, build the map texture + the `__FFXIDB_MAP_LABEL__` text element |
| `100774d0` | `FindGameSignatures` | pattern-scan `FFXiMain.dll` for MobArray/TargetArray/ChatInput/Server → `this+0x10..0x38` |
| `10070b90` | `RenderImpl` | draws map quad (stage0 map tex, stage1 mask), ring frame, entities, ranges, target line, cursor |
| `1006f1f0` | dot + label drawer | draws one entity dot and (re)uses the text element; circular clip |
| `1006e140` | per-entity placement | world→map transform for a dot |
| `1006ddb0` | range rings | circular outlines |
| `10022620` | entity → map coords | `mapX = scale*worldZ/5 - offX`, `mapY = scale*(-worldX)/5 - offY` |
| `100225d0` | map record lookup | per-(zone,submap) 14-byte record: scale `+5`, offsetX `+10`, offsetY `+12` |
| `1006b1f0` | `ParseColor` | thiscall(this, `std::string*` "#AARRGGBB", int default) → ARGB |

## Object fields (offsets from `this`)

| offset | meaning |
|---|---|
| `+0x00`/`+0x04` | minimap X / Y (screen) |
| `+0x08` | pixels-per-unit |
| `+0x1c`/`+0x20` | minimap center X / Y (screen) |
| `+0x24` | map diameter (units); clip radius = `+0x24 * +0x08 * 0.5` |
| `+0x10..+0x38` | game pointers from `FindGameSignatures` |
| `+0x94` | map-name text element |
| `+0xa8`/`+0xac` | **player map coordinates** (used to center the map) |
| `+0xd8` | the Direct3D-ish device wrapper (draws primitives) |
| `+0xdc` | circular mask sprite (11-dword struct) |
| `+0x108` | ring frame sprite |
| `+0x160`/`+0x18c`/`+0x1b8`/`+0x1e4` | dot sprites (res 104/105/106/103) |
| `+0x210` | texture factory `{[0]=factory, [8]=device, vtbl+0x38/+0x40}` |
| `+0x230` | core/render context (also reaches the text manager) |
| `+0x239`/`+0x23a` | zone-changed / map-ready flags |
| `+0x383` | **square-mode flag** (added by the patch; was unused padding) |

Each sprite is a 44-byte (`0x2c`) struct; its dword[0] is the texture bound via
`SetTexture`.

## Device (at `this+0xd8`) methods

Called as `method(... args ..., device)` stdcall via `[vtable + idx]`:

| idx | method |
|---|---|
| `0xf4` | SetTexture(stage, tex) / SetRenderState |
| `0xfc` | SetTextureStageState(stage, type, value) |
| `0x120` | DrawPrimitiveUP(primtype, count, verts, stride) |
| `0x130` | SetFVF(fvf) |

FVFs seen: `0x44` (XYZRHW|DIFFUSE, stride `0x14`) for colored lines/quads; `0x144`
(adds TEX1, stride `0x1c`) for dots; `0x344` for the textured map quad.

## Text element API (the overlay's basis)

Created via the text manager at `*(this+0x230)`: `service = *( *(this+0x230) + 4 )`,
`collection = service->vtbl[0x10](service)`, `element = collection->vtbl[0](name)`.
The map label does exactly this with `"__FFXIDB_MAP_LABEL__"` in `LoadMapForZone`.

Element methods are **stdcall with the element pushed last**
(`SetX(args..., element)` via `call [element_vtable + idx]`):

| idx | method |
|---|---|
| `0x00` | SetText(element, `char*`) — takes a plain C string |
| `0x04` | SetVisible(element, int) |
| `0x08` | SetFont(element, 2, `&fontStringObject`) |
| `0x10` | SetSize(element, float) |
| `0x14` | SetWeight(element, int) e.g. 400/700 |
| `0x18` | SetColor(element, a, r, g, b) |
| `0x20` | second color (outline/shadow) |
| `0x34` | SetPosition(element, `&xFloat`, `&yFloat`) |

The engine default font object `"Consolas"` is the static at `0x100c5b60`.

## Settings (`plugins/settings/FFXIDB.xml`)

Stock keys (per-character sections override `global`): `X`, `Y`, `Opacity`,
`ShowPC`/`ColorPC`, `ShowNPC`/`ColorNPC`, `ShowMob`/`ColorMob`,
`ShowMarker`/`ColorMarker`, `ShowTargetLine`, `Ranges`, `Scale`, `ZoomDefault`.

Getters (all thiscall on the node returned by `FUN_10014600(this, &key)`):
`FUN_100262d0` → bool, `FUN_10025f90` → int, color via extracting the node string
then `ParseColor`. The patch adds `Square` (bool) and `Coords` (bool) using these.

## Statically-linked libraries (not plugin logic)

nlohmann::json 3.12.0, TinyXML (`TiXml*`), `{fmt}`-style formatting, MSVC CRT/STL.
~2,900 functions total; the plugin's own code is the ~60 named ones plus helpers.
