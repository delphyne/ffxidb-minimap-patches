//! The real [`Host`]: the plugin object, the stock FFXIDB routines, Hook.dll's
//! text element, the Windower core services and FFXiMain, all through raw
//! pointers. Every offset comes from [`crate::offsets`]; every call mirrors
//! one the stock plugin (or the former assembly) makes. This is the only
//! file, with `debug.rs`, that dereferences game memory.

use std::mem::transmute;
use std::ptr::{copy_nonoverlapping, read_unaligned, write_unaligned};

use crate::art;
use crate::full::View;
use crate::hookdll::{self, HookRoutines};
use crate::host::{Diag, Host, Style, TexVertex};
use crate::layout::Frame;
use crate::marker::{ColorVertex, Minimap};
use crate::mem::Mem;
use crate::menu::{FfxState, MapView};
use crate::msvc::SsoString;
use crate::offsets::tex::*;
use crate::offsets::{core, text, this as fld, FALLBACK_FONT, FONT_WEIGHT_NORMAL, OVERLAY_ELEMENT};
use crate::offsets::{device, gfx, tixml};
use crate::overlay::Overlay;
use crate::pad::PadState;
use crate::poi::{ready_block, Entry, MapRecord, PoiState};
use crate::sprites::{IconArt, SpriteState};
use crate::stock::Routines;
use crate::widescan::{Tracking, WsState};
use crate::winapi::{image_size, module_base, query};
use crate::xml::{write_blocks, XmlSink};
use crate::{api, debug};

// ---------------------------------------------------------------------------
// raw memory

/// The process itself. Reads of bad pointers fault, exactly as the stock code
/// (and the assembly) would.
pub struct RealMem;

impl Mem for RealMem {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        unsafe { copy_nonoverlapping(addr as usize as *const u8, out.as_mut_ptr(), out.len()) };
        true
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        unsafe { copy_nonoverlapping(data.as_ptr(), addr as usize as *mut u8, data.len()) };
        true
    }
}

#[inline]
pub fn rd8(a: u32) -> u8 {
    unsafe { read_unaligned(a as usize as *const u8) }
}
#[inline]
pub fn rd32(a: u32) -> u32 {
    unsafe { read_unaligned(a as usize as *const u32) }
}
#[inline]
pub fn rdf(a: u32) -> f32 {
    f32::from_bits(rd32(a))
}
#[inline]
pub fn wr8(a: u32, v: u8) {
    unsafe { write_unaligned(a as usize as *mut u8, v) }
}
#[inline]
pub fn wrf(a: u32, v: f32) {
    unsafe { write_unaligned(a as usize as *mut u32, v.to_bits()) }
}

/// `[[obj] + slot]`: a method pointer out of an object's vtable.
#[inline]
fn vslot(obj: u32, slot: u32) -> u32 {
    rd32(rd32(obj) + slot)
}

/// NUL-terminated copy of a string for the engine (interior NULs dropped).
fn cstr(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.bytes().filter(|&b| b != 0).collect();
    v.push(0);
    v
}

// ---------------------------------------------------------------------------
// calling conventions
//
// Stock FFXIDB helpers are MSVC thiscall (ecx = this, rest on the stack,
// callee cleans). Engine/Hook.dll interface methods are stdcall with the
// object as the first stack argument ("push args, push object last").
// `sprite_create` is stdcall too (it ends in `ret 0x10`; the old shim's
// `add esp, 0x10` after it was wrong and only survived behind a
// `mov esp, ebp` epilogue). Declaring it cdecl here popped 16 bytes twice
// per map load and returned `map_loaded` into garbage (2026-10-22).

type ThisCall0 = unsafe extern "thiscall" fn(this: u32);
type SettingsNodeFn = unsafe extern "thiscall" fn(tree: u32, key: *const SsoString) -> u32;
type GetBoolFn = unsafe extern "thiscall" fn(node: u32) -> u8;
type SetBoolFn = unsafe extern "thiscall" fn(node: u32, value: *const u8);
type MapCoordsFn =
    unsafe extern "thiscall" fn(mapdata: u32, out: *mut [f32; 2], entity: u32) -> *mut f32;
type MapRecordFn = unsafe extern "thiscall" fn(mapdata: u32, zone: u32, submap: u32) -> u32;
type SpriteCreateFn =
    unsafe extern "system" fn(out: *mut u32, device: u32, factory: u32, decoder: u32) -> *mut u32;
type SpriteStoreFn = unsafe extern "thiscall" fn(dest: *mut u32, tmp: *mut u32) -> *mut u32;
/// FFXiMain's resource lookup: `mov ecx,[mgr]; push id; call` (ret 4).
type ResLookupFn = unsafe extern "thiscall" fn(mgr: u32, id: u32) -> u32;
type XmlCtorFn = unsafe extern "thiscall" fn(temp: *mut u8, text: *const u8) -> *mut u8;
type XmlInsertFn = unsafe extern "thiscall" fn(parent: u32, node: *const u8) -> u32;
type XmlDtorFn = unsafe extern "thiscall" fn(temp: *mut u8);
type ToElementFn = unsafe extern "thiscall" fn(node: u32) -> u32;

type Std1 = unsafe extern "system" fn(u32) -> u32;
type Std2 = unsafe extern "system" fn(u32, u32) -> u32;
type Std3 = unsafe extern "system" fn(u32, u32, u32) -> u32;
type Std4 = unsafe extern "system" fn(u32, u32, u32, u32) -> u32;
type Std5 = unsafe extern "system" fn(u32, u32, u32, u32, u32) -> u32;
type StdF1 = unsafe extern "system" fn(u32, f32) -> u32;
type StdF2 = unsafe extern "system" fn(u32, f32, f32) -> u32;
type StdOut2 = unsafe extern "system" fn(u32, *mut f32, *mut f32) -> u32;

macro_rules! at {
    ($t:ty, $addr:expr) => {
        transmute::<u32, $t>($addr)
    };
}

/// Indices of the full-screen map's sprites in `Glue::sprites`.
const FULL_MASK: usize = 2;
const FULL_FRAME: usize = 3;

// ---------------------------------------------------------------------------
// persistent glue state (lives in the exports' static, across frames)

pub struct Glue {
    /// The overlay text element, 0 until created.
    pub label: u32,
    pub hk: Option<HookRoutines>,
    /// The stock routines, resolved by signature at `init` (`stock.rs`);
    /// None until then, and the exports run no hook while it is.
    pub stock: Option<Routines>,
    /// Square sprites ([`api::TEX_MASK`], [`api::TEX_FRAME`]) then the
    /// full-screen map's (white mask, clear frame); dword 0 is the texture.
    /// Boxed so their address is stable for the engine.
    pub sprites: Box<[[u32; SPRITE_DWORDS]; 4]>,
    pub sprites_ok: bool,
    pub full_sprites_ok: bool,
    pub ffx: FfxState,
    /// FFXiMain's wide-scan tracking state (resolved once by signature).
    pub ws: WsState,
    /// FFXiMain's map points of interest (resolved once; table per zone).
    pub poi: PoiState,
    /// FFXiMain's gamepad state (the full map's cancel button).
    pub pad: PadState,
    /// FFXiMain's UI sprites the map icons are borrowed from.
    pub art: SpriteState,
    /// `SetFont(el, 2, names)` keeps pointing at these, so they are stable too.
    font_buf: Box<[u8; 64]>,
    font_list: Box<[u32; 4]>,
}

static FALLBACK_FONT_Z: &[u8] = b"Arial\0";
const _: () = assert!(FALLBACK_FONT.len() + 1 == FALLBACK_FONT_Z.len());

impl Default for Glue {
    fn default() -> Self {
        Glue {
            label: 0,
            hk: None,
            stock: None,
            sprites: Box::new([[0; SPRITE_DWORDS]; 4]),
            sprites_ok: false,
            full_sprites_ok: false,
            ffx: FfxState::default(),
            ws: WsState::default(),
            poi: PoiState::default(),
            pad: PadState::default(),
            art: SpriteState::default(),
            font_buf: Box::new([0; 64]),
            font_list: Box::new([0; 4]),
        }
    }
}

// ---------------------------------------------------------------------------
// the host

pub struct RealHost<'a> {
    /// The FfxiDB object (0 for the two hooks that have none: load/save).
    pub this: u32,
    /// Load address of the patched FFXIDB.dll.
    pub base: u32,
    pub glue: &'a mut Glue,
    /// Set by `save_settings`; the export performs the save after the state
    /// lock is released, because the stock save re-enters us (`save_global`).
    pub save_requested: bool,
}

impl<'a> RealHost<'a> {
    pub fn new(this: u32, base: u32, glue: &'a mut Glue) -> Self {
        RealHost {
            this,
            base,
            glue,
            save_requested: false,
        }
    }

    fn core(&self) -> u32 {
        rd32(self.this + fld::CORE)
    }

    /// The stock routines; the exports only build a host once they resolved.
    fn stock(&self) -> &Routines {
        self.glue.stock.as_ref().expect("stock routines resolved")
    }

    /// The settings tree object lives *inside* the core context.
    fn settings_tree(&self) -> u32 {
        self.core() + core::SETTINGS_TREE
    }

    fn settings_node(&self, key: &str) -> Option<u32> {
        let key = SsoString::new(key)?;
        unsafe {
            Some(at!(SettingsNodeFn, self.stock().settings_node)(
                self.settings_tree(),
                &key,
            ))
        }
    }

    fn el(&self) -> u32 {
        self.glue.label
    }

    // --- element lifecycle (called from the exports) -----------------------

    /// GetOrCreate the overlay element, resolve Hook.dll's routines, set the
    /// weight. Idempotent: the collection returns the existing element.
    pub fn create_element(&mut self) {
        let svc = rd32(self.core() + core::TEXT_SERVICE);
        let name = cstr(OVERLAY_ELEMENT);
        unsafe {
            let coll = at!(Std1, vslot(svc, text::SERVICE_GET_COLLECTION))(svc);
            let el =
                at!(Std2, vslot(coll, text::COLLECTION_GET_OR_CREATE))(coll, name.as_ptr() as u32);
            self.glue.label = el;
            let hook = module_base("Hook.dll");
            self.glue.hk = hookdll::resolve(&RealMem, el, hook, &image_copy(hook));
            if el != 0 {
                at!(Std2, vslot(el, text::SET_WEIGHT))(el, FONT_WEIGHT_NORMAL);
            }
        }
    }

    /// Delete the element the way the stock OnUnload deletes its own label.
    pub fn delete_element(&mut self) {
        let svc = rd32(self.core() + core::TEXT_SERVICE);
        let name = cstr(OVERLAY_ELEMENT);
        unsafe {
            let coll = at!(Std1, vslot(svc, text::SERVICE_GET_COLLECTION))(svc);
            at!(Std2, vslot(coll, text::COLLECTION_DELETE))(coll, name.as_ptr() as u32);
        }
        self.glue.label = 0;
        self.glue.hk = None;
    }

    // --- square sprites ----------------------------------------------------

    /// Decode the embedded PNGs into sprites through the plugin's own texture
    /// factory (the path the stock resources 101..106 take). Runs on every
    /// map load, like the stock sprites.
    pub fn build_sprites(&mut self) {
        self.glue.sprites_ok = false;
        self.glue.full_sprites_ok = false;
        // `this + TEX_FACTORY` holds a POINTER to the holder struct
        // {[0] factory, [8] device}; the stock code (and the old shim) read
        // `[[this+0x210]]`, not `[this+0x210]`.
        let holder = rd32(self.this + fld::TEX_FACTORY);
        if holder == 0 {
            return;
        }
        let factory = rd32(holder);
        let device = rd32(holder + 8);
        if factory == 0 {
            return;
        }
        let r = *self.stock();
        let mut ok = true;
        for (i, png) in [(FULL_MASK, art::WHITE_PNG), (FULL_FRAME, art::CLEAR_PNG)] {
            ok &=
                unsafe { make_sprite(&r, factory, device, png, self.glue.sprites[i].as_mut_ptr()) };
        }
        self.glue.full_sprites_ok = ok;
        if !art::HAVE_ART {
            return;
        }
        let mut ok = true;
        for (i, png) in [
            (api::TEX_MASK as usize, art::MASK_PNG),
            (api::TEX_FRAME as usize, art::FRAME_PNG),
        ] {
            ok &=
                unsafe { make_sprite(&r, factory, device, png, self.glue.sprites[i].as_mut_ptr()) };
        }
        self.glue.sprites_ok = ok;
    }

    /// Release the square textures (store an empty sprite over each).
    pub fn release_sprites(&mut self) {
        let sprite_store = self.stock().sprite_store;
        for s in self.glue.sprites.iter_mut() {
            if s[0] != 0 {
                let mut empty = [0u32; SPRITE_DWORDS];
                unsafe { at!(SpriteStoreFn, sprite_store)(s.as_mut_ptr(), empty.as_mut_ptr()) };
            }
        }
        self.glue.sprites_ok = false;
        self.glue.full_sprites_ok = false;
    }

    /// The texture to bind for `which`: the full-screen map's (no mask, no
    /// frame) while that is on, the square art in square mode; else None
    /// (bind the stock texture).
    pub fn texture_override(&self, which: u32, full: bool) -> Option<u32> {
        if (which as usize) >= 2 {
            return None;
        }
        if full && self.glue.full_sprites_ok {
            return Some(self.glue.sprites[FULL_MASK + which as usize][0]);
        }
        if self.square_flag() && self.glue.sprites_ok {
            Some(self.glue.sprites[which as usize][0])
        } else {
            None
        }
    }

    /// The map quad's blend while the full map is on, set at the mask bind
    /// (the last call before RenderImpl draws the quad, after its own stage
    /// setup) and put back at the frame bind. The stock setup samples the
    /// map texture with a border address mode and an opaque black border
    /// colour, and takes the quad's alpha from the diffuse alone (stage 0
    /// `SELECTARG1 DIFFUSE`, stage 1 `MODULATE CURRENT, TEXTURE` by the
    /// mask), so the quad outside the map image comes out solid black.
    /// The border colour is made transparent and the texture's alpha is
    /// what tells the image from the border: stage 0 takes `4 × alpha²`
    /// saturated (`MODULATE4X TEXTURE, TEXTURE`: 1 for any alpha of half
    /// or more, 0 at the border), stage 1 multiplies that by the diffuse
    /// (the opacity byte) in place of the mask, which on the full map is
    /// plain white anyway. The saturation matters: a first version
    /// modulated the diffuse by the texture's alpha directly and the map
    /// drew at about half the opacity set, the client's map textures
    /// carrying 0x80 as their opaque alpha like its sprites (2026-11-01).
    /// Stage 1's argument goes back to the mask at the frame bind (the
    /// frame quad and everything after draw as stock); stage 0 the dot
    /// drawer re-sets before the frame quad, and RenderImpl sets every
    /// state again next frame.
    pub fn full_map_blend(&self, which: u32) {
        let dev = rd32(self.this + fld::DEVICE);
        if dev == 0 {
            return;
        }
        unsafe {
            let stage = at!(Std4, vslot(dev, device::SET_STAGE_STATE));
            if which == api::TEX_MASK {
                stage(dev, 0, device::TSS_ALPHAOP, device::TOP_MODULATE4X);
                stage(dev, 0, device::TSS_ALPHAARG1, device::TA_TEXTURE);
                stage(dev, 0, device::TSS_ALPHAARG2, device::TA_TEXTURE);
                stage(dev, 0, device::TSS_BORDERCOLOR, 0);
                stage(dev, 1, device::TSS_ALPHAARG2, device::TA_DIFFUSE);
            } else {
                stage(dev, 1, device::TSS_ALPHAARG2, device::TA_TEXTURE);
            }
        }
    }

    // --- settings file -----------------------------------------------------

    /// Append the patch's blocks under `global` with the plugin's TinyXML.
    pub fn save_blocks(
        &mut self,
        global: u32,
        coords: &crate::settings::Coords,
        track: &crate::settings::Track,
        icons: &crate::settings::Icons,
        full: &crate::settings::Full,
    ) {
        let mut sink = RealXml { r: *self.stock() };
        write_blocks(&mut sink, global, coords, track, icons, full);
    }
}

/// A copy of a loaded module's image, RVA-indexed, with zeros where a page is
/// not readable (what `coords dumpimg` writes to disk). FFXiMain is packed on
/// disk, so its code can only be searched in memory.
pub fn image_copy(img: u32) -> Vec<u8> {
    let size = image_size(img);
    if img == 0 || size == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; size as usize];
    let end = img + size;
    let mut a = img;
    while a < end {
        let Some(r) = query(a) else { break };
        let stop = r.end.min(end);
        if r.readable {
            RealMem.read(a, &mut out[(a - img) as usize..(stop - img) as usize]);
        }
        a = stop;
    }
    out
}

/// One XYZRHW + diffuse vertex as `FVF_XYZRHW_DIFFUSE` lays it out.
#[repr(C)]
struct RhwVertex {
    x: f32,
    y: f32,
    z: f32,
    rhw: f32,
    color: u32,
}

const _: () = assert!(std::mem::size_of::<RhwVertex>() == device::VERTEX_STRIDE as usize);

/// One XYZRHW + diffuse + tex1 vertex as `FVF_XYZRHW_DIFFUSE_TEX1` lays it out.
#[repr(C)]
struct RhwTexVertex {
    x: f32,
    y: f32,
    z: f32,
    rhw: f32,
    color: u32,
    u: f32,
    v: f32,
}

const _: () = assert!(std::mem::size_of::<RhwTexVertex>() == device::TEX_VERTEX_STRIDE as usize);

/// Decode one PNG into `dest` through the plugin's texture factory: create a
/// decoder, feed it the bytes, build the sprite, release the decoder, store.
/// The path the stock resources 101..106 take.
unsafe fn make_sprite(r: &Routines, factory: u32, device: u32, png: &[u8], dest: *mut u32) -> bool {
    let mut decoder: u32 = 0;
    at!(
        unsafe extern "system" fn(u32, *mut u32),
        vslot(factory, FACTORY_CREATE_DECODER)
    )(factory, &mut decoder);
    if decoder == 0 {
        return false;
    }
    at!(
        unsafe extern "system" fn(u32, *const u8, u32),
        vslot(decoder, DECODER_INIT_MEMORY)
    )(decoder, png.as_ptr(), png.len() as u32);
    let mut tmp = [0u32; SPRITE_DWORDS];
    at!(SpriteCreateFn, r.sprite_create)(tmp.as_mut_ptr(), device, factory, decoder);
    at!(
        unsafe extern "system" fn(u32),
        vslot(decoder, DECODER_RELEASE)
    )(decoder);
    at!(SpriteStoreFn, r.sprite_store)(dest, tmp.as_mut_ptr());
    read_unaligned(dest) != 0
}

/// The graphics-info object (back-buffer and UI sizes), the way
/// LoadMapForZone gets it: the text service's vtable slot 0.
pub fn gfx_info(this: u32) -> u32 {
    let core = rd32(this + fld::CORE);
    if core == 0 {
        return 0;
    }
    let svc = rd32(core + core::TEXT_SERVICE);
    if svc == 0 {
        return 0;
    }
    unsafe { at!(Std1, vslot(svc, gfx::GET_INFO))(svc) }
}

/// The stock texture for `which`, straight off the object (what the stock
/// `push [esi+field]` would have bound).
pub fn stock_texture(this: u32, which: u32) -> u32 {
    match which {
        api::TEX_MASK => rd32(this + fld::MASK_SPRITE),
        _ => rd32(this + fld::FRAME_SPRITE),
    }
}

/// Console print with nothing but the plugin object (for failure reports).
pub fn print_raw(this: u32, line: &str) {
    let core = rd32(this + fld::CORE);
    let svc = rd32(core + core::CHAT_SERVICE);
    let s = cstr(line);
    unsafe { at!(Std2, vslot(svc, text::CHAT_PRINT))(svc, s.as_ptr() as u32) };
}

/// The stock full settings rewrite (what `//ffxidb save` does). It calls back
/// into `save_global`, so it must not run while the state lock is held.
pub fn save_all_raw(this: u32, save_all: u32) {
    let tree = rd32(this + fld::CORE) + core::SETTINGS_TREE;
    unsafe { at!(ThisCall0, save_all)(tree) };
}

impl RealHost<'_> {
    /// Resolve the gamepad addresses once; false when FFXiMain is not there.
    fn pad_init(&mut self) -> bool {
        let img = module_base("FFXiMain.dll");
        if img == 0 {
            return false;
        }
        self.glue.pad.init(img, || image_copy(img));
        true
    }

    /// Put the game's XInput slot back (unload: nothing of this DLL may stay
    /// referenced from the game).
    pub fn pad_unhook(&mut self) {
        unsafe { crate::xhook::uninstall() };
    }
}

impl Host for RealHost<'_> {
    fn square_flag(&self) -> bool {
        rd8(self.this + fld::SQUARE_FLAG) & 1 != 0
    }
    fn set_square_flag(&mut self, on: bool) {
        wr8(self.this + fld::SQUARE_FLAG, on as u8);
    }
    fn square_art_ready(&self) -> bool {
        self.glue.sprites_ok
    }
    fn frame(&self) -> Frame {
        Frame {
            left: rdf(self.this + fld::FRAME_LEFT),
            top: rdf(self.this + fld::FRAME_TOP),
            ppu: rdf(self.this + fld::PPU),
            w_units: rdf(self.this + fld::FRAME_W),
            h_units: rdf(self.this + fld::FRAME_H),
        }
    }
    fn read_view(&self) -> View {
        View {
            left: rdf(self.this + fld::FRAME_LEFT),
            top: rdf(self.this + fld::FRAME_TOP),
            ppu: rdf(self.this + fld::PPU),
            u_per_screen_px: rdf(self.this + fld::MAP_U_PER_SCREEN_PX),
            center: (
                rdf(self.this + fld::CENTER_X),
                rdf(self.this + fld::CENTER_Y),
            ),
            diameter: rdf(self.this + fld::DIAMETER),
            map_h: rdf(self.this + fld::MAP_H),
            frame: (rdf(self.this + fld::FRAME_W), rdf(self.this + fld::FRAME_H)),
            opacity: rd8(self.this + fld::OPACITY),
        }
    }
    fn set_view(&mut self, v: &View) {
        wrf(self.this + fld::FRAME_LEFT, v.left);
        wrf(self.this + fld::FRAME_TOP, v.top);
        wrf(self.this + fld::PPU, v.ppu);
        wrf(self.this + fld::MAP_U_PER_SCREEN_PX, v.u_per_screen_px);
        wrf(self.this + fld::CENTER_X, v.center.0);
        wrf(self.this + fld::CENTER_Y, v.center.1);
        wrf(self.this + fld::DIAMETER, v.diameter);
        wrf(self.this + fld::MAP_H, v.map_h);
        wrf(self.this + fld::FRAME_W, v.frame.0);
        wrf(self.this + fld::FRAME_H, v.frame.1);
        wr8(self.this + fld::OPACITY, v.opacity);
    }
    fn shift_center_uv(&mut self, du: f32, dv: f32) {
        wrf(
            self.this + fld::PLAYER_U,
            rdf(self.this + fld::PLAYER_U) + du,
        );
        wrf(
            self.this + fld::PLAYER_V,
            rdf(self.this + fld::PLAYER_V) + dv,
        );
    }
    fn offset_frame_origin(&mut self, dx: f32, dy: f32) {
        wrf(
            self.this + fld::FRAME_LEFT,
            rdf(self.this + fld::FRAME_LEFT) + dx,
        );
        wrf(
            self.this + fld::FRAME_TOP,
            rdf(self.this + fld::FRAME_TOP) + dy,
        );
    }
    fn screen_size(&self) -> Option<(f32, f32)> {
        let info = gfx_info(self.this);
        if info == 0 {
            return None;
        }
        let (w, h) = (
            rd32(info + gfx::BACKBUF_W) as i32,
            rd32(info + gfx::BACKBUF_H) as i32,
        );
        if (256..=16384).contains(&w) && (256..=16384).contains(&h) {
            Some((w as f32, h as f32))
        } else {
            None
        }
    }
    fn set_mouse(&mut self, x: f32, y: f32) {
        wrf(self.this + fld::MOUSE_X, x);
        wrf(self.this + fld::MOUSE_Y, y);
    }
    fn ui_scale(&self) -> f32 {
        rdf(self.this + fld::UI_SCALE)
    }
    fn mouse(&self) -> (f32, f32) {
        (rdf(self.this + fld::MOUSE_X), rdf(self.this + fld::MOUSE_Y))
    }
    fn now_ms(&self) -> u32 {
        unsafe { crate::winapi::GetTickCount() }
    }
    fn map_loaded(&self) -> bool {
        // RenderImpl's own test: a first version read the first byte alone
        // and took an area without a map for one with it (2026-11-01)
        rd8(self.this + fld::MAP_LOADED) != 0
            && rd8(self.this + fld::ZONE_READY) != 0
            && rd8(self.this + fld::MAP_READY) != 0
    }
    fn player_map_pos(&self) -> Option<(f32, f32)> {
        // entity = core->entities[core->player->index], then the stock
        // world -> map transform, as the dot placement does it
        let c = self.core();
        let player = rd32(c + core::PLAYER);
        let arr = rd32(c + core::ENTITY_ARRAY);
        if player == 0 || arr == 0 {
            return None;
        }
        let idx = rd32(player + 4);
        if !(1..=0x8ff).contains(&idx) {
            return None;
        }
        let entity = rd32(arr + idx * 4);
        if entity == 0 {
            return None;
        }
        let mut out = [0f32; 2];
        unsafe { at!(MapCoordsFn, self.stock().map_coords)(c + core::MAP_DATA, &mut out, entity) };
        Some((out[0], out[1]))
    }

    fn map_pos_of_world(&self, world: [f32; 3]) -> Option<(f32, f32)> {
        // The stock transform reads only the position floats of an entity
        // (+4 x, +8 z, +0xc y), so a bare record with those fields serves.
        let c = self.core();
        if c == 0 || rd32(c + core::MAP_DATA + 0x0c) == 0 {
            return None;
        }
        let fake: [u32; 4] = [
            0,
            world[0].to_bits(),
            world[1].to_bits(),
            world[2].to_bits(),
        ];
        let mut out = [0f32; 2];
        unsafe {
            at!(MapCoordsFn, self.stock().map_coords)(
                c + core::MAP_DATA,
                &mut out,
                fake.as_ptr() as u32,
            )
        };
        // the stock routine answers (0, 0) when no map record covers the
        // position (another floor, no map); that is never a real position
        if out[0] == 0.0 && out[1] == 0.0 {
            return None;
        }
        Some((out[0], out[1]))
    }

    fn minimap(&self) -> Minimap {
        Minimap {
            center: (
                rdf(self.this + fld::CENTER_X),
                rdf(self.this + fld::CENTER_Y),
            ),
            u_per_map_px: rdf(self.this + fld::MAP_U_PER_PX),
            u_per_screen_px: rdf(self.this + fld::MAP_U_PER_SCREEN_PX),
            player_uv: (
                rdf(self.this + fld::PLAYER_U),
                rdf(self.this + fld::PLAYER_V),
            ),
            radius_px: rdf(self.this + fld::DIAMETER) * rdf(self.this + fld::PPU) * 0.5,
        }
    }

    fn current_map(&self) -> Option<(u16, u32)> {
        // what UpdateImpl stored for the map it loaded: the submap index at
        // `this+0x22c`, the zone from the core's zone record
        if !self.map_loaded() {
            return None;
        }
        let c = self.core();
        if c == 0 {
            return None;
        }
        let zi = rd32(c + core::ZONE_INFO);
        if zi == 0 {
            return None;
        }
        let zone = unsafe { read_unaligned((zi + 2) as usize as *const u16) };
        let submap = rd32(self.this + fld::SUBMAP);
        if zone == 0 || submap > 0xff {
            return None;
        }
        Some((zone, submap))
    }

    fn map_record(&self, zone: u16, submap: u32) -> Option<MapRecord> {
        let c = self.core();
        if c == 0 || rd32(c + core::MAP_DATA) == 0 {
            return None;
        }
        let rec = unsafe {
            at!(MapRecordFn, self.stock().map_record)(c + core::MAP_DATA, zone as u32, submap)
        };
        if rec == 0 {
            return None;
        }
        let scale = rd8(rec + crate::offsets::poi::REC_SCALE);
        if scale == 0 {
            return None;
        }
        Some(MapRecord {
            scale,
            off_x: unsafe {
                read_unaligned((rec + crate::offsets::poi::REC_OFF_X) as usize as *const i16)
            },
            off_y: unsafe {
                read_unaligned((rec + crate::offsets::poi::REC_OFF_Y) as usize as *const i16)
            },
        })
    }

    fn poi_visible(&mut self, zone: u16, submap: u32) -> Option<Vec<(Entry, bool)>> {
        let img = module_base("FFXiMain.dll");
        if img == 0 {
            return None;
        }
        self.glue.poi.init(img, || image_copy(img));
        let a = self.glue.poi.addrs?;
        let mgr = rd32(a.mgr_ptr);
        if mgr == 0 {
            return None;
        }
        // the map window's own page fetch: thiscall(manager, id)
        let lookup = |id: u32| unsafe { at!(ResLookupFn, a.lookup_fn)(mgr, id) };
        let block = ready_block(&RealMem, &a)?;
        let table = self.glue.poi.refresh(&RealMem, zone, lookup)?;
        Some(
            table
                .on(zone, submap)
                .map(|e| (*e, e.unlocked(&RealMem, block)))
                .collect(),
        )
    }

    fn draw_triangles(&mut self, verts: &[ColorVertex]) {
        // The state and call sequence of the stock range-ring drawer
        // (`1006d2a0`): diffuse colour and alpha from the vertex, no texture,
        // XYZRHW|DIFFUSE vertices with the half-pixel offset and the z the
        // stock quads use (the depth test is live, see `device::STOCK_Z`). RenderImpl re-sets every state it needs at the start of the
        // next frame, and Hook.dll's text draw (which follows) sets its own.
        let dev = rd32(self.this + fld::DEVICE);
        if dev == 0 || verts.len() < 3 {
            return;
        }
        let buf: Vec<RhwVertex> = verts
            .iter()
            .map(|v| RhwVertex {
                x: v.x - 0.5,
                y: v.y - 0.5,
                z: device::STOCK_Z,
                rhw: 1.0,
                color: v.color,
            })
            .collect();
        unsafe {
            let stage = at!(Std4, vslot(dev, device::SET_STAGE_STATE));
            stage(dev, 0, device::TSS_COLOROP, device::TOP_SELECTARG1);
            stage(dev, 0, device::TSS_COLORARG1, device::TA_DIFFUSE);
            stage(dev, 0, device::TSS_ALPHAOP, device::TOP_SELECTARG1);
            stage(dev, 0, device::TSS_ALPHAARG1, device::TA_DIFFUSE);
            at!(Std3, vslot(dev, device::SET_TEXTURE))(dev, 0, 0);
            at!(Std2, vslot(dev, device::SET_FVF))(dev, device::FVF_XYZRHW_DIFFUSE);
            at!(Std5, vslot(dev, device::DRAW_PRIMITIVE_UP))(
                dev,
                device::PT_TRIANGLELIST,
                (buf.len() / 3) as u32,
                buf.as_ptr() as u32,
                device::VERTEX_STRIDE,
            );
        }
    }

    fn draw_textured(&mut self, texture: u32, verts: &[TexVertex]) {
        // Texture modulated by the diffuse colour (colour and alpha) with the
        // game's own doubling operation (its sprite textures are on a 0..0x80
        // scale), the dots' vertex format; the blend states RenderImpl set
        // still hold.
        let dev = rd32(self.this + fld::DEVICE);
        if dev == 0 || texture == 0 || verts.len() < 3 {
            return;
        }
        let buf: Vec<RhwTexVertex> = verts
            .iter()
            .map(|v| RhwTexVertex {
                x: v.x - 0.5,
                y: v.y - 0.5,
                z: device::STOCK_Z,
                rhw: 1.0,
                color: v.color,
                u: v.u,
                v: v.v,
            })
            .collect();
        unsafe {
            let stage = at!(Std4, vslot(dev, device::SET_STAGE_STATE));
            stage(dev, 0, device::TSS_COLOROP, device::TOP_MODULATE2X);
            stage(dev, 0, device::TSS_COLORARG1, device::TA_TEXTURE);
            stage(dev, 0, device::TSS_COLORARG2, device::TA_DIFFUSE);
            stage(dev, 0, device::TSS_ALPHAOP, device::TOP_MODULATE2X);
            stage(dev, 0, device::TSS_ALPHAARG1, device::TA_TEXTURE);
            stage(dev, 0, device::TSS_ALPHAARG2, device::TA_DIFFUSE);
            at!(Std3, vslot(dev, device::SET_TEXTURE))(dev, 0, texture);
            at!(Std2, vslot(dev, device::SET_FVF))(dev, device::FVF_XYZRHW_DIFFUSE_TEX1);
            at!(Std5, vslot(dev, device::DRAW_PRIMITIVE_UP))(
                dev,
                device::PT_TRIANGLELIST,
                (buf.len() / 3) as u32,
                buf.as_ptr() as u32,
                device::TEX_VERTEX_STRIDE,
            );
            at!(Std3, vslot(dev, device::SET_TEXTURE))(dev, 0, 0);
        }
    }

    fn frame_quad_states(&mut self) {
        // What the dot drawer set before the frame quad (stage 0 COLOROP and
        // ALPHAOP SELECTARG1, COLORARG1 and ALPHAARG1 TEXTURE), which the
        // frame quad (FVF 0x104, no diffuse) and the player marker are drawn
        // with. The two draw helpers above leave the stage modulating by the
        // diffuse, which with no diffuse in the vertices would double the
        // frame's colours. The FVF and the texture RenderImpl sets itself
        // right after the bind.
        let dev = rd32(self.this + fld::DEVICE);
        if dev == 0 {
            return;
        }
        unsafe {
            let stage = at!(Std4, vslot(dev, device::SET_STAGE_STATE));
            stage(dev, 0, device::TSS_COLOROP, device::TOP_SELECTARG1);
            stage(dev, 0, device::TSS_COLORARG1, device::TA_TEXTURE);
            stage(dev, 0, device::TSS_ALPHAOP, device::TOP_SELECTARG1);
            stage(dev, 0, device::TSS_ALPHAARG1, device::TA_TEXTURE);
        }
    }

    fn icon_art(&mut self, icon: u8) -> Option<IconArt> {
        let img = module_base("FFXiMain.dll");
        if img == 0 {
            return None;
        }
        self.glue.art.init(img, || image_copy(img));
        self.glue.art.art(&RealMem, icon)
    }

    fn widescan_tracking(&mut self) -> Option<Tracking> {
        let img = module_base("FFXiMain.dll");
        if img == 0 {
            return None;
        }
        self.glue.ws.init(|| image_copy(img));
        self.glue.ws.tracking(&RealMem)
    }

    fn pad_sticks(&mut self) -> Option<[f32; 4]> {
        if !self.pad_init() {
            return None;
        }
        // the intercept's raw thumbs when it is in place (the game's own
        // bytes are zeroed while capturing); the input object otherwise
        if let Some(t) = crate::xhook::thumbs() {
            return Some(t.map(|v| (v as f32 / 32767.0).clamp(-1.0, 1.0)));
        }
        self.glue.pad.sticks(&RealMem)
    }

    fn pad_buttons(&mut self) -> Option<u16> {
        crate::xhook::buttons()
    }

    fn pad_listen(&mut self) {
        if self.pad_init() {
            if let Some(slot) = self.glue.pad.xinput_slot {
                unsafe { crate::xhook::install(slot) };
            }
        }
    }

    fn pad_capture(&mut self, on: bool, hold: u16) {
        if on {
            self.pad_listen();
        }
        crate::xhook::set_hold(hold);
        crate::xhook::set_capture(on);
    }

    fn settings_get_bool(&self, key: &str) -> bool {
        match self.settings_node(key) {
            Some(node) if node != 0 => unsafe { at!(GetBoolFn, self.stock().get_bool)(node) != 0 },
            _ => false,
        }
    }
    fn settings_set_bool(&mut self, key: &str, value: bool) {
        if let Some(node) = self.settings_node(key) {
            if node != 0 {
                let v = value as u8;
                unsafe { at!(SetBoolFn, self.stock().set_bool)(node, &v) };
            }
        }
    }
    fn save_settings(&mut self) {
        self.save_requested = true;
    }

    fn print(&mut self, line: &str) {
        if self.this != 0 {
            print_raw(self.this, line);
        }
    }

    fn element_exists(&self) -> bool {
        self.el() != 0
    }
    fn el_set_text(&mut self, s: &str) {
        let z = cstr(s);
        unsafe { at!(Std2, vslot(self.el(), text::SET_TEXT))(self.el(), z.as_ptr() as u32) };
    }
    fn el_set_visible(&mut self, on: bool) {
        unsafe { at!(Std2, vslot(self.el(), text::SET_VISIBLE))(self.el(), on as u32) };
    }
    fn el_update(&mut self) {
        if let Some(hk) = self.glue.hk {
            unsafe { at!(ThisCall0, hk.update)(self.el()) };
        }
    }
    fn el_get_size(&self) -> (f32, f32) {
        let (mut w, mut h) = (0f32, 0f32);
        unsafe { at!(StdOut2, vslot(self.el(), text::GET_SIZE))(self.el(), &mut w, &mut h) };
        (w, h)
    }
    fn el_get_extents(&self) -> (f32, f32) {
        let (mut w, mut h) = (0f32, 0f32);
        unsafe { at!(StdOut2, vslot(self.el(), text::GET_EXTENTS))(self.el(), &mut w, &mut h) };
        (w, h)
    }
    fn el_set_location(&mut self, x: f32, y: f32) {
        unsafe { at!(StdF2, vslot(self.el(), text::SET_LOCATION))(self.el(), x, y) };
    }
    fn el_can_draw(&self) -> bool {
        self.glue.hk.is_some()
    }
    fn el_draw(&mut self) {
        // The draw routine requires the draw-pass visibility byte; set it for
        // our draw only and clear it so the engine's own pass (which runs
        // before OnRender) skips the element next frame.
        if let Some(hk) = self.glue.hk {
            let el = self.el();
            wr8(el + text::DRAW_VISIBLE, 1);
            unsafe { at!(ThisCall0, hk.draw)(el) };
            wr8(el + text::DRAW_VISIBLE, 0);
        }
    }
    fn el_apply_style(&mut self, style: &Style) {
        let el = self.el();
        if el == 0 {
            return;
        }
        let name = style.font.as_bytes();
        let n = name.len().min(63);
        self.glue.font_buf[..n].copy_from_slice(&name[..n]);
        self.glue.font_buf[n] = 0;
        self.glue.font_list[0] = self.glue.font_buf.as_ptr() as u32;
        self.glue.font_list[1] = FALLBACK_FONT_Z.as_ptr() as u32;
        self.glue.font_list[2] = 0;
        self.glue.font_list[3] = 0;
        let argb = |c: u32| (c >> 24 & 0xff, c >> 16 & 0xff, c >> 8 & 0xff, c & 0xff);
        let (fa, fr, fg, fb) = argb(style.text_color);
        let (ba, br, bg, bb) = argb(style.bg_color);
        unsafe {
            at!(Std3, vslot(el, text::SET_FONT))(el, 2, self.glue.font_list.as_ptr() as u32);
            at!(StdF1, vslot(el, text::SET_FONT_SIZE))(el, style.font_size);
            at!(Std5, vslot(el, text::SET_COLOR))(el, fa, fr, fg, fb);
            at!(Std5, vslot(el, text::SET_BG_COLOR))(el, ba, br, bg, bb);
            at!(StdF1, vslot(el, text::SET_BG_BORDER))(el, style.bg_border);
            at!(Std2, vslot(el, text::SET_BG_VISIBLE))(el, 1);
        }
    }

    fn el_set_colors(&mut self, text_color: u32, bg_color: u32) {
        let el = self.el();
        if el == 0 {
            return;
        }
        let argb = |c: u32| (c >> 24 & 0xff, c >> 16 & 0xff, c >> 8 & 0xff, c & 0xff);
        let (fa, fr, fg, fb) = argb(text_color);
        let (ba, br, bg, bb) = argb(bg_color);
        unsafe {
            at!(Std5, vslot(el, text::SET_COLOR))(el, fa, fr, fg, fb);
            at!(Std5, vslot(el, text::SET_BG_COLOR))(el, ba, br, bg, bb);
        }
    }

    fn map_window_open(&mut self) -> bool {
        self.glue.ffx.init(&RealMem, module_base("FFXiMain.dll"));
        self.glue.ffx.map_is_open(&RealMem)
    }

    fn map_view(&mut self) -> Option<MapView> {
        self.glue.ffx.init(&RealMem, module_base("FFXiMain.dll"));
        self.glue.ffx.map_view(&RealMem)
    }

    fn diagnostic(&mut self, what: Diag, overlay: &Overlay) {
        debug::run(self, what, overlay);
    }
}

// ---------------------------------------------------------------------------
// TinyXML through the plugin's own routines
//
// Copied from how the stock full save writes `global`: build a stack temp,
// InsertEndChild clones it, destroy the temp. There is no TiXmlText
// constructor in the image, so the text temp is built with the TiXmlComment
// constructor (same layout) and re-typed before cloning: Clone() is virtual,
// and a comment-typed temp produced `<Enabled><!--true--></Enabled>`, which
// the loader read as empty (the 2026-10-21 persistence bug).

struct RealXml {
    r: Routines,
}

impl RealXml {
    fn stock(&self) -> &Routines {
        &self.r
    }
}

#[repr(C, align(4))]
struct ElemTemp([u8; tixml::ELEM_TEMP_SIZE]);
#[repr(C, align(4))]
struct TextTemp([u8; tixml::TEXT_TEMP_SIZE]);

impl XmlSink for RealXml {
    fn add_element(&mut self, parent: u32, name: &str) -> u32 {
        let z = cstr(name);
        let mut t = ElemTemp([0; tixml::ELEM_TEMP_SIZE]);
        let p = t.0.as_mut_ptr();
        unsafe {
            at!(XmlCtorFn, self.stock().xml_elem_ctor)(p, z.as_ptr());
            let node = at!(XmlInsertFn, self.stock().xml_insert)(parent, p);
            let elem = at!(ToElementFn, vslot(node, 0x14))(node);
            // destroy the temp the way the stock code does
            write_unaligned(p as *mut u32, self.stock().vt_xml_elem);
            at!(XmlDtorFn, self.stock().xml_elem_dtor)(p);
            at!(XmlDtorFn, self.stock().xml_attr_dtor)(p.add(tixml::ATTR_SET as usize));
            at!(XmlDtorFn, self.stock().xml_node_dtor)(p);
            elem
        }
    }

    fn add_text(&mut self, parent: u32, s: &str) {
        let z = cstr(s);
        let mut t = TextTemp([0; tixml::TEXT_TEMP_SIZE]);
        let p = t.0.as_mut_ptr();
        unsafe {
            at!(XmlCtorFn, self.stock().xml_comment_ctor)(p, z.as_ptr());
            write_unaligned(p as *mut u32, self.stock().vt_xml_text);
            write_unaligned(p.add(tixml::TYPE as usize) as *mut u32, tixml::T_TEXT);
            write_unaligned(p.add(tixml::TEXT_CDATA as usize) as *mut u32, 0);
            at!(XmlInsertFn, self.stock().xml_insert)(parent, p);
            write_unaligned(p as *mut u32, self.stock().vt_xml_text);
            at!(XmlDtorFn, self.stock().xml_node_dtor)(p);
        }
    }
}
