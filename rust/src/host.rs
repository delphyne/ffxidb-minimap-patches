//! What the feature code needs from the game, as a trait. The target
//! implements it over the plugin object, the Windower core and FFXiMain
//! (`engine.rs`); tests implement it with a recording mock. Every method is
//! one thing the old assembly did through a vtable or a raw field.

use crate::full::View;
use crate::layout::Frame;
use crate::marker::{ColorVertex, Minimap};
use crate::poi::{Entry, MapRecord};
use crate::sprites::IconArt;
use crate::widescan::Tracking;

/// Appearance of the overlay element (pushed with `el_apply_style`).
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Font name; the host appends the engine's fallback ("Arial").
    pub font: String,
    pub font_size: f32,
    pub text_color: u32,
    pub bg_color: u32,
    pub bg_border: f32,
}

/// One screen-space vertex of a textured triangle (ARGB diffuse, texture
/// coordinates), as `FVF_XYZRHW_DIFFUSE_TEX1` lays it out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexVertex {
    pub x: f32,
    pub y: f32,
    pub color: u32,
    pub u: f32,
    pub v: f32,
}

/// Diagnostic subcommands that need the real process (memory scans, dumps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diag {
    /// `coords debug`: dump the overlay's internal state as hex dwords.
    Debug,
    /// `coords mem`: LuaCore/FFXiMain bases and the menu structure.
    MemNow,
    /// `coords mem #addr`: 0x100 bytes at an address.
    MemAt(u32),
    /// `coords find`: scan for "menu    " strings.
    Find,
    /// `coords ptrs #addr`: pointers into FFXiMain's image near an address.
    Ptrs(u32),
    /// `coords dumpimg`: write FFXiMain's live image to disk.
    DumpImg,
    /// `coords watch` on: open the log file.
    WatchStart,
    /// Every frame while `coords watch` is on: snapshot/diff the mapframe
    /// object (it exists only while the map is open, when the chat input is
    /// unavailable, so no typed command can see it).
    WatchTick,
    /// `coords watch` off: summarise and close the log.
    WatchStop,
    /// `track debug`: the wide-scan addresses, the raw struct, the marker.
    Track,
    /// `icons debug`: the point-of-interest addresses, table state, entries.
    Icons,
    /// `full debug`: screen size, geometry, pan and zoom, the saved view.
    Full,
    /// `stock`: where the stock FFXIDB and Hook.dll routines were found.
    Stock,
}

pub trait Host {
    // --- the FFXIDB object -------------------------------------------------
    fn square_flag(&self) -> bool;
    fn set_square_flag(&mut self, on: bool);
    /// Square art is embedded and its sprites were built.
    fn square_art_ready(&self) -> bool;
    fn frame(&self) -> Frame;
    /// The stock view fields the full-screen map rewrites.
    fn read_view(&self) -> View;
    fn set_view(&mut self, v: &View);
    /// Shift the view centre RenderImpl stored this frame (texture units).
    fn shift_center_uv(&mut self, du: f32, dv: f32);
    /// Move the frame quad's origin (`+0x00`/`+0x04`) by screen px; the
    /// stock player marker is placed from it.
    fn offset_frame_origin(&mut self, dx: f32, dy: f32);
    /// The back buffer's size in px, None when unreadable.
    fn screen_size(&self) -> Option<(f32, f32)>;
    /// Store the pointer position the way MouseImpl does on every event.
    fn set_mouse(&mut self, x: f32, y: f32);
    fn ui_scale(&self) -> f32;
    /// Last pointer position, screen px.
    fn mouse(&self) -> (f32, f32);
    /// A millisecond clock for timing across frames (wraps; compare with
    /// `wrapping_sub`).
    fn now_ms(&self) -> u32;
    /// There is a map to draw: what RenderImpl itself requires before it
    /// draws anything (the zone known, the map texture created). False in
    /// an area the client has no map for, and while zoning.
    fn map_loaded(&self) -> bool;
    /// The player's map-space position (map pixels), when there is a player
    /// entity.
    fn player_map_pos(&self) -> Option<(f32, f32)>;
    /// A world position (entity order: x, z, y) in map pixels through the
    /// stock transform; None when no map record covers it.
    fn map_pos_of_world(&self, world: [f32; 3]) -> Option<(f32, f32)>;
    /// The minimap's view this frame (centre, scale, clip radius).
    fn minimap(&self) -> Minimap;
    /// The zone id and submap index the plugin's map is showing (what
    /// UpdateImpl stored), None before the first map load.
    fn current_map(&self) -> Option<(u16, u32)>;
    /// The plugin's map record for a zone and submap (the stock lookup),
    /// None when it has no map there.
    fn map_record(&self, zone: u16, submap: u32) -> Option<MapRecord>;

    // --- drawing on the minimap --------------------------------------------
    /// Draw a solid-colour triangle list (3 vertices per triangle) in screen
    /// px on top of what RenderImpl drew.
    fn draw_triangles(&mut self, verts: &[ColorVertex]);
    /// Draw a textured triangle list with `texture` bound (the texture
    /// modulated by the diffuse colour), same place and time.
    fn draw_textured(&mut self, texture: u32, verts: &[TexVertex]);
    /// After drawing from inside RenderImpl (the frame bind): put stage 0
    /// back the way the dot drawer left it for the frame quad and the
    /// player marker, the texture's colour and alpha alone.
    fn frame_quad_states(&mut self);
    /// The client's own art for a map icon id, textures resolved for this
    /// frame; None when the client build is not matched, the icon has no
    /// part, or no texture is loaded for it.
    fn icon_art(&mut self, icon: u8) -> Option<IconArt>;

    // --- the game's map points of interest ---------------------------------
    /// The game's points of interest on `submap` of `zone`, each with the
    /// game's own "available" verdict (registered home point, read guide),
    /// fetched from the client's zone resources. None when the client build
    /// is not matched or there is no game state yet; the list may still be
    /// filling for a few frames after a zone change.
    fn poi_visible(&mut self, zone: u16, submap: u32) -> Option<Vec<(Entry, bool)>>;

    // --- the game's wide-scan tracking state -------------------------------
    /// The tracking struct, or None when it cannot be found (client build
    /// not matched) or there is no game state yet.
    fn widescan_tracking(&mut self) -> Option<Tracking>;

    // --- the game's gamepad state -------------------------------------------
    /// The sticks, left x, left y, right x, right y, each -1..1 with up and
    /// right positive; None when no pad state can be read.
    fn pad_sticks(&mut self) -> Option<[f32; 4]>;
    /// The raw XInput buttons (`pad::XINPUT_BUTTONS` bits) of the last pad
    /// read, or None when the pad is not read through the XInput intercept.
    fn pad_buttons(&mut self) -> Option<u16>;
    /// Put the XInput intercept in place without capturing anything, so
    /// `pad_buttons` can report (for `full pad` with the map closed).
    fn pad_listen(&mut self);
    /// While on, the sticks are withheld from the game (they would walk the
    /// character and turn the camera under the full map): always with
    /// `hold` 0, else only while the raw XInput button(s) in `hold` are
    /// down, which are hidden from the game meanwhile.
    fn pad_capture(&mut self, on: bool, hold: u16);

    // --- settings tree and file -------------------------------------------
    fn settings_get_bool(&self, key: &str) -> bool;
    fn settings_set_bool(&mut self, key: &str, value: bool);
    /// Rewrite settings/FFXIDB.xml (the shim appends `<Coords>` during it).
    fn save_settings(&mut self);

    // --- console ----------------------------------------------------------
    fn print(&mut self, line: &str);

    // --- the overlay text element -----------------------------------------
    fn element_exists(&self) -> bool;
    fn el_set_text(&mut self, text: &str);
    fn el_set_visible(&mut self, on: bool);
    /// Hook.dll's element update (rasterize / rebuild vertices if dirty);
    /// a no-op when the routines could not be resolved.
    fn el_update(&mut self);
    /// Text size (UI units).
    fn el_get_size(&self) -> (f32, f32);
    /// Background box size (UI units).
    fn el_get_extents(&self) -> (f32, f32);
    /// Top-left of the box, UI units.
    fn el_set_location(&mut self, x: f32, y: f32);
    /// Hook.dll's draw routine was resolved.
    fn el_can_draw(&self) -> bool;
    /// Draw the element now, on top of what RenderImpl drew, and keep the
    /// engine's own pass from drawing it.
    fn el_draw(&mut self);
    fn el_apply_style(&mut self, style: &Style);
    /// Just the text and background colours (ARGB), for fading; the rest
    /// of the style stays.
    fn el_set_colors(&mut self, text: u32, bg: u32);

    // --- the game's full-screen map window --------------------------------
    fn map_window_open(&mut self) -> bool;
    /// The open map's pan/zoom, or None when closed or unreadable.
    fn map_view(&mut self) -> Option<crate::menu::MapView>;

    // --- diagnostics ------------------------------------------------------
    fn diagnostic(&mut self, what: Diag, overlay: &crate::overlay::Overlay);
}
