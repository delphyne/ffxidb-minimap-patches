; rs_api.inc -- the slot table ffxidb_rs.dll hands the cave.
;
; THIS FILE IS CHECKED BY `cargo test` (rust/src/api.rs, table_matches_asm_include):
; the order and offsets here must match `ApiTable` in rust/src/api.rs, and
; RS_API_VERSION must equal api::API_VERSION. Change both or the test fails.
;
; The cave gets the table from the DLL's exported `ffxidb_rs_api(version)`
; (cdecl, returns 0 on a version mismatch) and calls `[table + RS_xxx]` with
; stdcall arguments (callee cleans the stack; arguments are pushed right to
; left, so the LAST argument listed below is pushed FIRST).

%define RS_API_VERSION  4

%define RS_INIT         0x00    ; init(ffxidb_base)
%define RS_APPLY        0x04    ; apply_settings(this)
%define RS_COMMAND      0x08    ; command(this, tokens, count) -> eax: 1 handled / 0 not ours
%define RS_MAP_LOADED   0x0c    ; map_loaded(this)
%define RS_TEXTURE      0x10    ; sprite_texture(this, which) -> eax: texture (0 mask / 1 frame)
%define RS_RENDER       0x14    ; render(this)
%define RS_UNLOAD       0x18    ; unload(this)
%define RS_LOAD_ELEM    0x1c    ; load_element(elem) -> eax: 1 consumed / 0 stock path
%define RS_SAVE_GLOBAL  0x20    ; save_global(global_elem)
%define RS_MAP_GATE     0x24    ; map_gate(this) -> eax: 1 skip the minimap draw / 0 draw
%define RS_MOUSE        0x28    ; mouse(this, kind, delta, flag, x, y) -> eax: 1 consumed / 0 stock handler
%define RS_PAN          0x2c    ; pan(this): shift the stored view centre by the full map's pan
%define RS_KEY          0x30    ; key(plugin, key, flags, blocked) -> eax: 1 consumed (block the key) / 0 pass
%define RS_HOVER        0x34    ; hover(this, name) -> eax: 1 the patch labels the dot (skip the stock label) / 0 stock label
