# Toolchain setup

This was developed on macOS (Apple Silicon) and is also set up on Linux
(Bazzite, a Fedora Atomic desktop, and SteamOS), all with Homebrew. The per-tool sections
below call out where each OS differs; [Linux / Bazzite](#linux--bazzite-quick-path)
has the whole Linux path in one place. You supply your own copies of the
binaries from a Windower 4 install; none are included here.

## What you need, by task

| Task | Needs |
|------|-------|
| Decompile the native DLLs | Ghidra 11+ (with a working decompiler for your platform), a JDK 21 |
| Decompile the .NET launcher | .NET SDK + `ilspycmd` |
| Build the feature DLL (`rust/`) | Rust (stable) with target `i686-pc-windows-gnu`, `zig`, `cargo-zigbuild` |
| Build / apply the patch | NASM, Python 3 |
| Smoke-test the DLL under Wine | a mingw-w64 C cross compiler (`i686-w64-mingw32-gcc`), a 32-bit-capable Wine |
| Verify a patched DLL | nothing extra (the patcher self-verifies); GNU `objdump` is handy |

## Linux / Bazzite quick path

Bazzite (and Silverblue/Kinoite/other Fedora Atomic images) has a read-only
system image, so do not `dnf install` or layer packages with `rpm-ostree` for
this. Homebrew for Linux is preinstalled on Bazzite under
`/home/linuxbrew/.linuxbrew` and is sourced for every login shell by
`/etc/profile.d/brew.sh`; on another distro install it from <https://brew.sh>
first. Everything below installs into your home directory and `/home/linuxbrew`.

```sh
# 1. toolchain from brew (all have Linux x86-64 bottles; no compiling)
brew install nasm openjdk@21 dotnet rustup zig mingw-w64
dotnet tool install -g ilspycmd
rustup default stable                       # rustup is keg-only: $(brew --prefix rustup)/bin
rustup target add i686-pc-windows-gnu
cargo install cargo-zigbuild                # ~/.cargo/bin

# 2. Ghidra: download the release zip, check its SHA-256 against the one in the
#    GitHub release notes, unzip under ~/.local/opt
mkdir -p ~/.local/opt && cd ~/.local/opt
curl -LO https://github.com/NationalSecurityAgency/ghidra/releases/download/Ghidra_12.1.4_build/ghidra_12.1.4_PUBLIC_20260921.zip
sha256sum ghidra_12.1.4_PUBLIC_20260921.zip
unzip -q ghidra_12.1.4_PUBLIC_20260921.zip && rm ghidra_12.1.4_PUBLIC_20260921.zip
```

Then put the environment in a file that your shell sources. Fedora's default
`~/.bashrc` sources every file in `~/.bashrc.d/`, so:

```sh
# ~/.bashrc.d/ffxidb-toolchain.sh
export JAVA_HOME="/home/linuxbrew/.linuxbrew/opt/openjdk@21"
export GHIDRA_HOME="$HOME/.local/opt/ghidra_12.1.4_PUBLIC"
export DOTNET_ROOT="/home/linuxbrew/.linuxbrew/opt/dotnet/libexec"
export PATH="$JAVA_HOME/bin:/home/linuxbrew/.linuxbrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH:$HOME/.dotnet/tools"
```

Open a new shell (or `source` that file) and check:

```sh
nasm -v && java -version && dotnet --version && ilspycmd --version
cargo --version && zig version && cargo zigbuild --version
"$GHIDRA_HOME/support/analyzeHeadless"      # prints usage
objdump --version                            # GNU binutils, already on the image
```

Ghidra's bundled Linux x86-64 decompiler works as shipped, so the Apple Silicon
build step below does not apply. Python 3 and GNU `objdump` are already part of
the Bazzite image.

### SteamOS (Steam Deck)

SteamOS is Arch-based with a read-only image like Bazzite, so the same
Homebrew path applies: no `pacman`, everything through Homebrew and your
home directory. Install brew from <https://brew.sh> if it is not already
there, then follow the quick path above, with these differences (verified
2026-10-30 with rustc 1.99.1, zig 0.17.0, cargo-zigbuild 0.24.0):

- The image has **no system C compiler** (`cc`/`gcc` are absent, though
  binutils is there), so Rust cannot link anything for the host target:
  `cargo install cargo-zigbuild` and `cargo test` both fail with
  ``linker `cc` not found``. `brew install gcc` provides `gcc-16` (no
  unversioned `cc`; its post-install step complains about `/usr/bin/cc`,
  which is harmless). Point the host linker at it in `~/.cargo/config.toml`:

  ```toml
  [target.x86_64-unknown-linux-gnu]
  linker = "gcc-16"
  ```

  The DLL itself is still linked by zig; this only affects host builds.
- SteamOS's default `~/.bashrc` does not source `~/.bashrc.d/`. Either put
  the exports straight into `~/.bashrc` (brew's `shellenv` line is already
  there; rustup is keg-only and `cargo-zigbuild` lands in `~/.cargo/bin`):

  ```sh
  export PATH="/home/linuxbrew/.linuxbrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
  ```

  or add this line to it so the `~/.bashrc.d/` files are read:

  ```sh
  for f in "$HOME"/.bashrc.d/*.sh; do [ -r "$f" ] && . "$f"; done; unset f
  ```

- Ghidra, the JDK and .NET are only needed to re-decompile; the build,
  tests and install need just `nasm`, `rustup`, `zig`, `mingw-w64` and
  `gcc` from brew. Any JDK 21 works when you do need one: if you already
  manage Java with asdf (e.g. `corretto-21.0.3.9.1`), skip `openjdk@21` and
  point `JAVA_HOME` at the asdf install instead; its shim is already on
  `PATH`:

  ```sh
  export JAVA_HOME="$(asdf where java)"
  ```

Python 3 and GNU `objdump` are part of the SteamOS image, as on Bazzite.

### Where Windower lives on Linux

If you run Windower through the **Lumoria** Flatpak, its Wine prefix is under
`~/.var/app/net.windower.Lumoria/data/prefixes/prefix-1/pfx/drive_c/Windower4/`.
That directory holds `plugins/FFXIDB.dll`, `Hook.dll`, and `Windower.exe`, so
it is the `/path/to/...` the other docs refer to, and `plugins/` is where the
patched DLL gets installed. For a plain Wine or Lutris setup, look under that
prefix's `drive_c` instead.

## Python

The scripts use only the Python 3 standard library — no `pip` packages. Any
Python 3.9+ works (Bazzite ships 3.14).

## Ghidra + JDK (for FFXIDB.dll and Hook.dll)

1. Install a JDK 21 (e.g. Amazon Corretto 21, or `brew install openjdk@21` on
   either OS) and point `JAVA_HOME` at it. Brew puts it at
   `/opt/homebrew/opt/openjdk@21` on macOS and
   `/home/linuxbrew/.linuxbrew/opt/openjdk@21` on Linux.
2. Download Ghidra from the official releases:
   <https://github.com/NationalSecurityAgency/ghidra/releases>. Unzip it and set
   `GHIDRA_HOME` to the `ghidra_<ver>_PUBLIC` directory. Ghidra 12.x requires
   JDK 21 or newer; 12.1.4 is what the Linux setup was verified with.

### Apple Silicon: build the decompiler native binary

Official Ghidra ships native decompiler binaries only for Linux x86-64 and
Windows x86-64. On an Apple Silicon Mac you build the macOS arm64 one once from
the source Ghidra bundles. You need `clang`, `make`, `bison`, and `flex` (the
ones in Xcode Command Line Tools work).

```sh
cd "$GHIDRA_HOME/Ghidra/Features/Decompiler/src/decompile/cpp"
make ARCH_TYPE="-arch arm64" ADDITIONAL_FLAGS="-w" ghidra_opt
mkdir -p "$GHIDRA_HOME/Ghidra/Features/Decompiler/os/mac_arm_64"
cp ghidra_opt "$GHIDRA_HOME/Ghidra/Features/Decompiler/os/mac_arm_64/decompile"
```

Build only the `ghidra_opt` target — the full build pulls in a BFD loader that
needs extra headers you do not have. If a headless run later prints
`os/mac_arm_64/decompile does not exist`, this step was missed.

On Linux or Windows x86-64 the bundled decompiler already works; skip this.

### Sandbox note

Ghidra wants to write settings under `~/Library/ghidra` (macOS) or `~/.ghidra`.
If you run it inside a restricted sandbox where `$HOME` is not writable, add a
line to `$GHIDRA_HOME/support/launch.properties`:

```
VMARGS=-Duser.home=/some/writable/dir
```

and remove it afterwards. On a normal machine you do not need this.

## .NET + ILSpy (for Windower.exe only)

The launcher is a .NET Framework WPF app; ILSpy recovers near-source C#.

```sh
# install the .NET SDK (e.g. brew install dotnet), then:
dotnet tool install -g ilspycmd
```

With a Homebrew-installed SDK, point the shim at the Homebrew runtime if
`ilspycmd` fails to find a framework, and put the global tools dir on PATH:

```sh
export DOTNET_ROOT=/opt/homebrew/opt/dotnet/libexec              # macOS
export DOTNET_ROOT=/home/linuxbrew/.linuxbrew/opt/dotnet/libexec  # Linux
export PATH="$PATH:$HOME/.dotnet/tools"
```

## NASM (for the patch)

```sh
brew install nasm        # or your platform's package manager
```

The patcher assembles `patch/cave.asm` with NASM at the target load address.

## objdump (optional, for inspecting a patched DLL)

The patcher verifies its own edits without external tools. To eyeball the
injected code, use GNU `objdump`. On Linux it is already there (binutils is
part of the Bazzite image). On macOS, `brew install binutils` gives `gobjdump`,
or use the one bundled with a cross toolchain; note that the `objdump` on
macOS's PATH is Apple's `llvm-objdump`, which takes different flags. GNU objdump
disassembles the PE's sections directly with `objdump -d FFXIDB.dll`.

## Rust: why zig links the DLL

`ffxidb_rs.dll` targets `i686-pc-windows-gnu`. Rust's 32-bit GNU target
expects a mingw-w64 built for **DWARF-2** exception unwinding; Homebrew's
`mingw-w64` builds its i686 compiler with **SJLJ** unwinding, so linking with
`i686-w64-mingw32-gcc` fails with `undefined reference to _Unwind_Resume`.
Zig bundles its own mingw-w64 CRT and libunwind, and `cargo-zigbuild` drives
it as the linker, so:

```sh
cd rust && cargo zigbuild --release --target i686-pc-windows-gnu
```

`rust/.cargo/config.toml` adds `-C target-feature=+crt-static` so the DLL does
not import `libgcc_s_dw2-1.dll`. The result imports only `KERNEL32`, `NTDLL`
and the `api-ms-win-crt-*` / `api-ms-win-core-synch-*` API sets (Windows 8+,
and every Wine), the same family the stock plugin uses.

`cargo test` runs on the host target and needs none of this. On a machine
with a DWARF-2 mingw (MSYS2's `mingw-w64-i686-toolchain`, Fedora's
`mingw32-gcc`), plain `cargo build --target i686-pc-windows-gnu` with
`linker = "i686-w64-mingw32-gcc"` in `.cargo/config.toml` works too.

The brew mingw-w64 is still useful: `tools/smoke_test.sh` compiles a small C
program with it (SJLJ is fine for C) and runs it with the Lumoria flatpak's
`wine` to check that the DLL loads in a real 32-bit process.

On macOS with CrossOver, point the script at the bottle's Wine instead. With
a wrapper such as

```sh
#!/bin/sh
export WINEDEBUG=-all
exec "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/CrossOver-Hosted Application/wine" --bottle ffxi "$@"
```

(CrossOver's `wine` converts the native `.exe` path itself; do not use
`--cx-app`, which wants a path relative to the bottle's drive), run

```sh
WINE_CMD=/path/to/cxwine.sh \
STAGE_DIR="$HOME/Library/Application Support/CrossOver/Bottles/ffxi/drive_c/ffxidb_smoke" \
tools/smoke_test.sh
```

Also note that brew's `rustup` is keg-only: put `/opt/homebrew/opt/rustup/bin`
and `~/.cargo/bin` (where `cargo install cargo-zigbuild` lands) on `PATH`.
