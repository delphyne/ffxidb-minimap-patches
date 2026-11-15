//! ffxidb_rs: the feature half of the FFXIDB minimap patch.
//!
//! The patched FFXIDB.dll carries only a thin assembly shim (`patch/cave.asm`)
//! that loads this DLL from the plugin's own directory and forwards every hook
//! into the function table in [`api`]. Everything that *decides* or *formats*
//! lives here; the shim only moves registers. See `docs/architecture.md` for
//! the rule that keeps that line where it is.
//!
//! Module layout:
//!
//! * host-independent logic, unit-tested with `cargo test` on any machine:
//!   [`parse`], [`settings`], [`grid`], [`layout`], [`mapcal`], [`xml`],
//!   [`msvc`], [`menu`], [`hookdll`], [`stock`], [`sig`], [`widescan`], [`marker`],
//!   [`poi`], [`icons`], [`sprites`], [`full`], [`overlay`], [`command`], [`api`]
//! * the abstraction between the two: [`host::Host`] and [`mem::Mem`]
//! * Windows/x86-only glue that talks to the plugin object, the Windower core
//!   and FFXiMain through raw pointers: `engine`, `debug`, `exports`
#![allow(clippy::too_many_arguments)]
#![allow(clippy::missing_safety_doc)]

pub mod api;
pub mod art;

/// The build stamp `//ffxidb version` prints: the time and git revision
/// tools/install.sh passed in through `FFXIDB_RS_STAMP` (see build.rs).
pub const BUILD_STAMP: &str = env!("FFXIDB_RS_STAMP");
pub mod command;
pub mod full;
pub mod grid;
pub mod hookdll;
pub mod host;
pub mod icons;
pub mod layout;
pub mod mapcal;
pub mod marker;
pub mod mem;
pub mod menu;
pub mod msvc;
pub mod offsets;
pub mod overlay;
pub mod pad;
pub mod parse;
pub mod poi;
pub mod settings;
pub mod sig;
pub mod sprites;
pub mod stock;
pub mod widescan;
pub mod xhook;
pub mod xml;

#[cfg(all(windows, target_arch = "x86"))]
mod debug;
#[cfg(all(windows, target_arch = "x86"))]
mod engine;
#[cfg(all(windows, target_arch = "x86"))]
mod exports;
#[cfg(all(windows, target_arch = "x86"))]
mod winapi;
