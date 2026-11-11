# Regenerating the decompilation

This project ships the analysis *tooling*, not the decompiled output (which is a
derivative of copyrighted binaries and is large and regenerable). To work on the
plugin you first regenerate the C from your own copy of the binaries.

## Where the binaries come from

From a Windower 4 install (a `pol` / FFXI directory with Windower):

- `plugins/FFXIDB.dll` — the plugin itself (the main target).
- `Hook.dll` — Windower's core; defines the plugin-loading ABI.
- `Windower.exe` — the .NET launcher (only needed to understand updates/injection).

Copy them somewhere outside this repo. Do not commit them.

## Native DLLs (FFXIDB.dll, Hook.dll)

With `GHIDRA_HOME` and `JAVA_HOME` set (see [toolchain.md](toolchain.md)):

```sh
export JAVA_HOME=/path/to/jdk-21
export GHIDRA_HOME=/path/to/ghidra_<ver>_PUBLIC

tools/decompile.sh /path/to/FFXIDB.dll out/ffxidb tools/ghidra/ffxidb_names.tsv
tools/decompile.sh /path/to/Hook.dll   out/hook   tools/ghidra/hook_names.tsv
```

Each run produces, under the output directory:

- `<name>_decompiled.annotated.c` — every function, address-ordered, with
  `// <name> @ <addr>` headers and `/*"text"*/` comments on inlined string
  constants. **This is the file you read.**
- `<name>_decompiled.c` — the same without the string annotations.
- `<name>_functions.tsv` — address, size, name, prototype, caller count.
- `<name>_symbols.tsv` — all named symbols including RTTI vtables.
- `<name>_export.c` — Ghidra's whole-program C/H export (recovered types).

The `*_names.tsv` files apply the function names recovered during this work
(`FfxiDB::OnLoad`, `WindowerPlugin::OnIncomingPacket`, etc.), so the output is
readable instead of a sea of `FUN_<addr>`. See
[plugin-internals.md](plugin-internals.md) for what those names mean.

### Verifying the Ghidra version

The addresses in `ffxidb_names.tsv` are for FFXIDB.dll **v1.2.3.17** (md5
`06ac62fec291e6a4c3b6939731287363`). A different plugin version will have shifted
addresses and the name map will be wrong — check the version before relying on
the names.

### A second look at an analysed image

`tools/ghidra/DecompileAt.java` decompiles the functions at the given
addresses plus what they call, from a project that is already analysed, so
a follow-up question costs seconds instead of the full analysis:

```sh
"$GHIDRA_HOME/support/analyzeHeadless" <project dir> <project> \
  -process <imported file> -noanalysis -scriptPath tools/ghidra \
  -postScript DecompileAt.java out.c 0x0be3b9e0 0x0bed9420
```

(`DumpRefs.java` is the first pass: it decompiles whatever references the
given data addresses, for example string constants.)

## .NET launcher (Windower.exe)

```sh
export DOTNET_ROOT=/opt/homebrew/opt/dotnet/libexec
ilspycmd -p -o out/windower /path/to/Windower.exe
```

This yields a near-source C# project (profiles, updater, injector). It is only
needed to understand how plugins get updated and injected — not to patch FFXIDB.

## Analysis helpers (`tools/analysis/`)

Small scripts used while reading the decompilation. All take the DLL plus the
generated `*.tsv`/`*.c` and are pure-stdlib Python (run with `python3 -I`):

- `extract_resources.py <dll> <dir>` — dump the embedded PNG sprites (frame,
  mask, dots). Needed to get `round_frame_101.png` for the square-mode art.
- `coderefs.py <dll> <functions.tsv> <va>...` — which functions embed a given
  address as an immediate (find who references a string/global).
- `strref.py <dll> <decompiled.c> <string>...` — locate a string's address and
  the functions that use it.
- `vtable.py <dll> <functions.tsv> <vtable_va>...` — dump a C++ vtable's slots
  with the target function names.
- `annotate.py <in.c> <out.c>` — add `/*"text"*/` comments to inlined-string
  immediates (run automatically by `decompile.sh`).
- `sigs.py <dll> <va> <nbytes>...` — cut a byte signature for the code at a
  load address (rel32s and image addresses wildcarded) and report how often
  it matches; what the patcher's `HOOK_SITES` and the Rust `offsets::stock`
  table are made of ([patching.md](patching.md), "Signatures").
