# Toolchain setup

Everything here was developed on macOS (Apple Silicon) with Homebrew. The notes
call out where another OS differs. You supply your own copies of the binaries
from a Windower 4 install; none are included here.

## What you need, by task

| Task | Needs |
|------|-------|
| Decompile the native DLLs | Ghidra 11+ (with a working decompiler for your platform), a JDK 21 |
| Decompile the .NET launcher | .NET SDK + `ilspycmd` |
| Build / apply the patch | NASM, Python 3 |
| Verify a patched DLL | nothing extra (the patcher self-verifies); GNU `objdump` is handy |

## Python

The scripts use only the Python 3 standard library — no `pip` packages. Any
Python 3.9+ works.

## Ghidra + JDK (for FFXIDB.dll and Hook.dll)

1. Install a JDK 21 (e.g. Amazon Corretto 21, or `brew install openjdk@21`) and
   point `JAVA_HOME` at it.
2. Download Ghidra from the official releases:
   <https://github.com/NationalSecurityAgency/ghidra/releases>. Unzip it and set
   `GHIDRA_HOME` to the `ghidra_<ver>_PUBLIC` directory.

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

On macOS, point the shim at the Homebrew runtime if `ilspycmd` fails to find a
framework:

```sh
export DOTNET_ROOT=/opt/homebrew/opt/dotnet/libexec
export PATH="$PATH:$HOME/.dotnet/tools"
```

## NASM (for the patch)

```sh
brew install nasm        # or your platform's package manager
```

The patcher assembles `patch/cave.asm` with NASM at the target load address.

## objdump (optional, for inspecting a patched DLL)

The patcher verifies its own edits without external tools. To eyeball the
injected code, use GNU `objdump` (`brew install binutils` gives `gobjdump`, or
use the one bundled with a cross toolchain). Note that the `objdump` on macOS's
PATH is Apple's `llvm-objdump`, which takes different flags; GNU objdump
disassembles the PE's sections directly with `objdump -d FFXIDB.dll`.
