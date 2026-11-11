//! The contract between `patch/cave.asm` and this DLL.
//!
//! The cave calls the exported `ffxidb_rs_api(version)` (cdecl) once, gets a
//! pointer to an [`ApiTable`], and from then on calls `[table + slot]` with
//! stdcall arguments. The slot offsets the cave uses are in
//! `patch/rs_api.inc`; a unit test below checks that file against this struct,
//! so changing one without the other fails `cargo test`.
//!
//! Rules:
//! * every slot is `extern "system"` (stdcall on x86: callee cleans the stack,
//!   so the asm never has to adjust `esp`);
//! * arguments are plain `u32`s (pointers into the game process);
//! * a slot never unwinds: the exports catch panics and turn the feature off;
//! * adding a slot = append it here, append it to `rs_api.inc`, bump
//!   [`API_VERSION`] in both places.

/// Bumped whenever the table layout changes. The cave passes it to
/// `ffxidb_rs_api`; on a mismatch the DLL returns null and the shim falls
/// back to stock behaviour for every hook.
pub const API_VERSION: u32 = 4;

/// Sprite selector for `sprite_texture`.
pub const TEX_MASK: u32 = 0;
pub const TEX_FRAME: u32 = 1;

#[repr(C)]
pub struct ApiTable {
    /// `init(ffxidb_base)`: the load address of the patched FFXIDB.dll. The
    /// stock routines the features call are located in that image by
    /// signature here (`stock.rs`); when one is missing every other slot
    /// does nothing (stock behaviour) and says so once.
    pub init: extern "system" fn(ffxidb_base: u32),
    /// From `FfxiDB::ApplySettings`: re-read `Square`, restyle the overlay.
    pub apply_settings: extern "system" fn(this: u32),
    /// From the `//ffxidb` dispatcher's unknown-command fallthrough.
    /// `tokens` = first element of the `std::vector<std::string>`, `count` =
    /// number of tokens. Returns 1 when handled (the asm then takes the
    /// dispatcher's success exit), 0 to run the stock unknown-command path.
    pub command: extern "system" fn(this: u32, tokens: u32, count: u32) -> u32,
    /// From the tail of `LoadMapForZone` (every map load): build the square
    /// sprites, (re)create the overlay element.
    pub map_loaded: extern "system" fn(this: u32),
    /// From the two `SetTexture` binds in `RenderImpl`: the texture to bind
    /// for `which` ([`TEX_MASK`] / [`TEX_FRAME`]). Returns the stock texture
    /// unless square mode is on and the square art exists.
    pub sprite_texture: extern "system" fn(this: u32, which: u32) -> u32,
    /// From the tail of `RenderImpl`: per-frame overlay update and draw.
    pub render: extern "system" fn(this: u32),
    /// From `FfxiDB::OnUnload`: delete the overlay element.
    pub unload: extern "system" fn(this: u32),
    /// From the settings section loader, for every child element of a
    /// section. Returns 1 when the element was a `<Coords>` block and has been
    /// consumed, 0 to let the stock loader handle it.
    pub load_element: extern "system" fn(elem: u32) -> u32,
    /// From the full settings rewrite, right after `<global>` is created:
    /// append the `<Coords>` block to it.
    pub save_global: extern "system" fn(global_elem: u32),
    /// From `RenderImpl`'s "map loaded" check. Returns 1 when the whole
    /// minimap draw must be skipped this frame (game map open + HideOnMap;
    /// the overlay has already been drawn here if it should be), 0 to draw
    /// as usual.
    pub map_gate: extern "system" fn(this: u32) -> u32,
    /// From the entry of `FfxiDB::MouseImpl`, for every mouse event:
    /// `kind` (0 move, 1 left down, 2 left up, 10 wheel), `delta` (wheel),
    /// `flag` (non-zero: already handled elsewhere), `x`/`y` (f32 bits,
    /// screen px). Returns 1 when the full-screen map consumed the event
    /// (the shim then returns "handled" without running the stock handler),
    /// 0 to run the stock handler.
    pub mouse:
        extern "system" fn(this: u32, kind: u32, delta: u32, flag: u32, x: u32, y: u32) -> u32,
    /// From `RenderImpl`, right after it stored the player's texture
    /// position (the view centre): shift it by the full map's pan.
    pub pan: extern "system" fn(this: u32),
    /// From the plugin's `OnKey` virtual (the vtable slot the patch points
    /// at the cave), for every key Windower's window hook sees: `plugin`
    /// is the plugin object (not the minimap state), `key` the DirectInput
    /// key code, `flags` the modifier/pressed byte
    /// ([`crate::offsets::windower::KEY_PRESSED`]), `blocked` non-zero when
    /// an earlier plugin already took the key. Both are byte arguments whose
    /// upper 24 bits are uninitialised stack; only the low byte counts.
    /// Returns 1 to block the key from the game (the full-screen map's
    /// close key), 0 to pass it on.
    pub key: extern "system" fn(plugin: u32, key: u32, flags: u32, blocked: u32) -> u32,
    /// From the start of the dot drawer's hover branch: the pointer is on
    /// an entity's dot and the stock is about to name it in its own label.
    /// `name` is the entity's name, a `std::string` on the drawer's stack.
    /// Returns 1 when the patch names it instead (the full map's pointer
    /// label; the stock branch is skipped), 0 to run the stock label.
    pub hover: extern "system" fn(this: u32, name: u32) -> u32,
}

/// Slot names in table order, as `patch/rs_api.inc` spells them.
pub const SLOTS: [&str; 14] = [
    "RS_INIT",
    "RS_APPLY",
    "RS_COMMAND",
    "RS_MAP_LOADED",
    "RS_TEXTURE",
    "RS_RENDER",
    "RS_UNLOAD",
    "RS_LOAD_ELEM",
    "RS_SAVE_GLOBAL",
    "RS_MAP_GATE",
    "RS_MOUSE",
    "RS_PAN",
    "RS_KEY",
    "RS_HOVER",
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn parse_inc() -> (u32, HashMap<String, u32>) {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../patch/rs_api.inc");
        let text = std::fs::read_to_string(path).expect("patch/rs_api.inc");
        let mut version = None;
        let mut slots = HashMap::new();
        for line in text.lines() {
            let line = line.split(';').next().unwrap().trim();
            let mut it = line.split_whitespace();
            if it.next() != Some("%define") {
                continue;
            }
            let name = it.next().unwrap();
            let val = it.next().unwrap();
            let val = val
                .strip_prefix("0x")
                .map(|h| u32::from_str_radix(h, 16).unwrap())
                .unwrap_or_else(|| val.parse().unwrap());
            if name == "RS_API_VERSION" {
                version = Some(val);
            } else if name.starts_with("RS_") {
                slots.insert(name.to_string(), val);
            }
        }
        (version.expect("RS_API_VERSION"), slots)
    }

    #[test]
    fn table_matches_asm_include() {
        let (version, slots) = parse_inc();
        assert_eq!(
            version, API_VERSION,
            "bump RS_API_VERSION in rs_api.inc too"
        );
        assert_eq!(
            slots.len(),
            SLOTS.len(),
            "slot count differs between api.rs and rs_api.inc"
        );
        for (i, name) in SLOTS.iter().enumerate() {
            let off = *slots
                .get(*name)
                .unwrap_or_else(|| panic!("{name} missing from rs_api.inc"));
            assert_eq!(
                off,
                (i * 4) as u32,
                "{name}: offset in rs_api.inc is not slot {i}"
            );
        }
    }

    #[test]
    fn table_is_dense() {
        // One pointer per slot, no padding: the asm indexes by slot * 4.
        assert_eq!(
            std::mem::size_of::<ApiTable>(),
            SLOTS.len() * std::mem::size_of::<usize>()
        );
    }
}
