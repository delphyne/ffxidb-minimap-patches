# patch/

The binary patch for FFXIDB.dll v1.2.3.17: the part that edits the stock DLL.
Feature code is not here; it is in ../rust (see ../docs/architecture.md).

- `cave.asm` — the shim injected into the DLL, in NASM: finds and loads
  `ffxidb_rs.dll`, and one stub per hook site that forwards to a slot of its
  table and replays the displaced instructions. Also the help text, whose
  address must be known at patch time, and the dot-clip metric (live xmm).
- `rs_api.inc` — the slot offsets and API version. Must match
  `rust/src/api.rs`; `cargo test` checks it.
- `patch_ffxidb.py` — the PE patcher. Holds the `HOOKS` table (each site's
  original bytes, branch kind, and target label), assembles `cave.asm` at the
  new section's load address, wires the hooks from the symbol map, verifies every
  edit against the exact original bytes, and self-checks the result.
- `test_patch_ffxidb.py` — unit tests for the patcher's relocation
  classification and table encoding, the help-length rule and the hook table.
  Run: `python3 -I patch/test_patch_ffxidb.py`.
- `make_square_art.py` — generates the square frame + mask PNGs and the
  measured frame insets from the stock round frame (resource 101; extract it
  with `tools/analysis/extract_resources.py`). The Rust build embeds them.

See ../docs/patching.md to build and apply, and ../docs/plugin-internals.md for
the function/offset/vtable map the shim and `rust/src/offsets.rs` rely on.
