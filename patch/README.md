# patch/

The binary patch for FFXIDB.dll v1.2.3.14.

- `cave.asm` — the injected code, in NASM. Defines the labels the hooks target.
- `patch_ffxidb.py` — the PE patcher. Holds the `HOOKS` table (each site's
  original bytes, branch kind, and target label), assembles `cave.asm` at the
  new section's load address, wires the hooks from the symbol map, verifies every
  edit against the exact original bytes, and self-checks the result.
- `make_square_art.py` — generates the square frame + mask PNGs from the stock
  round frame (resource 101; extract it with `tools/analysis/extract_resources.py`).

See ../docs/patching.md to build and apply, and ../docs/plugin-internals.md for
the function/offset/vtable map the cave relies on. The coordinate overlay is
tracked in ../HANDOFF-coords.md.
