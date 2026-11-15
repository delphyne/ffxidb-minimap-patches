//! Every number that was reverse-engineered out of a binary, in one place.
//! All are for FFXIDB.dll v1.2.3.17, the Hook.dll shipped with it (4.7.9.8, md5
//! `80fd0105...`), and the FFXiMain.dll of 2026-10-21. The sources and the
//! reasoning are in docs/plugin-internals.md; this file only restates them.

/// Fields of the minimap state (`this` of RenderImpl, MouseImpl, the
/// command dispatcher, ApplySettings and LoadMapForZone). It lies
/// `PLUGIN_TO_MINIMAP` bytes into the 0x390-byte plugin object that
/// `CreateInstance` allocates; the plugin object itself (vtable at +0, the
/// Windower core at +4, the chat service at +8, the settings tree at
/// +0xb8) is what the virtual overrides such as OnUnload get in `ecx`, and
/// `CORE` here points back at it.
pub mod this {
    /// Plugin object -> minimap state (`FfxiDB::FfxiDB`: the base ctor runs
    /// on `this + 0x148`; OnCommand hands the dispatcher `this + 0x148`).
    pub const PLUGIN_TO_MINIMAP: u32 = 0x148;
    pub const FRAME_LEFT: u32 = 0x000; // f32, screen px, top-left of the frame quad
    pub const FRAME_TOP: u32 = 0x004;
    pub const PPU: u32 = 0x008; // f32, pixels per unit (Scale * UI scale)
    pub const MAP_U_PER_PX: u32 = 0x014; // f32, texture u per map px (1/512)
    pub const MAP_U_PER_SCREEN_PX: u32 = 0x018; // f32, texture u per screen px (1/512 / zoom * 0.5)
    pub const CENTER_X: u32 = 0x01c; // f32, minimap centre, screen px (FRAME_LEFT + w/2)
    pub const CENTER_Y: u32 = 0x020;
    pub const DIAMETER: u32 = 0x024; // f32, map quad width in units; clip radius = DIAMETER * PPU / 2; also the UV window on both axes
    pub const MAP_H: u32 = 0x028; // f32, map quad height in units (RenderImpl `param_1[10]`; the quad is DIAMETER x MAP_H units)
    pub const OPACITY: u32 = 0x030; // u8, alpha 0..255: SetOpacity (`1006b1f0`) stores percent * 2.55; RenderImpl's map/frame diffuse is alpha<<24 | 0xffffff
    pub const FRAME_W: u32 = 0x0a0; // f32, frame width in units
    pub const FRAME_H: u32 = 0x0a4;
    pub const PLAYER_U: u32 = 0x0a8; // f32, player map px * MAP_U_PER_PX (set by RenderImpl)
    pub const PLAYER_V: u32 = 0x0ac;
    pub const MOUSE_X: u32 = 0x0bc; // f32, last pointer position (MouseImpl)
    pub const MOUSE_Y: u32 = 0x0c0;
    pub const UI_SCALE: u32 = 0x0c4; // f32, back-buffer px per UI unit
    pub const DEVICE: u32 = 0x0d8; // the Direct3D device wrapper (see `device`)
    pub const MASK_SPRITE: u32 = 0x0dc; // 11-dword sprite; dword 0 = texture
    pub const FRAME_SPRITE: u32 = 0x108;
    pub const TEX_FACTORY: u32 = 0x210; // POINTER to a holder {[0] factory, [8] device}
    pub const SUBMAP: u32 = 0x22c; // u32, the player's current submap index (UpdateImpl stores it)
    pub const CORE: u32 = 0x230; // the plugin object (services, settings tree); OnUnload reads it as `[plugin+0x378]`
    /// Byte: the map subsystem is set up, stored at the end of every
    /// `LoadMapForZone`, map image or not (the patch's load hook sits on
    /// that store). On its own it does not mean there is a map to draw.
    pub const MAP_LOADED: u32 = 0x238;
    /// Byte: the zone is known and the player entity exists (UpdateImpl
    /// sets it once it has resolved the submap, clears it while zoning).
    pub const ZONE_READY: u32 = 0x239;
    /// Byte: the map texture exists. `CreateMapTexture` (`1006ec70`) sets
    /// it on success; UpdateImpl clears it before each reload, and in an
    /// area the client has no map for it stays clear. RenderImpl draws
    /// only when all three bytes are set (`100700ac`.. the first thing it
    /// tests), so "there is a map" means the three together.
    pub const MAP_READY: u32 = 0x23a;
    pub const SQUARE_FLAG: u32 = 0x383; // byte, added by the patch (was padding)
}

/// Fields of the core context (`*(this + CORE)`).
/// Windower's keyboard path (Hook.dll `10061860`, the window-procedure
/// hook): every key goes to each plugin's `IPlugin::Key` slot as
/// `(key, flags, blocked)`, where `key` is the DirectInput key code the
/// virtual key was mapped to and `flags` a byte: bits 0..4 the modifier
/// keys, bit 5 the chat input being active, bit 6 pressed (0 = released).
/// A plugin returning non-zero blocks the key.
pub mod windower {
    pub const KEY_PRESSED: u32 = 0x40;
    /// DirectInput key codes.
    pub const DIK_ESCAPE: u32 = 0x01;
}

/// FFXiMain's gamepad state (see `pad.rs`). The input object's pointer
/// global (`0c1c1d44` in the 2026-10-30 image) is embedded in every
/// per-button accessor (`0be00d70`..`0be020a0`, one per logical bit),
/// whose mode switch opens `mov eax,[ptr]; mov eax,[eax+0x238]; jmp;
/// mov ecx,[ptr]; mov eax,[ecx+0x228]`. In the object: `+0x220` held
/// (u64), `+0x228` presses this poll, `+0x238` presses with repeat,
/// `+0x230` releases, `+0x248` the repeat timer, `+0x250..+0x253` the
/// sticks. Bits 4..7 are the stick directions; buttons start at bit 8.
pub mod pad {
    pub const ACCESSOR_SIG: &str = "A1????????8B8038020000E9????????8B0D????????8B8128020000";
    /// Offset of the pointer global inside a match.
    pub const SIG_PTR: usize = 1;
    /// Matches needed (the image has 22 accessors; all must agree).
    pub const MIN_MATCHES: usize = 8;
    pub const HELD: u32 = 0x220;
    /// The logical sticks in the input object: four unsigned bytes centred
    /// on 0x80 (the poll stores each axis + 0x80, `bce67eb..`). Two are one
    /// stick (the radial dead zone pairs +0x252/+0x253); which pair is the
    /// left stick goes through the pad configuration and is **unverified**:
    /// assumed left x, left y, right x, right y. Only the fallback when the
    /// XInput call cannot be intercepted.
    pub const STICKS: u32 = 0x250;
    /// The game's XInput wrapper loader (`0bce8e10`): `push <name>; push
    /// <module>; call esi; mov [slot],eax` once per export. The match whose
    /// pushed name is `XINPUT_GET_STATE_NAME` gives the slot the poll calls
    /// `XInputGetState_` through (cdecl: `push, push, call, add esp,8`).
    pub const XINPUT_LOADER_SIG: &str = "68????????50FFD6A3????????";
    pub const XINPUT_SIG_NAME: usize = 1;
    pub const XINPUT_SIG_SLOT: usize = 9;
    pub const XINPUT_GET_STATE_NAME: &[u8] = b"XInputGetState_\0";
    /// XINPUT_STATE: the four i16 thumbs start here (left x, left y, right
    /// x, right y), after the packet number and the buttons/triggers.
    pub const XI_THUMB: usize = 8;
    /// XINPUT_STATE: `wButtons`, the raw button bits (`XINPUT_GAMEPAD_*`),
    /// after the packet number.
    pub const XI_BUTTONS: usize = 4;
    /// The raw XInput button the sticks pan and zoom the full map behind
    /// by default: the right bumper (`XINPUT_GAMEPAD_RIGHT_SHOULDER`).
    pub const DEFAULT_HOLD_BUTTON: u16 = 0x0200;
}

/// The minimap's zoom the point-of-interest size is relative to: screen
/// px per map px at the stock `Zoom` setting's 1.0 (`+0x18 = (1/512 /
/// zoom) * 0.5`, so 2 px per map px). On the full map the reference is
/// the fit zoom (`full zoom 100`).
pub const ICON_REFERENCE_PX_PER_MAP_PX: f32 = 2.0;

/// The full-screen map on the gamepad: the left stick pans, the right
/// stick's vertical axis zooms, both after a radial dead zone (fraction of
/// full deflection, rescaled so the edge of the zone is zero).
pub const PAD_DEADZONE: f32 = 0.25;
/// Pan speed at full deflection, screen px per second.
pub const PAD_PAN_PX_PER_S: f32 = 1500.0;
/// Zoom factor per second at full deflection (up = in).
pub const PAD_ZOOM_PER_S: f32 = 2.5;
/// A frame longer than this (a stall) counts as this long.
pub const PAD_MAX_DT_MS: u32 = 100;

pub mod core {
    pub const TEXT_SERVICE: u32 = 0x04;
    pub const CHAT_SERVICE: u32 = 0x08;
    pub const MAP_DATA: u32 = 0x10; // `this` for FUN_map_coords
    pub const ENTITY_ARRAY: u32 = 0x24; // u32[0x900] entity pointers
    pub const PLAYER: u32 = 0x2c; // -> struct whose +4 is the player's index
    pub const ZONE_INFO: u32 = 0x40; // -> struct whose +2 is the current zone id (u16)
    pub const SETTINGS_TREE: u32 = 0xb8;
}

/// The graphics-info object the text service's vtable slot 0 returns
/// (`LoadMapForZone`: `obj = [[svc]+0](svc); ui_scale = [obj+0x3164] /
/// [obj+0x316c]`).
pub mod gfx {
    pub const GET_INFO: u32 = 0x00; // text service vtable slot: (svc) -> object
    pub const BACKBUF_W: u32 = 0x3164; // i32, back-buffer width ("d1")
    pub const BACKBUF_H: u32 = 0x3168; // i32, back-buffer height (assumed to follow; `full debug` prints +0x3160..+0x3174)
    pub const UI_W: u32 = 0x316c; // i32, UI width ("l1")
}

/// Stock FFXIDB routines the features call, found in the loaded image by
/// byte signature at `init` (`stock.rs`): a Windower-style pattern (hex
/// pairs, `??` any byte) that must match exactly once, the routine starting
/// at the match. Cut from 1.2.3.17 (each comment gives that build's RVA)
/// with every absolute address and rel32 wildcarded, so a build that only
/// moved code, as 1.2.3.14 -> 1.2.3.17 did, still resolves; one that
/// changed a routine's head fails by name and the features stay off.
pub mod stock {
    /// (field name, signature), in `Routines` field order.
    pub const ROUTINES: [(&str, &str); 14] = [
        // 0145c0 thiscall(tree, &std::string key) -> node (the red-black map at tree+0x40)
        ("settings_node", "81EC88000000A1????????33C4898424840000008BC18944240C83C0408944240853558B008BAC24"),
        // 026080 thiscall(node) -> al: the node's value string (at +0x20, or +0x50 when the byte at +4 is set) is not "false"
        ("get_bool", "558BEC83E4F883EC24A1????????33C489442420C7042400000000B85000000080790400BA200000"),
        // 025f20 thiscall(node, &bool): formats the value into the node's string (the dispatcher's Show* setter)
        ("set_bool", "538BDC83EC0883E4F883C404558B6B04896C24048BEC6AFF68????????64A100000000505383EC2CA1????????33C58945EC56508D45F464A3000000008BF18D45E483EC08C700000000008D4DE48B4308C745E4000000508A008845E88BC4C7"),
        // 0669a0 stdcall(out, device, factory, decoder): ends in `ret 0x10`
        ("sprite_create", "558BEC6AFF68????????64A1000000005083EC305657A1????????33C5508D45F464A300000000C7"),
        // 066be0 thiscall(dest, &tmp)
        ("sprite_store", "538BDC83EC0883E4F883C404558B6B04896C24048BEC6AFF68????????64A10000000050535156A1"),
        // 0225c0 thiscall(core+0x10, float out[2], entity)
        ("map_coords", "558BEC83E4F88B450C83EC08568B7508578BF985C00F84????????F30F105004F30F10480CF30F10"),
        // 022570 thiscall(core+0x10, u16 zone, u32 submap) -> record*, 0 if none (14-byte records, id < 0x1000)
        ("map_record", "8B01565785C074366683380076308B542410BF00100000668B74240C0F1F40000FB708663BCF7316"),
        // 023870 thiscall(tree): rewrite settings/FFXIDB.xml
        ("save_all", "558BEC6AFF68????????64A1000000005081EC44020000A1????????33C58945F05657508D45F464"),
        // 075360 thiscall(temp, const char*) TiXmlElement (type 1 at +0x14)
        ("xml_elem_ctor", "558BEC6AFF68????????64A10000000050515657A1????????33C5508D45F464A3000000008BF18975F0C74608FFFFFF"),
        // 013950 thiscall(temp, const char*) TiXmlComment (type 2 at +0x14; the TiXmlText-shaped sibling at 0235c0 shares its first 80 bytes)
        ("xml_comment_ctor", "558BEC6AFF68????????64A1000000005083EC0856A1????????33C5508D45F464A3000000008BF18975ECC74608FFFFFFFF8D4E20C74604FFFFFFFF0F57C0C7460C000000000F1101C7411000000000C741140F000000C60100C7461000000000C7461402000000C7461800000000C7461C00000000C7463800000000C7463C"),
        // 075600 thiscall(parent, const TiXmlNode*) InsertEndChild
        ("xml_insert", "568BF18B4C2408837914000F85????????578BFE85F674128B078BCFFF501085C0750E8B7F1085FF"),
        // 074e00 thiscall(temp): the element part of ~TiXmlElement
        ("xml_elem_dtor", "53558BE956578B751885F674120F1F008BCE8B763C6A018B01FF1085F675F1C74518000000008D5D"),
        // 03a2f0 thiscall(temp + 0x40): ~TiXmlAttributeSet
        ("xml_attr_dtor", "568BF18B4E4083F90F76288B462C41????????000072128B50FC83C1232BC283C0FC83F81F77688B"),
        // 0756d0 thiscall(temp): ~TiXmlNode
        ("xml_node_dtor", "56578BF98B7718C707????????85F6740F8BCE8B763C6A018B01FF1085F675F18B4F3483F90F7628"),
    ];
    /// The two vftables the XML writer stamps on its temporaries, found
    /// through their RTTI type descriptors (`stock::rtti_vftable`): 0b62c4
    /// and 0af01c in 1.2.3.17.
    pub const VT_XML_ELEM_RTTI: &str = ".?AVTiXmlElement@@";
    pub const VT_XML_TEXT_RTTI: &str = ".?AVTiXmlText@@";
}

/// TinyXML node layout (MSVC build inside FFXIDB).
pub mod tixml {
    pub const TYPE: u32 = 0x14; // 1 element, 2 comment, 4 text
    pub const FIRST_CHILD: u32 = 0x18;
    pub const VALUE: u32 = 0x20; // std::string
    pub const NEXT_SIBLING: u32 = 0x3c;
    pub const T_ELEMENT: u32 = 1;
    pub const T_COMMENT: u32 = 2;
    pub const T_TEXT: u32 = 4;
    pub const ELEM_TEMP_SIZE: usize = 0x8c;
    pub const TEXT_TEMP_SIZE: usize = 0x44; // node 0x40 + cdata flag
    pub const TEXT_CDATA: u32 = 0x40;
    pub const ATTR_SET: u32 = 0x40; // TiXmlAttributeSet inside an element
}

/// Hook.dll text element: vtable slots (stdcall, element as first argument)
/// and object fields.
pub mod text {
    pub const SET_TEXT: u32 = 0x00;
    pub const SET_VISIBLE: u32 = 0x04;
    pub const SET_FONT: u32 = 0x08; // (el, count, const char** names)
    pub const SET_FONT_SIZE: u32 = 0x10;
    pub const SET_WEIGHT: u32 = 0x14;
    pub const SET_COLOR: u32 = 0x18; // (el, a, r, g, b)
    pub const SET_LOCATION: u32 = 0x28; // (el, f32 x, f32 y) by value
    pub const GET_EXTENTS: u32 = 0x30; // (el, *w, *h) background box
    pub const GET_SIZE: u32 = 0x34; // (el, *w, *h) text
    pub const SET_BG_COLOR: u32 = 0x38;
    pub const SET_BG_VISIBLE: u32 = 0x3c;
    pub const SET_BG_BORDER: u32 = 0x50;
    pub const DRAW_VISIBLE: u32 = 0xe2; // byte the draw pass checks

    /// Hook.dll's element routines, found in its loaded image by signature
    /// (`hookdll`); the RVAs in the comments are Hook.dll 4.7.9.8's.
    /// `SetLocation` (078000; the vtable slot `SET_LOCATION` must point at
    /// a match) is the check that the vtable is a Hook.dll text element's:
    /// it locks the element mutex at +0xb0 and compares the floats at +0x50.
    pub const SET_LOCATION_SIG: &str =
        "558BEC56578B7D088DB7B000000056E8????????83C40485C075508B462C3DFF";
    /// The element update, thiscall(el) (0789e0): returns at once unless the
    /// dirty byte +0xe0 (and alive +0x1c) is set.
    pub const UPDATE_SIG: &str = "558BEC6AFF68????????64A1000000005081EC2C010000A1????????33C58945F05657508D45F464A3000000008BF989BD74FFFFFF80BFE000000000";
    /// The element draw, thiscall(el) (079710): requires +0xe2 and +0x1c,
    /// then sets FVF 0x144 and the render states.
    pub const DRAW_SIG: &str = "568BF180BEE2000000000F84????????807E1C000F84????????8B46206844010000508B00FF90300100008B46206A01";

    /// Text collection (from the text service's vtable slot 0x10).
    pub const SERVICE_GET_COLLECTION: u32 = 0x10;
    pub const COLLECTION_GET_OR_CREATE: u32 = 0x00; // (coll, name)
    pub const COLLECTION_DELETE: u32 = 0x10; // (coll, name)
    /// Chat service (core + 8): slot 0xc = print(service, const char*).
    pub const CHAT_PRINT: u32 = 0x0c;
}

/// The device wrapper at `this + DEVICE`: stdcall methods with the device as
/// the first stack argument (push args, push device, call; no caller cleanup
/// in the stock code). Slots and the Direct3D constants the stock range-ring
/// drawer (`1006d2a0`) passes to them.
pub mod device {
    pub const SET_TEXTURE: u32 = 0x0f4; // (dev, stage, texture)
    pub const SET_STAGE_STATE: u32 = 0x0fc; // (dev, stage, D3DTSS_*, value)
    pub const DRAW_PRIMITIVE_UP: u32 = 0x120; // (dev, D3DPT_*, primitive count, vertices, stride)
    pub const SET_FVF: u32 = 0x130; // (dev, D3DFVF_*)

    pub const FVF_XYZRHW_DIFFUSE: u32 = 0x44;
    pub const FVF_XYZRHW_DIFFUSE_TEX1: u32 = 0x144; // what the stock dots and the game's sprites use
    /// The z the stock frame quad and player marker carry (`0x3f000000` in
    /// their vertices). The plugin never touches the depth states, so the
    /// test the game leaves on is live: a quad drawn at z 0 before the
    /// marker wrote 0 to the depth buffer and the marker, at 0.5, failed
    /// the test wherever that quad lay, transparent padding included (the
    /// marker cut off along an icon's square, 2026-11-15). Drawing at the
    /// stock z keeps the later stock draws passing (LESSEQUAL).
    pub const STOCK_Z: f32 = 0.5;
    pub const VERTEX_STRIDE: u32 = 20; // x y z rhw (f32) + diffuse (u32)
    pub const TEX_VERTEX_STRIDE: u32 = 28; // + u v (f32)
    pub const PT_TRIANGLELIST: u32 = 4;
    pub const TSS_COLOROP: u32 = 1;
    pub const TSS_COLORARG1: u32 = 2;
    pub const TSS_COLORARG2: u32 = 3;
    pub const TSS_ALPHAOP: u32 = 4;
    pub const TSS_ALPHAARG1: u32 = 5;
    pub const TSS_ALPHAARG2: u32 = 6;
    pub const TSS_BORDERCOLOR: u32 = 15; // D3D8: the colour sampled outside 0..1 under D3DTADDRESS_BORDER
    pub const TOP_SELECTARG1: u32 = 2;
    pub const TOP_MODULATE: u32 = 4;
    pub const TOP_MODULATE2X: u32 = 5; // what the game's sprite draw uses (`FUN_0bdff300`): 0x80 = neutral
    pub const TOP_MODULATE4X: u32 = 6;
    pub const TA_DIFFUSE: u32 = 0;
    pub const TA_CURRENT: u32 = 1;
    pub const TA_TEXTURE: u32 = 2;
}

/// FFXiMain's wide-scan tracking state (docs/plugin-internals.md, "Wide scan").
/// Found through the same byte signature Windower's LuaCore uses for its
/// `wide_scan_get_tracking_info`: `mov eax,[state]; test eax,eax; jz; test
/// dword [eax+disp],0xffff`, where `[state]` is the game-state block and
/// `disp` the offset of the tracked index inside it. The struct starts
/// `INDEX` bytes before that.
pub mod widescan {
    pub const TRACK_SIG: &str = "A1????????85C0742AF780";
    pub const SIG_IMM: usize = 1; // imm32: address of the game-state pointer
    pub const SIG_DISP: usize = 11; // disp32 of the `test`: game-state offset of INDEX
    pub const STATUS: u32 = 0x00; // u32, 1 while a tracked position is live
    pub const X: u32 = 0x04; // f32 world X
    pub const Z: u32 = 0x08; // f32 world Z (height), as in an entity
    pub const Y: u32 = 0x0c; // f32 world Y
    pub const INDEX: u32 = 0x10; // u16 entity index, 0 = not tracking
    pub const LEVEL: u32 = 0x12; // u8, 0 = no data yet
    pub const STATUS_TRACKING: u32 = 1;
    pub const SIZE: u32 = 0x18;
}

/// FFXiMain's map points of interest (home points, survival guides, waypoints,
/// maws, zone lines ...; docs/plugin-internals.md "Map points of interest").
/// The full-screen map window fills a 20-page table from the zone's resources
/// `BASE_ID + page` through the game's resource lookup; the patch does the
/// same, with every address decoded from a signature on that loader.
pub mod poi {
    /// The page loop of the map window's loader (`FUN_0bed9420` in the
    /// 2026-10-22 image, RVA `0x1f9437..`): `mov eax,[ebx+6bc]; test; jz;
    /// call ready; test; jz; mov eax,[ebx+6b8]; xor ecx; xor esi; ...;
    /// mov ebp,1; shl ebp,cl; test ebp,eax; jnz; add ecx,BASE_ID; push ecx;
    /// mov ecx,[MGR]; call lookup; test eax; jz; mov eax,[eax+DATA]`.
    pub const LOADER_SIG: &str = "8B83????????85C00F84????????E8????????85C00F84????????8B83????????33C933F6894424??894C24??897424??8B83????????BD01000000D3E585C575??81C1????????518B0D????????E8????????85C074??8B80????????";
    pub const SIG_READY_REL: usize = 15; // rel32 of `call ready`; next ip at +19
    pub const SIG_READY_NEXT: usize = 19;
    pub const SIG_BASE_ID: usize = 68; // imm32 of `add ecx, BASE_ID`
    pub const SIG_MGR: usize = 75; // imm32 of `mov ecx, [MGR]`
    pub const SIG_LOOKUP_REL: usize = 80; // rel32 of `call lookup`; next ip at +84
    pub const SIG_LOOKUP_NEXT: usize = 84;
    pub const SIG_DATA: usize = 90; // disp32 of `mov eax, [eax+DATA]`
    pub const SIG_LEN: usize = 94;
    /// The ready routine (`FUN_0bd79210`): `mov al,[FLAG]; and al,MASK; neg
    /// al; sbb eax,eax; and eax,BLOCK; ret` -> the game-state block that also
    /// holds the per-kind "unlocked" bitmaps, or 0 when not ready.
    pub const READY_HEAD: [u8; 1] = [0xa0];
    pub const READY_FLAG: usize = 1; // imm32
    pub const READY_AND: usize = 5; // 0x24, mask byte follows
    pub const READY_MASK: usize = 6;
    pub const READY_MID: [u8; 5] = [0xf6, 0xd8, 0x1b, 0xc0, 0x25];
    pub const READY_MID_AT: usize = 7;
    pub const READY_BLOCK: usize = 12; // imm32
    pub const READY_RET: usize = 16; // 0xc3
    pub const READY_LEN: usize = 17;

    pub const PAGES: u32 = 20;
    pub const PAGE_SIZE: usize = 0x280;
    pub const ENTRY_SIZE: usize = 0x14;
    pub const ENTRIES_PER_PAGE: usize = PAGE_SIZE / ENTRY_SIZE; // 32
    /// Entry layout.
    pub const E_ID: usize = 0x00; // u16
    pub const E_KIND: usize = 0x02; // u16, see `poi::Kind`
    pub const E_ZONE: usize = 0x04; // u16, 0 = empty slot
    pub const E_SUBMAP: usize = 0x06; // u8
    pub const E_UNLOCK: usize = 0x07; // u8, bit index into the kind's unlocked bitmap
    pub const E_X: usize = 0x08; // i32, world X (entity +4) in yalms * 1000
    pub const E_Y: usize = 0x0c; // i32, world Y (entity +0xc) in yalms * 1000
    pub const COORD_SCALE: f32 = 0.001;
    /// The plugin's map record (`FUN_10022570`): scale byte, i16 offsets.
    pub const REC_SCALE: u32 = 0x05;
    pub const REC_OFF_X: u32 = 0x0a;
    pub const REC_OFF_Y: u32 = 0x0c;
    /// Offsets of the per-kind "unlocked" bitmaps inside the ready block
    /// (`FUN_0beabc70..FUN_0beabdb0`: `test [block+off+id/32*4], 1<<(id%32)`),
    /// for kinds 0, 1, 2, 3, 9, 10 in that order (the map window's switch);
    /// the other kinds are always shown.
    pub const UNLOCK_OFFSETS: [u32; 6] = [0x00, 0x30, 0x10, 0x20, 0x34, 0x38];
}

/// The game's UI sprites, from which the map icons are borrowed
/// (docs/plugin-internals.md "Map icon art"). The map window picks its 20
/// icon parts out of a global sprite-part group through an index table;
/// each part is a list of sprites, each sprite names its texture and holds
/// four textured vertices.
pub mod sprites {
    /// The map view's part setup (`FUN_0bed8549..` in the 2026-10-22 image):
    /// `push 2; call parts_of_group; lea edi,[esi+114]; add esp,4;
    /// mov ecx,INDEX_TABLE; mov edx,edi; L: movsx ebx,[ecx]; mov ebp,[eax];
    /// add ecx,2; add edx,4; cmp ecx,INDEX_END; mov ebx,[ebp+ebx*4];
    /// mov [edx-4],ebx; jl L; push 2; mov [esi+84],edi; mov word [esi+74],14`.
    pub const VIEW_SETUP_SIG: &str = "6A02E8????????8DBE????????83C404B9????????8BD70FBF198B2883C10283C20481F9????????8B5C9D00895AFC7CE66A0289BE8400000066C746741400";
    pub const VS_GROUP: usize = 1; // the `push imm8`
    pub const VS_CALL_REL: usize = 3; // rel32 of `call parts_of_group`; next ip at +7
    pub const VS_CALL_NEXT: usize = 7;
    pub const VS_INDEX_TABLE: usize = 17; // imm32 of `mov ecx, table`
    pub const VS_INDEX_END: usize = 36; // imm32 of `cmp ecx, end`
    pub const VS_COUNT: usize = 61; // the u16 stored to +0x74
    pub const VS_LEN: usize = 63;
    /// `parts_of_group(n)` (`FUN_0bea8c30`): `mov eax,[esp+4]; test eax,eax;
    /// jl; cmp eax,COUNT; jge; mov eax,[eax*4+TABLE]; ret; xor eax,eax; ret`.
    /// The table entry is a pointer to a struct whose first dword is the
    /// group's array of part pointers.
    pub const ACCESSOR_HEAD: [u8; 16] = [
        0x8b, 0x44, 0x24, 0x04, 0x85, 0xc0, 0x7c, 0x0d, 0x83, 0xf8, 0x12, 0x7d, 0x08, 0x8b, 0x04,
        0x85,
    ];
    pub const AC_GROUPS: usize = 10; // the imm8 group count (compared, so keep as a check)
    pub const AC_TABLE: usize = 16; // imm32
    pub const AC_RET: usize = 20; // 0xc3
    pub const AC_LEN: usize = 21;

    /// The sprite draw prologue (`FUN_0bdfe980`): `sub esp,44; push esi; push
    /// edi; mov edi,ecx; mov eax,[edi+4c]; test; jnz; lea esi,[edi+32]; push
    /// esi; call strlwr; add esp,4; lea ecx,[esp+c]; push esi; call copy16;
    /// mov ecx,[TEX_MGR]; lea eax,[esp+c]; push eax; call find; test eax;
    /// mov [edi+4c],eax`.
    pub const SPRITE_DRAW_SIG: &str = "83EC4456578BF98B474C85C075338D773256E8????????83C4048D4C240C56E8????????8B0D????????8D44240C50E8????????85C089474C";
    pub const SD_NODE_OFF: usize = 9; // imm8: the sprite's texture-node field (0x4c)
    pub const SD_NAME_OFF: usize = 16; // imm8: the sprite's texture-name field (0x32)
    pub const SD_TEX_MGR: usize = 38; // imm32: address of the texture manager pointer
    pub const SD_LEN: usize = 57;

    // Sprite part (a group of sprites): list head, count, extent.
    pub const PART_LIST: u32 = 0x04; // first list node
    pub const PART_COUNT: u32 = 0x14; // i32
    pub const PART_X0: u32 = 0x20; // i16 extent
    pub const PART_X1: u32 = 0x22;
    pub const PART_Y0: u32 = 0x24;
    pub const PART_Y1: u32 = 0x26;
    // List node (the engine's generic list, as the menu list): next, item, dead.
    pub const NODE_NEXT: u32 = 0x00;
    pub const NODE_ITEM: u32 = 0x10;
    pub const NODE_DEAD: u32 = 0x14; // byte
    pub const MAX_SPRITES: usize = 16;
    // Sprite: texture name, lazily resolved texture node, four vertices
    // (XYZRHW|DIFFUSE|TEX1, 0x1c bytes), corner offsets.
    pub const SPRITE_NAME: u32 = 0x32; // 16 bytes, lower-cased before lookup
    pub const SPRITE_NODE: u32 = 0x4c;
    pub const SPRITE_VERTS: u32 = 0x50;
    pub const VERT_STRIDE: u32 = 0x1c;
    pub const VERT_U: u32 = 0x14;
    pub const VERT_V: u32 = 0x18;
    pub const SPRITE_XS: u32 = 0xc0; // 4 × i16
    pub const SPRITE_YS: u32 = 0xc8; // 4 × i16
    pub const NAME_LEN: usize = 16;
    // Texture manager (`[TEX_MGR]`): list head at +8; node: name, flags
    // (bit 3 = dead), next, the Direct3D texture (and an alternate).
    pub const TEX_LIST_HEAD: u32 = 0x08;
    pub const TEX_NAME: u32 = 0x0c;
    pub const TEX_FLAGS: u32 = 0x2c;
    pub const TEX_DEAD_BIT: u32 = 1 << 3;
    pub const TEX_NEXT: u32 = 0x38;
    pub const TEX_TEXTURE: u32 = 0x40;
    pub const TEX_TEXTURE_ALT: u32 = 0x44;
    pub const MAX_TEXTURES: usize = 8192;
}

/// Texture factory / decoder vtables (stdcall, object first).
pub mod tex {
    pub const FACTORY_CREATE_DECODER: u32 = 0x38; // (factory, &decoder)
    pub const DECODER_RELEASE: u32 = 0x08; // (decoder)
    pub const DECODER_INIT_MEMORY: u32 = 0x40; // (decoder, ptr, size)
    pub const SPRITE_DWORDS: usize = 11; // 0x2c bytes
}

/// FFXiMain.dll menu system (client of 2026-10-21), RVAs.
pub mod ffx {
    pub const MGR_RVA: u32 = 0x621838; // menu manager: +0 list head, +0x54 focus
    pub const NAME_RVA: u32 = 0x35d2c0; // "menu    mapframe", 16 bytes
    pub const GUARD_RVA: u32 = 0x0b25b4; // 68 <name> B9 <mgr> ...
    pub const NODE_NEXT: u32 = 0x00;
    pub const NODE_ITEM: u32 = 0x10;
    pub const NODE_DEAD: u32 = 0x14; // byte
    pub const MENU_HDR: u32 = 0x04;
    pub const MENU_STATE: u32 = 0x10; // 0xe = closed
    pub const MENU_FLAGS: u32 = 0x34;
    pub const MENU_VIS: u32 = 0x6e; // byte, 0 while shown
    pub const HDR_NAME: u32 = 0x46;
    pub const STATE_CLOSED: u32 = 0xe;
    pub const MGR_FOCUS: u32 = 0x54;

    // The map view state hangs off the mapframe object (found 2026-10-22 by
    // diffing the object while panning/zooming, then read in the decompiled
    // open routine `FUN_0bed9a50` / clamp `FUN_0becf990` / zoom `FUN_0becdee0`
    // of the 2026-10-22 image dump; see plugin-internals.md "FFXiMain menus").
    pub const MENU_VIEW: u32 = 0x0c; // pointer to the view struct
    pub const VIEW_PAN_X: u32 = 0x24; // f32, map px: visible left = pan - base
    pub const VIEW_PAN_Y: u32 = 0x28;
    pub const VIEW_BASE_X: u32 = 0x54; // i16, the pan value for image x = 0
    pub const VIEW_BASE_Y: u32 = 0x56;
    pub const VIEW_ZOOM: u32 = 0x58; // f32, UI units per map px
    pub const VIEW_ZOOM_MIN: u32 = 0x60; // f32 (= UI width / 512)
    pub const VIEW_ZOOM_MAX: u32 = 0x64;
    /// Menu-space ("UI") size as two i16 (w, h); the origin pair sits 4 bytes
    /// before it. Zoom min = (w - origin_x) / 512.
    pub const UI_SIZE_RVA: u32 = 0x3018b8;
    pub const UI_ORIGIN_RVA: u32 = 0x3018b4;
}

/// LuaCore.dll (diagnostics only).
pub const LUACORE_CTX_RVA: u32 = 0x1ca420;

/// Visible-frame margins of the stock ring art (resource 101): the solid line
/// spans rows/cols 19..228 of 248 -> 19/248 and 38/248.
pub const ROUND_INSETS: [f32; 4] = [0.0766129, 0.1532258, 0.0766129, 0.1532258];

/// Half the thickness of the frame art's solid line, as a fraction of the
/// quad: the line is 5 of 248 texels (ring and square art alike), so its
/// middle lies this far inside the visible-frame edge the insets describe.
pub const FRAME_LINE_HALF: f32 = 2.5 / 248.0;

/// Tracking marker: arm thickness as a fraction of the arm half-length, and
/// the dark outline width, in minimap units (scaled by `PPU` like the dots).
pub const PLUS_THICK_RATIO: f32 = 0.25;
pub const PLUS_OUTLINE_UNITS: f32 = 1.0;

/// Point-of-interest glyphs: the dark outline width, minimap units.
pub const ICON_OUTLINE_UNITS: f32 = 1.0;
/// On the full map the pointer is over an icon when it is within the
/// icon's half size plus this many screen px of its centre (Chebyshev).
/// Generous: the icons are small and the pointer need not be exact.
pub const ICON_HOVER_SLACK_PX: f32 = 8.0;
/// The client's sprites are drawn with MODULATE2X, so a colour channel of
/// 0x80 is neutral, and the textures' alpha is on a 0..0x80 scale (drawn
/// with a plain modulate and a white diffuse they came out half
/// transparent). The doubling has to bring a 0x80 texel to opaque, so the
/// diffuse alpha is 0xff × opacity (an 0x80 diffuse alpha cancelled the
/// doubling and left them half transparent again, seen 2026-10-30).
/// Locked points are dimmed to `ICON_LOCKED_RGB` and get
/// `ICON_LOCKED_ALPHA_PCT` of the alpha.
pub const ICON_ART_RGB: u32 = 0x80;
pub const ICON_ART_ALPHA: u32 = 0xff;
pub const ICON_LOCKED_RGB: u32 = 0x48;
pub const ICON_LOCKED_ALPHA_PCT: u32 = 60;
/// Locked points blink like the game's map: shown for the first
/// `ICON_BLINK_ON_MS` of every `ICON_BLINK_PERIOD_MS`.
pub const ICON_BLINK_PERIOD_MS: u32 = 1000;
pub const ICON_BLINK_ON_MS: u32 = 500;

/// Overlay constants.
pub const OVERLAY_ELEMENT: &str = "__FFXIDB_COORDS__";
pub const BG_BORDER_PX: f32 = 4.0;
pub const POINTER_GAP_PX: f32 = 20.0;
/// Pointer mode: the overlay stays hidden until the mouse moves, and after
/// this long without a move it fades out over `POINTER_FADE_MS`.
pub const POINTER_IDLE_MS: u32 = 5000;
pub const POINTER_FADE_MS: u32 = 500;
pub const FONT_WEIGHT_NORMAL: u32 = 400;
pub const DEFAULT_FONT: &str = "Consolas";
pub const FALLBACK_FONT: &str = "Arial";
