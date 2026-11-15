# FFXIDB minimap patches

Tooling and documentation for reverse-engineering and patching **FFXIDB**, the
closed-source minimap plugin for Windower 4 (Final Fantasy XI). It adds optional
in-game features to the plugin as a binary patch, since there is no source and
the DLL cannot be rebuilt.

The patch is a **hybrid**: a small assembly shim inside the patched
`FFXIDB.dll` loads a companion `ffxidb_rs.dll` written in Rust and forwards
every hook to it. All feature logic is Rust and unit-tested on the host; the
assembly only moves registers. [docs/architecture.md](docs/architecture.md)
draws the line.

Current features (all **off by default** — a patched plugin looks stock until
enabled):

- **Square minimap mode** — `//ffxidb square`. Complete.
- **Hide on the main map** — the minimap and overlay are skipped while the
  game's full-screen map is open (`//ffxidb coords hideonmap off` to keep
  them). Detected through the game's own menu list; see
  docs/plugin-internals.md "FFXiMain menus".
- **Pointer coordinates on the main map** — while the full-screen map is
  open, the overlay (same font and colours) follows the mouse pointer and
  shows the map pixel and grid cell *under the pointer*, e.g. `(300, 180)
  J-6`. Needs a one-time calibration of where the game draws the map image:
  `//ffxidb coords mapcal <L-N>` with the pointer on the top-left corner of
  grid cell L-N, twice for two cells far apart (or `mapcal` with the
  pointer on your own marker). `//ffxidb coords followonmap off` disables it.
  On either map the label stays hidden until the mouse moves, and fades out
  after five seconds without a move so it does not sit over the map.
  **Work in progress:** the calibration assumes a fixed view, but the
  game's map opens already zoomed and panned and can be re-panned and
  zoomed, so the numbers are only right in the view that was calibrated;
  reading the live view from the game is the next step (HANDOFF-coords.md,
  "NEXT: pointer coordinates").
- **Wide-scan tracking marker** — `//ffxidb track on`. While a wide-scan
  target is being tracked (the game's full-screen map shows a large plus on
  it), the same plus is drawn on the minimap at the target's position; when
  the target is outside the minimap's view the plus is pinned to the map's
  edge in the target's direction, centred on the frame line (circle or
  square to match the frame).
  `//ffxidb track` lists its settings (`enabled`, `color`, `size`),
  `//ffxidb track <setting> <value>` sets one; they persist as a `<Track>`
  block in `settings/FFXIDB.xml`. The game's tracking state is found with the
  byte signature Windower's LuaCore uses, so it follows client updates
  (docs/plugin-internals.md "Wide scan"). **Built 2026-10-22, not yet run in
  game**; `//ffxidb track debug` prints what it resolved and drew.
- **Full-screen map** — `//ffxidb full` (or `fs`) toggles the minimap into
  a full-screen map drawn over everything else: the same renderer, so the
  map image, entity dots, hover labels, ranges, the tracking marker and the
  points of interest all come along, without the ring, and the screen
  outside the map shows the game (the stock renderer fills it with
  black; the full map makes that border transparent). The map is seen
  through a centred square the height of the screen, and the square is
  kept on the map image: panning stops at the image's edges and zooming
  out stops where the image just fills it, like the game's own map, so
  no gap opens inside it; `full mask
  <fraction>` (saved, default 1) shrinks that window apart from the
  zoom, `0.5` being a square half the screen's height, still centred,
  and values above 1 can cover a wide screen again. Drag with
  the mouse to pan, use the wheel to zoom about the pointer; `full zoom+`
  / `zoom-` and `full center` do the same from the keyboard (bind them
  with Windower's `bind`); `full player` puts you at the centre. The view
  stays where it is put as you move, your dot crossing it like on the
  game's own map. It opens showing the whole map (the fit is the
  screen's smaller side, whatever the mask); `full zoom <percent of fit>`
  sets the opening zoom and persists as a `<Full>` block.
  The full map has two opacities (the map and frame quads' alpha, what
  the stock `opacity` sets for the minimap): `full opacity <percent>`
  while you stand still (default 100) and `full movingopacity <percent>`
  while you walk (default 50); when you set off it fades to the moving
  one over about half a second, and when you stop it fades back. Set
  the two equal for a steady map. `full opacity minimap` makes the still
  opacity whatever the minimap's is. Saved as `<Opacity>` (a plain
  percentage or the word `minimap`) and `<MovingOpacity>` in the `<Full>`
  block. `full iconsize <n>` sizes the points
  of interest on the full map apart from the minimap's `icons size`
  (same units and limits, saved as `<IconSize>`).
  The coordinate overlay, when enabled, follows the pointer on it, and
  names what the pointer is over: the entity whose dot it is on (player,
  NPC or monster, by name, as the stock minimap's own hover label does)
  and the point of interest (`Home Point (310, 175)
  I-5`, `Survival Guide (locked) …` for one the game shows as
  unavailable). Three new
  hooks: MouseImpl's entry (the full map owns the mouse while it is on),
  RenderImpl's view-centre store (the pan) and the dot drawer's hover
  branch (the entity's name; the stock label is skipped on the full map,
  where it would drift at any UI scale but 1), plus one that doubles the
  stock's hover radius around a dot, so the pointer need not be exact. Escape closes it (`full
  closekey <DirectInput code>` to change, 0 for none; the plugin's OnKey
  vtable slot is repointed for this), and so can a gamepad button:
  `full cancelbutton <button>` (saved; the same names as `holdbutton`
  below, `b` say, or `none`; `full pad` prints the names as you press
  them). It is seen through the game's XInput call like the bumper, so a
  DirectInput pad cannot close it; a `<CancelButton>` saved by an earlier
  build as a number no longer loads and wants setting again. On a
  gamepad, while the right
  bumper is held, the left stick pans (the map slides the way the stick
  points, as a drag does) and the right stick zooms, like the
  game's own map, and the sticks and the bumper are kept from the game
  (through its XInput call) so the character stays put and the camera
  still; with the bumper up the sticks reach the game as usual. `full
  holdbutton <button|none>` picks the chord button (saved; `rb`, `lb`,
  `a`, `b`, `x`, `y`, `start`, `back`, `lthumb`, `rthumb`, `dpadup`,
  `dpaddown`, `dpadleft`, `dpadright`, or `none` to have the sticks work
  the map whenever it is open). In an area without a map
  it does not open (a chat line says so), and zoning closes it (the map
  is gone while the next zone loads), since the renderer would draw
  nothing while the mouse and gamepad were still held. Verified in game
  2026-10-30 up to the mouse; the key and button closing are built, not
  yet run; the sticks are built, not yet run.
- **Map points of interest** — `//ffxidb icons on`. The icons the game's
  full-screen map shows (home points, telepoints, survival guides,
  waypoints, cavernous maws, Eschan portals, ethereal ingresses, zone lines
  and floor changes) are drawn on the minimap as small glyphs at their map
  positions, read live from the client's own per-zone data through the
  game's resource lookup, so nothing has to be kept up to date. Points the
  game shows as unavailable (an unregistered home point, an unread guide)
  are dimmed and blink like the game's own map draws them (`showlocked
  false` hides them, `blink false` holds them steady); `showexits false`
  hides zone lines and floor changes. `//ffxidb icons` lists its settings
  (`enabled`, `size`, `showlocked`, `showexits`, `style`, `opacity`,
  `blink`, `zoomcurve`, `shrinkcurve`); they persist as an `<Icons>`
  block. `size` is the minimap's; the full-screen map has its own
  (`full iconsize`). Both are the size at 100% zoom (the stock `zoom`
  1.0 on the minimap, the fit on the full map, what `full zoom 100`
  gives); zooming in grows the icons by the zoom to the power
  `zoomcurve` (default 0.75: at 200% icons are 1.68× their size; 0
  keeps them one size, 1 makes them part of the map), and zooming out
  shrinks them by the zoom to the gentler power `shrinkcurve` (default
  0.35: at 50% they are 0.78× their size, at 25% 0.62×), so they stay
  visible on a zoomed-out map. The icons are the client's own art, borrowed at run time from the
  UI sprites the full-screen map draws them with (no files read, nothing
  extracted); `style glyph` uses the patch's simple shapes instead, which
  are also the fallback on an unmatched client build. The icons are drawn
  under the game's own player marker (and under the frame line, like the
  entity dots), so the marker is never hidden by one. **Built 2026-10-23,
  not yet run in game**; `//ffxidb icons debug` prints what it resolved
  and read (docs/plugin-internals.md "Map points of interest", "Map icon
  art").
- **Coordinate overlay** — `//ffxidb coords enabled true`. Shows `(x, y) F-7`
  under the map. `//ffxidb coords` lists its settings (`enabled`, `font`,
  `fontsize`, `textcolor`, `backgroundcolor`, `x`, `y`, `valign`, `halign`, `hideonmap`, `followonmap`, `mapx`, `mapy`, `mapw`, `maph`), `//ffxidb coords
  <setting> <value>` sets one; they persist as a `<Coords>` block in
  `settings/FFXIDB.xml`. See [HANDOFF-coords.md](HANDOFF-coords.md).
- **Which build is running** — `//ffxidb version`. Prints the build stamp
  (time and git revision) of the `ffxidb_rs.dll` the game has loaded, so a
  rebuilt DLL that `//reload ffxidb` did not pick up is told from one it
  did. `tools/install.sh` prints the same stamp when it builds.
- **Build check** — `//ffxidb stock`. Not a feature but the first thing to
  run after a Windower update: prints where the patch found the stock
  routines it calls in this plugin build, and Hook.dll's text-element
  routines, as RVAs. Everything above is located by byte signature at
  patch and load time ([Supported builds](#supported-builds)); when a
  routine cannot be found, the features stay off and the plugin says
  which one, once.

## No binaries here

This repo contains **no game or plugin binaries and no decompiled output**. Those
are copyrighted and/or derivative, and the decompiled C is large and fully
regenerable. You supply your own `FFXIDB.dll` (and, to dig deeper, `Hook.dll` /
`Windower.exe`) from your own Windower 4 install, and the scripts here regenerate
everything from it.

## Layout

```
docs/
  architecture.md     the three layers and the rule for what goes where
  toolchain.md        what to install (Ghidra, NASM, JDK, Python, ILSpy, Rust, zig)
  decompiling.md      regenerate the readable C from your own binaries
  patching.md         build and apply the patch
  plugin-internals.md the reverse-engineered API: functions, offsets, vtables
rust/                 ffxidb_rs.dll: every feature, parser and layout rule
  src/api.rs          the slot table the shim calls (checked against patch/rs_api.inc)
  src/overlay.rs, command.rs, layout.rs, ...   host-independent logic + tests
  src/widescan.rs, sig.rs, marker.rs           the tracking marker: state, signature, geometry
  src/poi.rs, sprites.rs, icons.rs             the game's map points of interest: table fetch, the client's icon art, glyph fallback
  src/full.rs                                  the full-screen map: geometry, pan, zoom, mouse
  src/engine.rs       the only code that dereferences game memory
patch/
  cave.asm            the shim (NASM): loader + hook stubs, no logic
  rs_api.inc          slot offsets the shim uses
  patch_ffxidb.py     the PE patcher (assembles the shim, wires the hooks)
  test_patch_ffxidb.py unit tests for the patcher's relocation/help logic
  make_square_art.py  generates the square frame/mask (+ insets) from the stock round frame
tools/
  decompile.sh        drive Ghidra headless -> decompiled C + indexes
  ghidra/             Ghidra scripts + the recovered function-name maps
  analysis/           helpers: resource extractor, xref/string/vtable tools
  smoke_test.sh       load the built DLL in a 32-bit Wine process
  install.sh          build both DLLs and install them into Windower's plugins/
HANDOFF-coords.md     spec and status notes for the coordinate overlay
```

## Quickstart

1. Install the toolchain: [docs/toolchain.md](docs/toolchain.md).
2. To just build and use the patch: [docs/patching.md](docs/patching.md).
3. To change behavior or add features: regenerate the decompilation
   ([docs/decompiling.md](docs/decompiling.md)), read
   [docs/plugin-internals.md](docs/plugin-internals.md), edit `patch/cave.asm`.

## Supported builds

Nothing targets one plugin build: the patcher finds every site it edits by
byte signature, and `ffxidb_rs.dll` finds the stock routines it calls the
same way at load ([docs/patching.md](docs/patching.md), "Signatures"). The
signatures were cut from FFXIDB.dll **v1.2.3.17** (md5
`06ac62fec291e6a4c3b6939731287363`, what Windower installs as of
2026-11-11) and also fit v1.2.3.14 (md5 `9f2b05108d6ceed113fae1f1f2755498`),
which the patch was developed on; a build that only moves code needs no
change, one that changes a hooked routine is refused by name. The
reverse-engineering notes and the function-name map give 1.2.3.17 addresses.

## Scope and intent

This is interoperability/modding work on a plugin for software you own, for
personal use. It redistributes none of the original binaries or their
decompiled form — only original tooling, documentation, and a byte-level patch
expressed as source.
