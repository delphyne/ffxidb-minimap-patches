//! Every number that was reverse-engineered out of a binary, in one place.
//! All are for FFXIDB.dll v1.2.3.14, the Hook.dll shipped with it (md5
//! `ff0f1df1...`), and the FFXiMain.dll of 2026-10-21. The sources and the
//! reasoning are in docs/plugin-internals.md; this file only restates them.

/// Fields of the `FfxiDB` object (`this`).
pub mod this {
    pub const FRAME_LEFT: u32 = 0x000; // f32, screen px, top-left of the frame quad
    pub const FRAME_TOP: u32 = 0x004;
    pub const PPU: u32 = 0x008; // f32, pixels per unit (Scale * UI scale)
    pub const MAP_U_PER_PX: u32 = 0x014; // f32, texture u per map px (1/512)
    pub const MAP_U_PER_SCREEN_PX: u32 = 0x018; // f32, texture u per screen px (1/512 / zoom * 0.5)
    pub const CENTER_X: u32 = 0x01c; // f32, minimap centre, screen px (FRAME_LEFT + w/2)
    pub const CENTER_Y: u32 = 0x020;
    pub const DIAMETER: u32 = 0x024; // f32, map diameter in units; clip radius = DIAMETER * PPU / 2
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
    pub const CORE: u32 = 0x230; // core/render context
    pub const MAP_LOADED: u32 = 0x238; // byte
    pub const CORE_UNLOAD: u32 = 0x378; // the copy of the core pointer OnUnload uses
    pub const SQUARE_FLAG: u32 = 0x383; // byte, added by the patch (was padding)
}

/// Fields of the core context (`*(this + CORE)`).
pub mod core {
    pub const TEXT_SERVICE: u32 = 0x04;
    pub const CHAT_SERVICE: u32 = 0x08;
    pub const MAP_DATA: u32 = 0x10; // `this` for FUN_map_coords
    pub const ENTITY_ARRAY: u32 = 0x24; // u32[0x900] entity pointers
    pub const PLAYER: u32 = 0x2c; // -> struct whose +4 is the player's index
    pub const SETTINGS_TREE: u32 = 0xb8;
}

/// Stock FFXIDB routines, as RVAs from the DLL's load address.
pub mod rva {
    pub const SETTINGS_NODE: u32 = 0x014600; // thiscall(tree, &std::string key) -> node
    pub const GET_BOOL: u32 = 0x0262d0; // thiscall(node) -> al
    pub const SET_BOOL: u32 = 0x026170; // thiscall(node, &bool)
    pub const SPRITE_CREATE: u32 = 0x0675a0; // stdcall(out, device, factory, decoder): ends in `ret 0x10`
    pub const SPRITE_STORE: u32 = 0x0677e0; // thiscall(dest, &tmp)
    pub const MAP_COORDS: u32 = 0x022620; // thiscall(core+0x10, float out[2], entity)
    pub const SAVE_ALL: u32 = 0x0238d0; // thiscall(tree): rewrite settings/FFXIDB.xml
    pub const XML_ELEM_CTOR: u32 = 0x075e70; // thiscall(temp, const char*) TiXmlElement
    pub const XML_COMMENT_CTOR: u32 = 0x013990; // thiscall(temp, const char*) TiXmlComment
    pub const XML_INSERT: u32 = 0x076110; // thiscall(parent, const TiXmlNode*) InsertEndChild
    pub const XML_ELEM_DTOR: u32 = 0x075910; // thiscall(temp)
    pub const XML_ATTR_DTOR: u32 = 0x03aa70; // thiscall(temp + 0x40)
    pub const XML_NODE_DTOR: u32 = 0x0761e0; // thiscall(temp)
    pub const VT_XML_ELEM: u32 = 0x0b7294; // TiXmlElement vftable
    pub const VT_XML_TEXT: u32 = 0x0b001c; // TiXmlText vftable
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

    /// Hook.dll RVAs (relocated at run time; see `hookdll`).
    pub const VTBL_RVA: u32 = 0x1861c4;
    pub const SET_LOCATION_RVA: u32 = 0x077fd0;
    pub const UPDATE_RVA: u32 = 0x0789b0; // thiscall(el)
    pub const DRAW_RVA: u32 = 0x0796e0; // thiscall(el)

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
/// drawer (`1006ddb0`) passes to them.
pub mod device {
    pub const SET_TEXTURE: u32 = 0x0f4; // (dev, stage, texture)
    pub const SET_STAGE_STATE: u32 = 0x0fc; // (dev, stage, D3DTSS_*, value)
    pub const DRAW_PRIMITIVE_UP: u32 = 0x120; // (dev, D3DPT_*, primitive count, vertices, stride)
    pub const SET_FVF: u32 = 0x130; // (dev, D3DFVF_*)

    pub const FVF_XYZRHW_DIFFUSE: u32 = 0x44;
    pub const VERTEX_STRIDE: u32 = 20; // x y z rhw (f32) + diffuse (u32)
    pub const PT_TRIANGLELIST: u32 = 4;
    pub const TSS_COLOROP: u32 = 1;
    pub const TSS_COLORARG1: u32 = 2;
    pub const TSS_ALPHAOP: u32 = 4;
    pub const TSS_ALPHAARG1: u32 = 5;
    pub const TOP_SELECTARG1: u32 = 2;
    pub const TA_DIFFUSE: u32 = 0;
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

/// Overlay constants.
pub const OVERLAY_ELEMENT: &str = "__FFXIDB_COORDS__";
pub const BG_BORDER_PX: f32 = 4.0;
pub const POINTER_GAP_PX: f32 = 20.0;
pub const FONT_WEIGHT_NORMAL: u32 = 400;
pub const DEFAULT_FONT: &str = "Consolas";
pub const FALLBACK_FONT: &str = "Arial";
