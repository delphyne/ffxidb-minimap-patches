# Working in this repo

## Build and install after every change

After any change to `rust/`, `patch/` or the art generator, build and
install the result before reporting back, every time, without being asked:

```sh
tools/install.sh
```

It runs the three build steps (square art if missing, `cargo zigbuild` for
`ffxidb_rs.dll`, `patch_ffxidb.py` for `FFXIDB.dll`) and installs whichever
DLL changed into the Windower plugins directory (the Lumoria flatpak prefix
by default, `PLUGINS_DIR` to override) by copying to a temporary name and
`mv`-ing over the old file, which is safe while the game is running. The
user tests in a live game and reloads with `//reload ffxidb`; tell them
when a reload is needed. Run `(cd rust && cargo fmt && cargo test)` first.

## Other conventions

- Features read the game's own data at run time rather than shipping lists
  that go stale; extracting assets from the user's own files at build time
  is fine, checking binaries or extracted assets in is not.
- No FFXIDB.dll or Hook.dll address is hard-coded: the patcher and
  `ffxidb_rs` find every site and routine by byte signature (docs/patching.md
  "Signatures"). A new hook or routine gets a signature cut with
  `tools/analysis/sigs.py`, unique in the image, with the displaced
  instructions spelled out at the front.
- `docs/plugin-internals.md` records every reverse-engineered address and
  the dead ends with dates; keep it current when a hook or offset changes.
- The README's feature list and `docs/patching.md` are the user-facing docs;
  mention new commands and settings there.
