//! The coordinate overlay, the wide-scan tracking marker, the game's map
//! points of interest and the game-map gate: everything that happens per
//! frame, written against [`Host`] so it runs under test with a mock.

use crate::art::SQUARE_INSETS;
use crate::full::{self, Full};
use crate::grid::{format_coords, map_px_from_screen, map_px_from_view};
use crate::host::{Diag, Host, Style, TexVertex};
use crate::icons::{
    art_diffuse, color, glyph_with_outline, locked_color, with_opacity, zoom_factor,
};
use crate::layout::{effective_scale, frame_position, pointer_position, Frame, Insets};
use crate::mapcal::Calibrator;
use crate::marker::{pin, plus_with_outline};
use crate::offsets::{
    BG_BORDER_PX, FRAME_LINE_HALF, ICON_BLINK_ON_MS, ICON_BLINK_PERIOD_MS, ICON_HOVER_SLACK_PX,
    ICON_OUTLINE_UNITS, ICON_REFERENCE_PX_PER_MAP_PX, PAD_DEADZONE, PAD_MAX_DT_MS,
    PAD_PAN_PX_PER_S, PAD_ZOOM_PER_S, PLUS_OUTLINE_UNITS, PLUS_THICK_RATIO, POINTER_FADE_MS,
    POINTER_GAP_PX, POINTER_IDLE_MS, ROUND_INSETS,
};
use crate::settings::{Coords, Full as FullSettings, IconStyle, Icons, Track};
use crate::widescan::Tracking;

pub const UNCALIBRATED_TEXT: &str = "coords: run mapcal";

/// The visible-frame margins of the frame art in use.
fn frame_insets(square: bool) -> Insets {
    Insets::from_array(if square { SQUARE_INSETS } else { ROUND_INSETS })
}

/// Half the visible frame's extent in screen px: the radius of the ring
/// (round art) or half the side of the square, measured from the frame
/// centre. The smaller axis wins if the art is not square.
fn visible_half_extent(frame: &Frame, insets: &Insets) -> f32 {
    let w = frame.width_px() * (1.0 - insets.left_right) * 0.5;
    let h = frame.height_px() * (1.0 - insets.top_bottom) * 0.5;
    w.min(h).max(0.0)
}

/// Values from the last frame, kept for `coords debug`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Last {
    pub map_pos: (f32, f32),
    pub x: i32,
    pub y: i32,
    pub px: f32,
    pub py: f32,
    pub text_w: f32,
    pub text_h: f32,
    pub box_w: f32,
    pub box_h: f32,
}

/// Pointer mode's idle fade: the overlay is hidden when the mode is entered
/// until the mouse moves, shows at full strength while it keeps moving, and
/// fades out once it has rested for [`POINTER_IDLE_MS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerIdle {
    /// Pointer mode was on last frame (the fields below are live).
    pub armed: bool,
    /// The pointer position last frame, to detect a move.
    pub pos: (f32, f32),
    /// When it last moved (None: not since the mode was entered).
    pub moved_at: Option<u32>,
    /// The alpha factor the element's colours currently carry (255 = the
    /// configured colours as they are).
    pub alpha: u8,
}

impl Default for PointerIdle {
    fn default() -> Self {
        PointerIdle {
            armed: false,
            pos: (0.0, 0.0),
            moved_at: None,
            alpha: 255,
        }
    }
}

/// The alpha factor for a pointer that last moved `idle` ms ago: full for
/// the first [`POINTER_IDLE_MS`], then down to 0 over [`POINTER_FADE_MS`].
pub fn idle_alpha(idle: u32) -> u8 {
    if idle <= POINTER_IDLE_MS {
        255
    } else if idle >= POINTER_IDLE_MS + POINTER_FADE_MS {
        0
    } else {
        (255 - (idle - POINTER_IDLE_MS) * 255 / POINTER_FADE_MS) as u8
    }
}

/// An ARGB colour with its alpha scaled by `alpha / 255`.
pub fn scale_alpha(c: u32, alpha: u8) -> u32 {
    let a = (c >> 24) * alpha as u32 / 255;
    (a << 24) | (c & 0x00ff_ffff)
}

/// The full map's label: the pointer's coordinates, led by the name of
/// the entity whose dot is under it and of the point of interest under it
/// (the client's own label for the kind, "locked" added when the game
/// shows it as unavailable).
pub fn hover_text(
    entity: Option<&str>,
    hover: Option<(crate::poi::Kind, bool)>,
    x: i32,
    y: i32,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(name) = entity.filter(|n| !n.is_empty()) {
        parts.push(name.to_string());
    }
    match hover {
        None => {}
        Some((kind, true)) => parts.push(kind.name().to_string()),
        Some((kind, false)) => parts.push(format!("{} (locked)", kind.name())),
    }
    parts.push(format_coords(x, y));
    parts.join(" ")
}

/// The tracking marker's values from the last frame, for `track debug`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkerLast {
    /// The struct as read (None: feature off, not resolved, no game state).
    pub tracking: Option<Tracking>,
    /// The target in map px (None: not active, or no map record for it).
    pub map: Option<(f32, f32)>,
    /// Where the plus was drawn (screen px) and whether it was pinned to
    /// the frame edge.
    pub screen: (f32, f32),
    pub pinned: bool,
    pub drawn: bool,
}

/// The point-of-interest pass's values from the last frame, for `icons debug`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IconsLast {
    /// The zone and submap asked for (None: feature off or no map yet).
    pub map: Option<(u16, u32)>,
    /// The game's table answered (client matched, game state present).
    pub available: bool,
    /// The plugin has a map record for this zone and submap.
    pub record: bool,
    /// Entries on this submap, and how many landed inside the clip.
    pub candidates: u32,
    pub drawn: u32,
    /// How many of those used the client's own icon art.
    pub art: u32,
    /// On the full map: the point under the pointer (the nearest icon
    /// whose square, grown by `ICON_HOVER_SLACK_PX`, holds it) and whether
    /// it is unlocked. The overlay names it in the coordinate label.
    pub hover: Option<(crate::poi::Kind, bool)>,
}

#[derive(Debug)]
pub struct Overlay {
    pub coords: Coords,
    pub track: Track,
    pub icons: Icons,
    /// The `<Full>` block (the opening zoom).
    pub full_cfg: FullSettings,
    /// The full-screen map's live state.
    pub full: Full,
    /// The close key's press was consumed: consume its release too.
    pub key_held: bool,
    /// `full keys`: print every key event Windower hands the plugin.
    pub key_watch: bool,
    /// `full pad`: print the gamepad buttons as they are pressed.
    pub pad_watch: bool,
    /// The raw XInput buttons last frame (presses are the rising edges);
    /// None until the intercept has reported once, so the first state seen
    /// seeds rather than counts.
    pub pad_prev: Option<u16>,
    /// When the sticks were last applied to the full map (None: not since
    /// it opened), for frame timing.
    pub stick_ms: Option<u32>,
    /// Is the player walking? From the map position, frame to frame.
    pub motion: full::Motion,
    /// The full map's opacity, eased between the still and moving settings.
    pub fade: full::Fade,
    /// The opacity byte the fade last wrote (None: none yet). Following the
    /// minimap (`full opacity minimap`), a live byte that is not this one
    /// was set meanwhile (`//ffxidb opacity`) and is adopted.
    pub fade_written: Option<u8>,
    pub marker: MarkerLast,
    pub icons_last: IconsLast,
    /// This frame, on the full map: the name of the entity whose dot the
    /// pointer is on, as the stock dot drawer found it (the `hover` hook);
    /// cleared by `map_gate` before the dots are drawn.
    pub entity_hover: Option<String>,
    pub cal: Calibrator,
    /// `coords hook on|off`: draw the element ourselves after the map (true)
    /// or leave it to the engine's text pass (false, debugging aid).
    pub hook_on: bool,
    /// This frame: the game's map window is open (set by `map_gate`).
    pub map_open: bool,
    /// This frame: the overlay follows the pointer (map open + FollowOnMap).
    pub pointer_mode: bool,
    /// Pointer mode's hide-until-moved and idle fade.
    pub idle: PointerIdle,
    /// `coords mem <frames>`: frames until a delayed memory dump; 0 = off.
    pub mem_delay: u32,
    /// `coords watch`: diff the game's mapframe object every frame it exists.
    pub watch: bool,
    pub last: Last,
}

impl Default for Overlay {
    fn default() -> Self {
        Overlay {
            coords: Coords::default(),
            track: Track::default(),
            icons: Icons::default(),
            full_cfg: FullSettings::default(),
            full: Full::default(),
            key_held: false,
            key_watch: false,
            pad_watch: false,
            pad_prev: None,
            stick_ms: None,
            motion: full::Motion::default(),
            fade: full::Fade::default(),
            fade_written: None,
            marker: MarkerLast::default(),
            icons_last: IconsLast::default(),
            entity_hover: None,
            cal: Calibrator::default(),
            hook_on: true,
            map_open: false,
            pointer_mode: false,
            idle: PointerIdle::default(),
            mem_delay: 0,
            watch: false,
            last: Last::default(),
        }
    }
}

impl Overlay {
    pub fn style(&self) -> Style {
        Style {
            font: self.coords.font_name().to_string(),
            font_size: self.coords.font_size as f32,
            text_color: self.coords.text_color,
            bg_color: self.coords.bg_color,
            bg_border: BG_BORDER_PX,
        }
    }

    /// `FfxiDB::ApplySettings`: the square flag comes from the stock settings
    /// tree (`Square`), and the overlay's appearance is pushed again (the
    /// `<Coords>` values themselves arrived through the loader hook).
    pub fn apply_settings(&mut self, host: &mut impl Host) {
        let square = host.settings_get_bool("Square");
        host.set_square_flag(square);
        host.el_apply_style(&self.style());
        self.idle.alpha = 255; // the style carries the colours unscaled
    }

    /// Pointer mode's alpha this frame: note a pointer move, and fade with
    /// the time since the last one. Hidden (0) until the first move after
    /// the mode was entered.
    fn pointer_alpha(&mut self, host: &impl Host) -> u8 {
        let now = host.now_ms();
        let mouse = host.mouse();
        if !self.idle.armed {
            self.idle.armed = true;
            self.idle.pos = mouse;
            self.idle.moved_at = None;
        } else if mouse != self.idle.pos {
            self.idle.pos = mouse;
            self.idle.moved_at = Some(now);
        }
        match self.idle.moved_at {
            None => 0,
            Some(t) => idle_alpha(now.wrapping_sub(t)),
        }
    }

    /// Put the configured colours on the element at an alpha factor, only
    /// when it changes (a colour change makes Hook.dll re-rasterize).
    fn set_alpha(&mut self, host: &mut impl Host, alpha: u8) {
        if alpha != self.idle.alpha {
            self.idle.alpha = alpha;
            host.el_set_colors(
                scale_alpha(self.coords.text_color, alpha),
                scale_alpha(self.coords.bg_color, alpha),
            );
        }
    }

    /// Tail of `RenderImpl`, every frame the minimap is drawn: the tracking
    /// marker (a quad over the map, drawn here so it stays above the frame
    /// line it is pinned to), then the overlay text on top. The points of
    /// interest are not drawn here: they go under the player marker, from
    /// the frame bind ([`Overlay::frame_bind`]).
    pub fn render(&mut self, host: &mut impl Host) {
        if self.full.on {
            // undo the marker shift `frame_bind` made for this frame
            if let Some(v) = self.full.view {
                host.set_view(&v);
            }
        }
        if self.mem_delay > 0 {
            self.mem_delay -= 1;
            if self.mem_delay == 0 {
                host.diagnostic(Diag::MemNow, &*self);
            }
        }
        self.marker(host);
        self.overlay(host);
    }

    /// Draw the game's points of interest on the current submap: one icon
    /// per entry, placed the way the stock dots are and clipped like them
    /// (inside the radius; Chebyshev for the square frame). The icon is the
    /// client's own art (textured quads borrowed from its UI sprites, scaled
    /// so the part's larger side is the configured size: `<Icons>` `Size`
    /// on the minimap, `<Full>` `IconSize` on the full map, grown or shrunk
    /// with the zoom by the `ZoomCurve` power of the zoom relative to the
    /// reference, the stock zoom 1.0 or the full map's fit, `ShrinkCurve`
    /// below it) or, when that
    /// is unavailable or not wanted, the patch's glyph. Locked entries (the
    /// game's own verdict) are dimmed or hidden; exits can be hidden. On
    /// the full map the icon nearest the pointer, if the pointer is on it,
    /// is noted for the overlay to name.
    ///
    /// Runs from the frame-texture bind, inside RenderImpl after the dots
    /// and before the frame quad and the player marker, so the marker is
    /// never covered by an icon (from the render tail it was, 2026-11-15).
    /// Returns whether anything was drawn, so the caller can put the
    /// device's stage states back for the frame quad.
    pub fn pois(&mut self, host: &mut impl Host) -> bool {
        self.icons_last = IconsLast::default();
        if !self.icons.enabled || !host.map_loaded() {
            return false;
        }
        let Some((zone, submap)) = host.current_map() else {
            return false;
        };
        self.icons_last.map = Some((zone, submap));
        let Some(list) = host.poi_visible(zone, submap) else {
            return false;
        };
        self.icons_last.available = true;
        self.icons_last.candidates = list.len() as u32;
        let Some(rec) = host.map_record(zone, submap) else {
            return false;
        };
        self.icons_last.record = true;
        let mm = host.minimap();
        let ppu = effective_scale(host.frame().ppu);
        let (size, reference) = if self.full.on {
            (
                self.full_cfg.icon_size,
                host.screen_size().map_or(0.0, full::fit_zoom),
            )
        } else {
            (self.icons.size, ICON_REFERENCE_PX_PER_MAP_PX)
        };
        let px_per_map_px = mm.u_per_map_px / mm.u_per_screen_px;
        let half = size as f32
            * ppu
            * zoom_factor(
                px_per_map_px,
                reference,
                self.icons.zoom_curve,
                self.icons.shrink_curve,
            );
        let outline = (ICON_OUTLINE_UNITS * ppu).max(1.0);
        let square = host.square_flag();
        // locked points blink like the game's: off for part of each period
        let blink_off =
            self.icons.blink && host.now_ms() % ICON_BLINK_PERIOD_MS >= ICON_BLINK_ON_MS;
        // the pointer, on the full map, and how close the nearest icon is
        let mouse = self.full.on.then(|| host.mouse());
        let mut nearest = f32::MAX;
        let mut verts = Vec::new();
        for (e, unlocked) in &list {
            let kind = e.kind();
            if kind.is_exit() && !self.icons.show_exits {
                continue;
            }
            if !unlocked && !self.icons.show_locked {
                continue;
            }
            let Some(p) = mm.to_screen(e.map_px(&rec)) else {
                continue;
            };
            let (dx, dy) = (p.0 - mm.center.0, p.1 - mm.center.1);
            let dist = if square {
                dx.abs().max(dy.abs())
            } else {
                (dx * dx + dy * dy).sqrt()
            };
            if dist.is_nan() || dist > mm.radius_px {
                continue;
            }
            // hovered: within the icon's square, before the blink so a
            // locked point's name holds steady while it blinks
            if let Some(m) = mouse {
                let d = (p.0 - m.0).abs().max((p.1 - m.1).abs());
                if d <= half + ICON_HOVER_SLACK_PX && d < nearest {
                    nearest = d;
                    self.icons_last.hover = Some((kind, *unlocked));
                }
            }
            if !unlocked && blink_off {
                continue;
            }
            self.icons_last.drawn += 1;
            if self.icons.style == IconStyle::Game {
                if let Some(art) = kind.icon().and_then(|i| host.icon_art(i)) {
                    let (cx, cy) = art.center();
                    let s = (2.0 * half) / art.width().max(art.height()).max(1.0);
                    let diffuse = art_diffuse(*unlocked, self.icons.opacity);
                    for q in art.quads.iter().filter(|q| q.texture != 0) {
                        let v = |i: usize| TexVertex {
                            x: p.0 + (q.corners[i].0 - cx) * s,
                            y: p.1 + (q.corners[i].1 - cy) * s,
                            color: diffuse,
                            u: q.uv[i].0,
                            v: q.uv[i].1,
                        };
                        // the game's strip order (0 1 2 3) as two triangles
                        host.draw_textured(q.texture, &[v(0), v(1), v(2), v(2), v(1), v(3)]);
                    }
                    self.icons_last.art += 1;
                    continue;
                }
            }
            let c = with_opacity(
                if *unlocked {
                    color(kind)
                } else {
                    locked_color(color(kind))
                },
                self.icons.opacity,
            );
            verts.extend(glyph_with_outline(kind, p, half, outline, c));
        }
        if !verts.is_empty() {
            host.draw_triangles(&verts);
        }
        self.icons_last.drawn > 0
    }

    /// Draw the wide-scan tracking marker: a plus over the tracked target's
    /// map position, placed the way the stock dots are, and pinned to the
    /// frame edge in the target's direction when it is outside the view.
    pub fn marker(&mut self, host: &mut impl Host) {
        self.marker = MarkerLast::default();
        if !self.track.enabled {
            return;
        }
        let Some(t) = host.widescan_tracking() else {
            return;
        };
        self.marker.tracking = Some(t);
        if !t.active() {
            return;
        }
        let Some(map) = host.map_pos_of_world(t.world()) else {
            return;
        };
        self.marker.map = Some(map);
        let mm = host.minimap();
        let Some(target) = mm.to_screen(map) else {
            return;
        };
        // sizes in minimap units, like the stock dots (ppu = Scale * uiscale)
        let frame = host.frame();
        let ppu = effective_scale(frame.ppu);
        let half = self.track.size as f32 * ppu;
        let thick = (half * PLUS_THICK_RATIO).max(1.0);
        let outline = (PLUS_OUTLINE_UNITS * ppu).max(1.0);
        // Out of view: the plus is centred on the middle of the frame's
        // navy line. The insets give the line's outer edge (the quad inset by
        // the art's margins); the line is 5 texels thick, so its middle is
        // half that inside. All of it is screen px scaled with the quad, so
        // it follows Scale and UI scale; the plus's own size does not enter.
        // (`mm.radius_px`, the dot clip, lies a few px inside the line.)
        let square = host.square_flag();
        let outer = visible_half_extent(&frame, &frame_insets(square));
        let line_half = frame.width_px().min(frame.height_px()) * FRAME_LINE_HALF;
        let limit = (outer - line_half).max(0.0);
        let (pos, pinned) = pin(mm.center, target, limit, square);
        self.marker.screen = pos;
        self.marker.pinned = pinned;
        host.draw_triangles(&plus_with_outline(
            pos,
            half,
            thick,
            outline,
            self.track.color,
        ));
        self.marker.drawn = true;
    }

    /// `RenderImpl`'s "map loaded" check. Returns true when the whole minimap
    /// draw is to be skipped this frame (game map open and HideOnMap); the
    /// overlay is drawn from here in that case, since RenderImpl's tail will
    /// not run.
    pub fn map_gate(&mut self, host: &mut impl Host) -> bool {
        if self.watch {
            host.diagnostic(Diag::WatchTick, &*self);
        }
        self.pad_tick(host);
        self.entity_hover = None;
        if self.full.on {
            if host.map_loaded() {
                self.stick_tick(host);
                self.apply_full(host);
            } else {
                // zoning (or zoned into an area without a map): RenderImpl
                // draws nothing, so close rather than keep an invisible
                // screen that still owns the mouse and the gamepad. Quietly,
                // like any other close: a chat line would flash the console
                // up, and the zoning screen says enough.
                self.full_exit(host);
            }
        }
        self.map_open = false;
        if self.coords.hide_on_map || self.coords.follow_on_map {
            self.map_open = host.map_window_open();
        }
        if !(self.map_open && self.coords.hide_on_map) {
            return false;
        }
        if !host.map_loaded() {
            return true; // nothing to draw at all (stock would skip too)
        }
        self.overlay(host);
        true
    }

    // --- the full-screen map -----------------------------------------------

    /// Once a frame: the gamepad's new presses close the full map on its
    /// cancel button (and are printed while `full pad` is on). The buttons
    /// are the raw XInput ones through the intercept, the same the hold
    /// button is read from (so a DirectInput pad has neither). The game
    /// has already acted on the press by now, so it is not blocked.
    fn pad_tick(&mut self, host: &mut impl Host) {
        if !self.full.on && !self.pad_watch {
            self.pad_prev = None;
            return;
        }
        let Some(held) = host.pad_buttons() else {
            self.pad_prev = None;
            return;
        };
        let pressed = match self.pad_prev {
            Some(prev) => held & !prev,
            None => 0, // first sight: a button already down is not a press
        };
        self.pad_prev = Some(held);
        if pressed == 0 {
            return;
        }
        if self.pad_watch {
            let names: Vec<String> = (0..16)
                .map(|b| 1u16 << b)
                .filter(|m| pressed & m != 0)
                .map(crate::pad::xinput_button_name)
                .collect();
            host.print(&format!(
                "  pad pressed: {} (held {held:#06x})",
                names.join(", ")
            ));
        }
        let cancel = self.full_cfg.cancel_button;
        if self.full.on && cancel != 0 && pressed & cancel != 0 {
            self.set_full(host, false);
        }
    }

    /// Once a frame with the full map on: the left stick pans it (the map
    /// slides the way the stick points, like a drag) and the right stick's
    /// vertical axis zooms it about the screen centre, both
    /// scaled by the time since the last frame (like the game's own map).
    /// With a hold button set, only while it is down (the sticks are the
    /// game's otherwise); the button is seen through the XInput intercept
    /// alone, so without it the sticks are left alone.
    fn stick_tick(&mut self, host: &mut impl Host) {
        let now = host.now_ms();
        let dt = match self.stick_ms {
            Some(t) => now.wrapping_sub(t).min(PAD_MAX_DT_MS),
            None => 0,
        };
        self.stick_ms = Some(now);
        let hold = self.full_cfg.hold_button;
        if hold != 0 && host.pad_buttons().is_none_or(|b| b & hold == 0) {
            return;
        }
        let Some(s) = host.pad_sticks() else {
            return;
        };
        let (lx, ly) = full::stick((s[0], s[1]), PAD_DEADZONE);
        let (_, ry) = full::stick((s[2], s[3]), PAD_DEADZONE);
        if dt == 0 || (lx == 0.0 && ly == 0.0 && ry == 0.0) {
            return;
        }
        let secs = dt as f32 / 1000.0;
        if lx != 0.0 || ly != 0.0 {
            // the map moves the way the stick points, like a drag: pushing
            // up slides the map up the screen, so the view centre (map px,
            // y down) goes down the map
            let z = self.full.zoom.max(full::MIN_ZOOM);
            self.full.center.0 -= lx * PAD_PAN_PX_PER_S * secs / z;
            self.full.center.1 += ly * PAD_PAN_PX_PER_S * secs / z;
            self.full.constrain();
        }
        if ry != 0.0 {
            let at = self.full.view.map_or((0.0, 0.0), |v| v.center);
            self.full.zoom_about(PAD_ZOOM_PER_S.powf(ry * secs), at);
        }
    }

    /// The `hover` hook: the stock dot drawer found the pointer on an
    /// entity's dot. On the full map the name goes into the pointer label
    /// and the stock label is skipped (true; it is placed in raw pixels,
    /// so it drifts at any UI scale but 1). Off it, the stock label is
    /// left to do its job (false).
    pub fn hover_entity(&mut self, name: &str) -> bool {
        if !self.full.on {
            return false;
        }
        if !name.is_empty() {
            self.entity_hover = Some(name.to_string());
        }
        true
    }

    /// Rewrite the stock view for this frame: the map quad is a centred
    /// square of the `Mask` fraction of the screen's height, at the session
    /// zoom; the square flag makes the dot clip a square (the whole quad).
    /// The opacity is the `Opacity` setting while the player stands and
    /// `MovingOpacity` while they walk, faded between over half a second.
    fn apply_full(&mut self, host: &mut impl Host) {
        let Some(screen) = host.screen_size() else {
            return;
        };
        let live = host.read_view();
        let ppu = self.full.saved.map_or(live.ppu, |(v, _)| v.ppu);
        let now = host.now_ms();
        let moving = self.motion.tick(now, host.player_map_pos());
        // the still opacity: the setting's, or (`minimap`) the minimap's
        // own byte: what was there at entry, or what `//ffxidb opacity`
        // set meanwhile (a live byte the fade did not write), which the
        // exit restores too
        let still = match self.full_cfg.opacity {
            Some(pct) => full::opacity_byte(pct),
            None => {
                if self.fade_written != Some(live.opacity) {
                    if let Some((v, _)) = self.full.saved.as_mut() {
                        v.opacity = live.opacity;
                    }
                }
                self.full.saved.map_or(live.opacity, |(v, _)| v.opacity)
            }
        };
        let moving_byte = full::opacity_byte(self.full_cfg.moving_opacity);
        let opacity = self.fade.tick(now, moving, still, moving_byte);
        self.fade_written = Some(opacity);
        let mask = self.full_cfg.mask as f32 / 100.0;
        // the zoom no less than fills the frame, before the geometry takes
        // it; the centre is kept on the image once the geometry is known
        self.full.zoom = self.full.zoom.max(full::min_zoom(screen.1 * mask));
        if let Some(v) = full::geometry(screen, ppu, self.full.zoom, opacity, mask) {
            host.set_view(&v);
            host.set_square_flag(true);
            self.full.view = Some(v);
            self.full.constrain();
        }
    }

    /// The opening zoom: the `<Full>` setting as a percentage of the fit
    /// (0 = fit), or 0 for "fit" when the screen size is unknown.
    fn opening_zoom(&self, screen: Option<(f32, f32)>) -> f32 {
        match (self.full_cfg.zoom, screen) {
            (0, _) | (_, None) => 0.0,
            (pct, Some(s)) => full::fit_zoom(s) * pct as f32 / 100.0,
        }
    }

    /// The opening zoom for the current screen (0 = fit), for the command.
    pub fn opening_zoom_pub(&self, host: &impl Host) -> f32 {
        self.opening_zoom(host.screen_size())
    }

    /// `//ffxidb full on`: save the stock view, take the screen.
    pub fn full_enter(&mut self, host: &mut impl Host) {
        if self.full.on {
            return;
        }
        if !host.map_loaded() {
            // RenderImpl draws nothing without a map: the full map would
            // be an invisible screen that still owned the mouse and gamepad
            host.print(crate::command::MSG_NO_MAP);
            return;
        }
        let stock = host.read_view();
        let square = host.square_flag();
        let screen = host.screen_size();
        let zoom = self.opening_zoom(screen);
        self.full.enter(stock, square, screen, zoom);
        self.motion.reset();
        self.fade.reset();
        self.fade_written = None;
        self.apply_full(host);
        // buttons already down (the one that opened the map, say) are not presses
        self.pad_prev = host.pad_buttons();
        self.stick_ms = None;
        host.pad_capture(true, self.full_cfg.hold_button);
    }

    /// `//ffxidb full off` (and unload): put the stock view back. The
    /// opacity goes back to what was saved at entry when the full map had
    /// its own; following the minimap, the byte is the minimap's (a
    /// `//ffxidb opacity` given meanwhile must stick): what `apply_full`
    /// adopted into the saved view, or a change made since the last frame.
    pub fn full_exit(&mut self, host: &mut impl Host) {
        if let Some((mut v, square)) = self.full.exit() {
            let live = host.read_view().opacity;
            if self.full_cfg.opacity.is_none() && self.fade_written != Some(live) {
                v.opacity = live;
            }
            host.set_view(&v);
            host.set_square_flag(square);
            host.pad_capture(false, self.full_cfg.hold_button);
        }
        self.stick_ms = None;
        self.fade_written = None;
    }

    /// The frame-texture bind, which RenderImpl does after the map, the
    /// dots and the frame quad's vertices but before the frame quad is
    /// drawn and the player marker after it. Two things happen here:
    ///
    /// * the points of interest are drawn, so they sit under the frame line
    ///   like the dots and under the player marker, which must stay on top
    ///   of everything; the stage states are then put back the way the dot
    ///   drawer left them for the frame quad;
    /// * on the full map the marker is placed at the frame's centre (from
    ///   `+0x00`/`+0x04`), so with the map panned the origin is moved by
    ///   minus the pan in screen px, which puts the marker on the player.
    ///   `render` undoes it.
    pub fn frame_bind(&mut self, host: &mut impl Host, which: u32) {
        if which != crate::api::TEX_FRAME {
            return;
        }
        if self.pois(host) {
            host.frame_quad_states();
        }
        if !self.full.on || self.full.pan == (0.0, 0.0) {
            return;
        }
        let mm = host.minimap();
        if mm.u_per_screen_px.is_nan() || mm.u_per_screen_px <= 0.0 {
            return;
        }
        let z = mm.u_per_map_px / mm.u_per_screen_px;
        host.offset_frame_origin(-self.full.pan.0 * z, -self.full.pan.1 * z);
    }

    /// The `pan` hook: RenderImpl has just stored the player's texture
    /// position as the view centre; move it to the pinned centre. The
    /// offset is kept for the frame bind, which undoes it for the marker.
    pub fn pan(&mut self, host: &mut impl Host) {
        if !self.full.on {
            return;
        }
        let mm = host.minimap();
        let u = mm.u_per_map_px;
        if u.is_nan() || u <= 0.0 {
            return;
        }
        let player = (mm.player_uv.0 / u, mm.player_uv.1 / u);
        let pan = (self.full.center.0 - player.0, self.full.center.1 - player.1);
        self.full.pan = pan;
        host.shift_center_uv(pan.0 * u, pan.1 * u);
    }

    /// The `mouse` hook: own the mouse while the full map is on. A consumed
    /// event still records the pointer (the stock handler would have), so
    /// hover labels and pointer coordinates keep working.
    pub fn mouse(
        &mut self,
        host: &mut impl Host,
        kind: u32,
        delta: i32,
        flag: u32,
        pos: (f32, f32),
    ) -> bool {
        if !self.full.on {
            return false;
        }
        let consumed = self.full.mouse(kind, delta, flag, pos);
        if consumed {
            host.set_mouse(pos.0, pos.1);
        }
        consumed
    }

    /// The `key` hook (the plugin's OnKey virtual): while the full map is
    /// on, its close key shuts it and is blocked from the game, press and
    /// release both. Everything else passes through.
    ///
    /// `flags` and `blocked` are `unsigned char` arguments: Hook.dll stores
    /// each as one byte in a stack slot and pushes the whole dword, so the
    /// upper 24 bits are whatever the slot held before. Only the low byte
    /// means anything.
    pub fn key(&mut self, host: &mut impl Host, key: u32, flags: u32, blocked: u32) -> bool {
        use crate::offsets::windower::KEY_PRESSED;
        let flags = flags & 0xff;
        let blocked = blocked & 0xff;
        let pressed = flags & KEY_PRESSED != 0;
        if self.key_watch {
            host.print(&format!(
                "  key {key:#04x} {} flags {flags:#04x}{}",
                if pressed { "down" } else { "up" },
                if blocked != 0 { " (blocked)" } else { "" }
            ));
        }
        let close = self.full_cfg.close_key;
        if close == 0 || key != close {
            return false;
        }
        if pressed {
            if !self.full.on || blocked != 0 {
                return false;
            }
            self.set_full(host, false);
            self.key_held = true;
            true
        } else {
            std::mem::take(&mut self.key_held)
        }
    }

    /// Compute, format, place and draw the overlay, or hide it.
    pub fn overlay(&mut self, host: &mut impl Host) {
        self.pointer_mode = (self.map_open && self.coords.follow_on_map) || self.full.on;
        if !self.coords.enabled {
            if host.element_exists() {
                host.el_set_visible(false);
            }
            return;
        }
        if !host.element_exists() {
            return;
        }

        // the player's map-space position, exactly as the stock dot placement
        // computes it (zero when there is no player entity yet)
        self.last.map_pos = host.player_map_pos().unwrap_or((0.0, 0.0));

        // following the pointer: hidden until it moves, faded out once it
        // has rested; on the frame, always at full strength
        let alpha = if self.pointer_mode {
            self.pointer_alpha(host)
        } else {
            self.idle.armed = false;
            255
        };
        if alpha == 0 {
            host.el_set_visible(false);
            return;
        }
        self.set_alpha(host, alpha);

        let text = if self.full.on {
            // the full-screen map: the pointer through the minimap's own
            // view (the centre already carries the pan), named after the
            // point of interest under it when there is one
            match host.minimap().to_map(host.mouse()) {
                Some((x, y)) => {
                    self.last.x = x.floor() as i32;
                    self.last.y = y.floor() as i32;
                    hover_text(
                        self.entity_hover.as_deref(),
                        self.icons_last.hover,
                        self.last.x,
                        self.last.y,
                    )
                }
                None => {
                    host.el_set_visible(false);
                    return;
                }
            }
        } else if self.pointer_mode {
            // the game's live pan/zoom first; the user-calibrated rect only
            // when the view cannot be read
            let mouse = host.mouse();
            let live = host.map_view();
            let px = match live {
                Some(view) => {
                    let scale = host.ui_scale();
                    match map_px_from_view(mouse, &view, scale) {
                        Some(p) => Some(p),
                        None => {
                            // pointer outside the image: show nothing
                            host.el_set_visible(false);
                            return;
                        }
                    }
                }
                None => map_px_from_screen(mouse, &self.coords.map_rect),
            };
            match px {
                Some((x, y)) => {
                    self.last.x = x;
                    self.last.y = y;
                    format_coords(x, y)
                }
                None => UNCALIBRATED_TEXT.to_string(),
            }
        } else {
            self.last.x = self.last.map_pos.0 as i32; // truncate, like the client
            self.last.y = self.last.map_pos.1 as i32;
            format_coords(self.last.x, self.last.y)
        };

        host.el_set_visible(true);
        host.el_set_text(&text);
        host.el_update(); // rasterize now so the sizes below are current
        let (w, h) = host.el_get_size();
        let (ew, eh) = host.el_get_extents();
        self.last.text_w = w;
        self.last.text_h = h;
        self.last.box_w = ew;
        self.last.box_h = eh;

        let scale = host.ui_scale();
        let (px, py) = if self.pointer_mode {
            pointer_position(host.mouse(), scale, ew, POINTER_GAP_PX)
        } else {
            frame_position(
                &host.frame(),
                &frame_insets(host.square_flag()),
                scale,
                ew,
                eh,
                self.coords.halign,
                self.coords.x,
                self.coords.valign,
                self.coords.y,
            )
        };
        self.last.px = px;
        self.last.py = py;
        host.el_set_location(px, py);

        if host.el_can_draw() && self.hook_on {
            host.el_update(); // vertices for the new location
            host.el_draw();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::layout::Frame;

    /// A scripted world (x, z, y) -> map px transform.
    pub type WorldToMap = fn([f32; 3]) -> Option<(f32, f32)>;

    /// A recording Host with a scripted game state.
    #[derive(Debug, Default)]
    pub struct MockHost {
        pub square: bool,
        pub art_ready: bool,
        pub frame: Option<Frame>,
        pub view: crate::full::View,
        pub screen: Option<(f32, f32)>,
        pub center_shifts: Vec<(f32, f32)>,
        pub origin_shifts: Vec<(f32, f32)>,
        /// How many times the frame quad's stage states were put back.
        pub frame_states_reset: u32,
        pub mouse_set: Vec<(f32, f32)>,
        pub ui_scale: f32,
        pub mouse: (f32, f32),
        pub now_ms: u32,
        pub map_loaded: bool,
        pub player_pos: Option<(f32, f32)>,
        pub bools: std::collections::HashMap<String, bool>,
        pub saves: u32,
        pub printed: Vec<String>,
        pub element: bool,
        pub text: Option<String>,
        pub visible: Option<bool>,
        pub updates: u32,
        pub size: (f32, f32),
        pub extents: (f32, f32),
        pub location: Option<(f32, f32)>,
        pub can_draw: bool,
        pub draws: u32,
        pub styles: Vec<Style>,
        /// (text, background) colours set apart from the style
        pub colors: Vec<(u32, u32)>,
        pub map_window_open: bool,
        pub map_window_queries: u32,
        pub map_view: Option<crate::menu::MapView>,
        pub diags: Vec<Diag>,
        pub tracking: Option<Tracking>,
        pub current_map: Option<(u16, u32)>,
        pub map_record: Option<crate::poi::MapRecord>,
        /// the game's points of interest with their availability
        pub poi: Option<Vec<(crate::poi::Entry, bool)>>,
        pub poi_queries: Vec<(u16, u32)>,
        pub sticks: Option<[f32; 4]>,
        pub buttons: Option<u16>,
        /// `pad_listen` calls
        pub listens: u32,
        /// every `pad_capture` call
        pub captures: Vec<bool>,
        /// the hold mask of the last `pad_capture` call
        pub hold: Option<u16>,
        /// the client's icon art by icon id
        pub icon_art: std::collections::HashMap<u8, crate::sprites::IconArt>,
        pub textured: Vec<(u32, Vec<TexVertex>)>,
        pub minimap: Option<crate::marker::Minimap>,
        /// world (x, z, y) -> map px, as the stock transform would answer
        pub world_to_map: Option<WorldToMap>,
        pub triangles: Vec<Vec<crate::marker::ColorVertex>>,
    }

    impl MockHost {
        pub fn typical() -> MockHost {
            MockHost {
                frame: Some(Frame {
                    left: 100.0,
                    top: 200.0,
                    ppu: 1.0,
                    w_units: 248.0,
                    h_units: 248.0,
                }),
                ui_scale: 1.0,
                map_loaded: true,
                player_pos: Some((300.6, 180.2)),
                element: true,
                size: (50.0, 12.0),
                extents: (58.0, 20.0),
                can_draw: true,
                ..Default::default()
            }
        }
    }

    impl Host for MockHost {
        fn square_flag(&self) -> bool {
            self.square
        }
        fn set_square_flag(&mut self, on: bool) {
            self.square = on;
        }
        fn square_art_ready(&self) -> bool {
            self.art_ready
        }
        fn frame(&self) -> Frame {
            self.frame.expect("frame")
        }
        fn read_view(&self) -> crate::full::View {
            self.view
        }
        fn set_view(&mut self, v: &crate::full::View) {
            self.view = *v;
        }
        fn shift_center_uv(&mut self, du: f32, dv: f32) {
            self.center_shifts.push((du, dv));
        }
        fn offset_frame_origin(&mut self, dx: f32, dy: f32) {
            self.origin_shifts.push((dx, dy));
            self.view.left += dx;
            self.view.top += dy;
        }
        fn screen_size(&self) -> Option<(f32, f32)> {
            self.screen
        }
        fn set_mouse(&mut self, x: f32, y: f32) {
            self.mouse = (x, y);
            self.mouse_set.push((x, y));
        }
        fn ui_scale(&self) -> f32 {
            self.ui_scale
        }
        fn mouse(&self) -> (f32, f32) {
            self.mouse
        }
        fn now_ms(&self) -> u32 {
            self.now_ms
        }
        fn map_loaded(&self) -> bool {
            self.map_loaded
        }
        fn player_map_pos(&self) -> Option<(f32, f32)> {
            self.player_pos
        }
        fn map_pos_of_world(&self, world: [f32; 3]) -> Option<(f32, f32)> {
            self.world_to_map.and_then(|f| f(world))
        }
        fn minimap(&self) -> crate::marker::Minimap {
            self.minimap.expect("minimap")
        }
        fn current_map(&self) -> Option<(u16, u32)> {
            self.current_map
        }
        fn map_record(&self, _zone: u16, _submap: u32) -> Option<crate::poi::MapRecord> {
            self.map_record
        }
        fn poi_visible(
            &mut self,
            zone: u16,
            submap: u32,
        ) -> Option<Vec<(crate::poi::Entry, bool)>> {
            self.poi_queries.push((zone, submap));
            self.poi.clone()
        }
        fn draw_triangles(&mut self, verts: &[crate::marker::ColorVertex]) {
            self.triangles.push(verts.to_vec());
        }
        fn draw_textured(&mut self, texture: u32, verts: &[TexVertex]) {
            self.textured.push((texture, verts.to_vec()));
        }
        fn frame_quad_states(&mut self) {
            self.frame_states_reset += 1;
        }
        fn icon_art(&mut self, icon: u8) -> Option<crate::sprites::IconArt> {
            self.icon_art.get(&icon).cloned()
        }
        fn widescan_tracking(&mut self) -> Option<Tracking> {
            self.tracking
        }
        fn pad_sticks(&mut self) -> Option<[f32; 4]> {
            self.sticks
        }
        fn pad_buttons(&mut self) -> Option<u16> {
            self.buttons
        }
        fn pad_listen(&mut self) {
            self.listens += 1;
        }
        fn pad_capture(&mut self, on: bool, hold: u16) {
            self.captures.push(on);
            self.hold = Some(hold);
        }
        fn settings_get_bool(&self, key: &str) -> bool {
            *self.bools.get(key).unwrap_or(&false)
        }
        fn settings_set_bool(&mut self, key: &str, value: bool) {
            self.bools.insert(key.to_string(), value);
        }
        fn save_settings(&mut self) {
            self.saves += 1;
        }
        fn print(&mut self, line: &str) {
            self.printed.push(line.to_string());
        }
        fn element_exists(&self) -> bool {
            self.element
        }
        fn el_set_text(&mut self, text: &str) {
            self.text = Some(text.to_string());
        }
        fn el_set_visible(&mut self, on: bool) {
            self.visible = Some(on);
        }
        fn el_update(&mut self) {
            self.updates += 1;
        }
        fn el_get_size(&self) -> (f32, f32) {
            self.size
        }
        fn el_get_extents(&self) -> (f32, f32) {
            self.extents
        }
        fn el_set_location(&mut self, x: f32, y: f32) {
            self.location = Some((x, y));
        }
        fn el_can_draw(&self) -> bool {
            self.can_draw
        }
        fn el_draw(&mut self) {
            self.draws += 1;
        }
        fn el_set_colors(&mut self, text: u32, bg: u32) {
            self.colors.push((text, bg));
        }
        fn el_apply_style(&mut self, style: &Style) {
            self.styles.push(style.clone());
        }
        fn map_window_open(&mut self) -> bool {
            self.map_window_queries += 1;
            self.map_window_open
        }
        fn map_view(&mut self) -> Option<crate::menu::MapView> {
            self.map_view
        }
        fn diagnostic(&mut self, what: Diag, _overlay: &Overlay) {
            self.diags.push(what);
        }
    }

    fn enabled() -> Overlay {
        let mut o = Overlay::default();
        o.coords.enabled = true;
        o
    }

    /// Pointer mode hides the overlay until the mouse moves: run one frame
    /// with the pointer somewhere else so the next frame counts as a move.
    pub fn wake(o: &mut Overlay, h: &mut MockHost) {
        let m = h.mouse;
        h.mouse = (m.0 + 1.0, m.1 + 1.0);
        o.overlay(h);
        h.mouse = m;
    }

    #[test]
    fn disabled_overlay_only_hides_the_element() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        assert_eq!(h.text, None);
        assert_eq!(h.draws, 0);
        // and with no element at all, nothing is touched
        let mut h2 = MockHost {
            element: false,
            ..MockHost::typical()
        };
        o.render(&mut h2);
        assert_eq!(h2.visible, None);
    }

    #[test]
    fn enabled_overlay_formats_the_player_position_and_anchors_to_the_frame() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        o.render(&mut h);
        assert_eq!(h.visible, Some(true));
        assert_eq!(
            h.text.as_deref(),
            Some("(300, 180) I-6"),
            "truncated, not rounded"
        );
        // bottom/center against the visible ring frame (19 px margins)
        let (px, py) = h.location.unwrap();
        assert!((py - (200.0 + 19.0 + 210.0 - 20.0)).abs() < 1e-3, "py {py}");
        assert!(
            (px - (100.0 + 19.0 + (210.0 - 58.0) / 2.0)).abs() < 1e-3,
            "px {px}"
        );
        // rasterize, then rebuild vertices and draw on top
        assert_eq!(h.updates, 2);
        assert_eq!(h.draws, 1);
        assert_eq!(o.last.box_w, 58.0);
        assert_eq!(o.last.map_pos, (300.6, 180.2));
    }

    #[test]
    fn hook_off_or_unresolved_leaves_drawing_to_the_engine() {
        let mut o = enabled();
        o.hook_on = false;
        let mut h = MockHost::typical();
        o.render(&mut h);
        assert_eq!(h.updates, 1);
        assert_eq!(h.draws, 0);
        let mut o2 = enabled();
        let mut h2 = MockHost {
            can_draw: false,
            ..MockHost::typical()
        };
        o2.render(&mut h2);
        assert_eq!(h2.draws, 0);
        assert!(h2.location.is_some(), "still placed");
    }

    #[test]
    fn uiscale_is_applied_to_the_location() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.ui_scale = 2.5;
        h.frame = Some(Frame {
            left: 3400.0,
            top: 1500.0,
            ppu: 2.5,
            w_units: 248.0,
            h_units: 248.0,
        });
        o.render(&mut h);
        let (px, py) = h.location.unwrap();
        // Hook.dll multiplies by 2.5: the result must land inside the quad
        assert!(px * 2.5 >= 3400.0 && px * 2.5 <= 3400.0 + 620.0, "px {px}");
        assert!(py * 2.5 >= 1500.0 && py * 2.5 <= 1500.0 + 620.0, "py {py}");
    }

    #[test]
    fn square_mode_uses_the_square_insets() {
        let mut round = enabled();
        let mut hr = MockHost::typical();
        round.render(&mut hr);
        let mut square = enabled();
        let mut hs = MockHost {
            square: true,
            ..MockHost::typical()
        };
        square.render(&mut hs);
        // The generated square art is symmetric like the ring, so its insets
        // match the ring's (to the six decimals square_insets.txt holds) and
        // the box lands in the same place; art with other margins moves it.
        let same = SQUARE_INSETS
            .iter()
            .zip(ROUND_INSETS.iter())
            .all(|(a, b)| (a - b).abs() < 1e-5);
        if same {
            assert_eq!(hr.location, hs.location);
        } else {
            assert_ne!(hr.location, hs.location);
        }
    }

    #[test]
    fn no_player_entity_reads_as_origin() {
        let mut o = enabled();
        let mut h = MockHost {
            player_pos: None,
            ..MockHost::typical()
        };
        o.render(&mut h);
        assert_eq!(h.text.as_deref(), Some("(0, 0) A-1"));
    }

    #[test]
    fn pointer_mode_needs_the_map_open_and_follow() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        h.mouse = (700.0, 400.0);
        o.coords.hide_on_map = false; // keep the minimap, just follow
        assert!(!o.map_gate(&mut h), "HideOnMap off: minimap is drawn");
        assert!(o.map_open);
        wake(&mut o, &mut h);
        o.render(&mut h);
        assert!(o.pointer_mode);
        assert_eq!(h.text.as_deref(), Some(UNCALIBRATED_TEXT));
        // centred 20 px under the pointer
        let (px, py) = h.location.unwrap();
        assert_eq!(px, (700.0 - 29.0 + 0.5f32).round());
        assert_eq!(py, 420.0);

        // calibrated: the map pixel under the pointer
        o.coords.map_rect = crate::settings::MapRect {
            x: 100,
            y: 50,
            w: 1024,
            h: 1024,
        };
        o.render(&mut h);
        assert_eq!(h.text.as_deref(), Some("(300, 175) I-5"));

        // follow off: back to the frame even with the map open
        o.coords.follow_on_map = false;
        o.map_gate(&mut h);
        o.render(&mut h);
        assert!(!o.pointer_mode);
        assert_eq!(h.text.as_deref(), Some("(300, 180) I-6"));
    }

    #[test]
    fn pointer_mode_prefers_the_live_view_over_the_rect() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        h.ui_scale = 2.5;
        o.coords.hide_on_map = false;
        // a stale rect that would give a different answer
        o.coords.map_rect = crate::settings::MapRect {
            x: 100,
            y: 50,
            w: 1024,
            h: 1024,
        };
        h.map_view = Some(crate::menu::MapView {
            pan: (-239.0, -157.5),
            base: (-239.0, -256.0),
            zoom: 3.0,
            ui_size: (1536.0, 864.0),
        });
        // two cells right of the left edge, in the first visible row
        h.mouse = (480.0, 0.0);
        o.map_gate(&mut h);
        wake(&mut o, &mut h);
        o.render(&mut h);
        assert_eq!(h.text.as_deref(), Some("(64, 98) B-3"));
        // pointer right of the image: nothing is shown
        h.mouse = (3840.0, 0.0);
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        // view unreadable: the rect is the fallback
        h.map_view = None;
        h.mouse = (700.0, 400.0);
        o.render(&mut h);
        assert_eq!(h.text.as_deref(), Some("(300, 175) I-5"));
    }

    #[test]
    fn map_gate_hides_the_minimap_and_draws_the_overlay_itself() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        assert!(o.map_gate(&mut h), "HideOnMap: skip the minimap draw");
        assert!(o.pointer_mode);
        assert_eq!(h.visible, Some(false), "hidden until the pointer moves");
        assert_eq!(h.draws, 0);
        h.mouse = (700.0, 400.0);
        assert!(o.map_gate(&mut h));
        assert_eq!(
            h.text.as_deref(),
            Some(UNCALIBRATED_TEXT),
            "overlay drawn from the gate"
        );
        assert_eq!(h.draws, 1);
        // map closed: normal frame
        h.map_window_open = false;
        assert!(!o.map_gate(&mut h));
        assert!(!o.map_open);
    }

    #[test]
    fn map_gate_without_a_loaded_map_skips_everything() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        h.map_loaded = false;
        assert!(o.map_gate(&mut h));
        assert_eq!(h.text, None);
    }

    #[test]
    fn map_gate_does_not_query_the_game_when_neither_setting_needs_it() {
        let mut o = enabled();
        o.coords.hide_on_map = false;
        o.coords.follow_on_map = false;
        let mut h = MockHost::typical();
        h.map_window_open = true;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.map_window_queries, 0);
    }

    #[test]
    fn apply_settings_reads_square_and_restyles() {
        let mut o = Overlay::default();
        o.coords.font_size = 16;
        let mut h = MockHost::typical();
        h.bools.insert("Square".into(), true);
        o.apply_settings(&mut h);
        assert!(h.square);
        assert_eq!(h.styles.len(), 1);
        assert_eq!(h.styles[0].font_size, 16.0);
        assert_eq!(h.styles[0].font, "Consolas");
        assert_eq!(h.styles[0].bg_border, 4.0);
    }

    /// The stock transform for a 512 px map at scale 1: map x = world y / 5
    /// + 256, map y = 256 - world x / 5 (offsets chosen for the test).
    fn fake_transform(w: [f32; 3]) -> Option<(f32, f32)> {
        if w[1] > 1000.0 {
            return None; // "no map record" (another floor)
        }
        Some((w[2] / 5.0 + 256.0, 256.0 - w[0] / 5.0))
    }

    /// Minimap centred at (500, 400), 2 screen px per map px, dot clip
    /// radius 100 px, player at map (300, 180). The mock frame is a 248 px
    /// quad, so the ring's solid outer edge is 105 px from the centre and
    /// the plus pins on the middle of the 5 px ring, 102.5 px out.
    fn with_marker() -> (Overlay, MockHost) {
        let mut o = Overlay::default();
        o.track.enabled = true;
        let mut h = MockHost::typical();
        h.world_to_map = Some(fake_transform);
        h.minimap = Some(crate::marker::Minimap {
            center: (500.0, 400.0),
            u_per_map_px: 1.0 / 512.0,
            u_per_screen_px: 1.0 / 1024.0,
            player_uv: (300.0 / 512.0, 180.0 / 512.0),
            radius_px: 100.0,
        });
        h.tracking = Some(Tracking {
            status: 1,
            x: 0.0,
            z: 0.0,
            y: 0.0,
            index: 0x123,
            level: 50,
        });
        (o, h)
    }

    fn bbox(v: &[crate::marker::ColorVertex]) -> (f32, f32, f32, f32) {
        v.iter().fold(
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    }

    #[test]
    fn marker_is_drawn_at_the_target_when_in_view() {
        let (mut o, mut h) = with_marker();
        // world (x=350, y=270) -> map (310, 186) -> screen (520, 412)
        h.tracking.as_mut().unwrap().x = 350.0;
        h.tracking.as_mut().unwrap().y = 270.0;
        o.render(&mut h);
        assert!(o.marker.drawn);
        assert!(!o.marker.pinned);
        assert_eq!(o.marker.map, Some((310.0, 186.0)));
        assert_eq!(o.marker.screen, (520.0, 412.0));
        assert_eq!(h.triangles.len(), 1);
        let v = &h.triangles[0];
        assert_eq!(v.len(), 36);
        // size 8 units at ppu 1: outline plus spans 9 each way
        assert_eq!(bbox(v), (511.0, 403.0, 529.0, 421.0));
        assert_eq!(v[18].color, 0xffff_2020);
        assert_eq!(v[0].color, 0xff00_0000);
        // the overlay text is still handled after the marker
        assert_eq!(h.visible, Some(false), "coords disabled: element hidden");
    }

    #[test]
    fn marker_is_pinned_to_the_frame_edge_in_the_right_direction() {
        let (mut o, mut h) = with_marker();
        // far to the east: map (1310, 180) -> screen x = 500 + 2020
        h.tracking.as_mut().unwrap().y = 5270.0; // (5270/5 + 256) = 1310
        h.tracking.as_mut().unwrap().x = 380.0; // 256 - 76 = 180
        o.render(&mut h);
        assert!(o.marker.drawn && o.marker.pinned);
        // centred on the ring: the 248 px quad inset by the round art's
        // margins is 210 px across, so the ring's solid outer edge is 105 px
        // from the centre; the line is 5 px thick on this quad, so the
        // plus's centre goes 102.5 px out, whatever its size (the dot clip
        // circle at 100 px does not enter)
        let ring = 248.0 * (1.0 - ROUND_INSETS[3]) * 0.5;
        assert!((ring - 105.0).abs() < 1e-3, "{ring}");
        let (x, y) = o.marker.screen;
        assert!(
            (x - 602.5).abs() < 1e-3 && (y - 400.0).abs() < 1e-3,
            "{x} {y}"
        );
        // square frame: Chebyshev pinning onto the middle of the square
        // art's line
        let side = 248.0 * (1.0 - SQUARE_INSETS[3]) * 0.5 - 2.5;
        h.square = true;
        o.render(&mut h);
        let (x, y) = o.marker.screen;
        assert!(
            (x - (500.0 + side)).abs() < 1e-3 && (y - 400.0).abs() < 1e-3,
            "{x} {y}"
        );
        // and reaches the corner on a diagonal
        h.tracking.as_mut().unwrap().x = -4670.0; // map y = 256 + 934 = 1190 -> +2020 px
        o.render(&mut h);
        assert!(o.marker.pinned);
        let (x, y) = o.marker.screen;
        assert!(
            (x - (500.0 + side)).abs() < 1e-3 && (y - (400.0 + side)).abs() < 1e-3,
            "{x} {y}"
        );
        h.square = false;
        o.render(&mut h);
        let (x, y) = o.marker.screen;
        let d = ((x - 500.0).powi(2) + (y - 400.0).powi(2)).sqrt();
        assert!((d - 102.5).abs() < 1e-2, "on the ring: {d}");
    }

    #[test]
    fn marker_sizes_scale_with_the_pixels_per_unit() {
        let (mut o, mut h) = with_marker();
        h.frame.as_mut().unwrap().ppu = 2.5;
        o.track.size = 10;
        h.tracking.as_mut().unwrap().x = 380.0; // map y 180 -> centre
        h.tracking.as_mut().unwrap().y = 220.0; // map x 300 -> centre
        o.render(&mut h);
        assert_eq!(o.marker.screen, (500.0, 400.0));
        // half 25 px + outline 2.5 px
        assert_eq!(bbox(&h.triangles[0]), (472.5, 372.5, 527.5, 427.5));
    }

    #[test]
    fn marker_needs_the_feature_an_active_track_and_a_map_record() {
        let (mut o, mut h) = with_marker();
        o.track.enabled = false;
        o.render(&mut h);
        assert!(h.triangles.is_empty());
        assert_eq!(o.marker, MarkerLast::default());
        o.track.enabled = true;
        // nothing resolved
        let saved = h.tracking.take();
        o.render(&mut h);
        assert!(h.triangles.is_empty() && o.marker.tracking.is_none());
        // tracking struct present but idle
        h.tracking = saved;
        h.tracking.as_mut().unwrap().status = 0;
        o.render(&mut h);
        assert!(h.triangles.is_empty());
        assert!(o.marker.tracking.is_some() && !o.marker.drawn);
        h.tracking.as_mut().unwrap().status = 1;
        h.tracking.as_mut().unwrap().index = 0;
        o.render(&mut h);
        assert!(h.triangles.is_empty());
        // active but on another floor: no map record
        h.tracking.as_mut().unwrap().index = 5;
        h.tracking.as_mut().unwrap().z = 5000.0;
        o.render(&mut h);
        assert!(h.triangles.is_empty());
        assert_eq!(o.marker.map, None);
        // map scale not set yet
        h.tracking.as_mut().unwrap().z = 0.0;
        h.minimap.as_mut().unwrap().u_per_screen_px = 0.0;
        o.render(&mut h);
        assert!(h.triangles.is_empty());
        assert!(o.marker.map.is_some() && !o.marker.drawn);
    }

    #[test]
    fn marker_is_not_drawn_from_the_map_gate() {
        // HideOnMap skips the minimap; the gate draws only the overlay text
        let (mut o, mut h) = with_marker();
        o.coords.enabled = true;
        h.map_window_open = true;
        assert!(o.map_gate(&mut h)); // hidden: the pointer has not moved yet
        h.mouse = (700.0, 400.0);
        assert!(o.map_gate(&mut h));
        assert!(h.triangles.is_empty());
        assert_eq!(h.draws, 1);
    }

    #[test]
    fn delayed_memory_dump_fires_once() {
        let mut o = Overlay {
            mem_delay: 3,
            ..Overlay::default()
        };
        let mut h = MockHost::typical();
        o.render(&mut h);
        o.render(&mut h);
        assert!(h.diags.is_empty());
        o.render(&mut h);
        assert_eq!(h.diags, vec![Diag::MemNow]);
        o.render(&mut h);
        assert_eq!(h.diags.len(), 1);
    }

    // --- points of interest ------------------------------------------------

    /// A point at map px (x, y) under the test record (scale 5, no
    /// offsets): world x = map x, world y = -map y.
    fn poi(kind: u16, submap: u8, x: f32, y: f32) -> crate::poi::Entry {
        crate::poi::Entry {
            id: 1,
            kind,
            zone: 230,
            submap,
            unlock: 0,
            x: (x * 1000.0) as i32,
            y: (-y * 1000.0) as i32,
        }
    }

    /// Icons on, player at map (300, 180), 2 screen px per map px, clip
    /// radius 100 around the centre (224, 324).
    fn with_icons() -> (Overlay, MockHost) {
        let mut o = Overlay::default();
        o.icons.enabled = true;
        o.icons.size = 4;
        let mut h = MockHost::typical();
        h.minimap = Some(crate::marker::Minimap {
            center: (224.0, 324.0),
            u_per_map_px: 1.0 / 512.0,
            u_per_screen_px: 1.0 / 1024.0,
            player_uv: (300.0 / 512.0, 180.0 / 512.0),
            radius_px: 100.0,
        });
        h.current_map = Some((230, 1));
        h.map_record = Some(crate::poi::MapRecord {
            scale: 5,
            off_x: 0,
            off_y: 0,
        });
        h.poi = Some(vec![
            (poi(0, 1, 310.0, 175.0), true),  // home point, 20 px right 10 up
            (poi(0, 1, 400.0, 180.0), true),  // 200 px away: clipped
            (poi(2, 1, 305.0, 180.0), false), // locked survival guide
            (poi(7, 1, 300.0, 185.0), true),  // an exit
            (poi(6, 1, 340.0, 220.0), true),  // 80/80 px: in the square, out of the circle
        ]);
        (o, h)
    }

    #[test]
    fn locked_pois_blink_unless_told_not_to() {
        let (mut o, mut h) = with_icons();
        o.icons.style = IconStyle::Glyph;
        h.now_ms = ICON_BLINK_ON_MS - 1;
        o.pois(&mut h);
        let shown = o.icons_last.drawn;
        assert_eq!(shown, 3, "the locked guide is in the on phase");
        // the off phase of the period: the locked guide is skipped
        h.now_ms = ICON_BLINK_ON_MS;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, shown - 1);
        h.now_ms = ICON_BLINK_PERIOD_MS - 1;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, shown - 1);
        // the next period: on again (the clock may have wrapped)
        h.now_ms = 7 * ICON_BLINK_PERIOD_MS + 10;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, shown);
        // blink off: steady
        o.icons.blink = false;
        h.now_ms = ICON_BLINK_ON_MS;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, shown);
        // unlocked points never blink
        o.icons.blink = true;
        o.icons.show_locked = false;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, shown - 1);
    }

    #[test]
    fn pois_need_the_feature_a_map_and_the_table() {
        let (mut o, mut h) = with_icons();
        o.icons.enabled = false;
        o.pois(&mut h);
        assert!(h.triangles.is_empty() && h.poi_queries.is_empty());
        assert_eq!(o.icons_last, IconsLast::default());

        let (mut o, mut h) = with_icons();
        h.map_loaded = false;
        o.pois(&mut h);
        assert!(h.poi_queries.is_empty());

        let (mut o, mut h) = with_icons();
        h.current_map = None;
        o.pois(&mut h);
        assert!(h.poi_queries.is_empty() && o.icons_last.map.is_none());

        let (mut o, mut h) = with_icons();
        h.poi = None;
        o.pois(&mut h);
        assert_eq!(h.poi_queries, vec![(230, 1)]);
        assert!(h.triangles.is_empty());
        assert_eq!(o.icons_last.map, Some((230, 1)));
        assert!(!o.icons_last.available);

        // no map record for this submap: nothing to place
        let (mut o, mut h) = with_icons();
        h.map_record = None;
        o.pois(&mut h);
        assert!(h.triangles.is_empty());
        assert!(o.icons_last.available && !o.icons_last.record);

        // the frame bind runs the pass, before the frame quad and the
        // player marker, and puts the stage states back for them; the
        // mask bind and the render tail do not draw icons (the tail would
        // put them over the marker)
        let (mut o, mut h) = with_icons();
        o.frame_bind(&mut h, crate::api::TEX_MASK);
        assert!(h.poi_queries.is_empty());
        o.frame_bind(&mut h, crate::api::TEX_FRAME);
        assert_eq!(h.poi_queries, vec![(230, 1)]);
        assert!(o.icons_last.drawn > 0);
        assert_eq!(h.frame_states_reset, 1);
        o.render(&mut h);
        assert_eq!(h.poi_queries, vec![(230, 1)]);
        assert_eq!(h.frame_states_reset, 1);
        // nothing drawn (no table yet): the states are left alone
        let (mut o, mut h) = with_icons();
        h.poi = None;
        o.frame_bind(&mut h, crate::api::TEX_FRAME);
        assert_eq!(h.frame_states_reset, 0);
    }

    #[test]
    fn pois_are_placed_like_dots_clipped_and_filtered() {
        let (mut o, mut h) = with_icons();
        o.pois(&mut h);
        assert!(o.icons_last.available);
        assert_eq!(o.icons_last.candidates, 5);
        assert_eq!(
            o.icons_last.drawn, 3,
            "clipped one and the out-of-circle one"
        );
        assert_eq!(h.triangles.len(), 1, "one batch");
        let v = &h.triangles[0];
        assert_eq!(v.len() % 3, 0);
        // the home point glyph sits around (244, 314): 20 px right, 10 up
        let hp = crate::icons::color(crate::poi::Kind::HomePoint);
        let (x0, y0, x1, y1) = bbox(
            &v.iter()
                .copied()
                .filter(|p| p.color == hp)
                .collect::<Vec<_>>(),
        );
        assert!((x0 + x1) / 2.0 - 244.0 < 0.01 && ((y0 + y1) / 2.0 - 314.0).abs() < 0.01);
        assert!(
            (y1 - y0 - 8.0).abs() < 0.01,
            "size 4 units at ppu 1 -> 8 px tall"
        );
        // the locked guide is dimmed
        let sg = crate::icons::locked_color(crate::icons::color(crate::poi::Kind::SurvivalGuide));
        assert!(v.iter().any(|p| p.color == sg));
        assert!(!v
            .iter()
            .any(|p| p.color == crate::icons::color(crate::poi::Kind::SurvivalGuide)));

        // hide locked and exits
        let (mut o, mut h) = with_icons();
        o.icons.show_locked = false;
        o.icons.show_exits = false;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, 1);

        // the square frame clips by Chebyshev distance: the maw at 80/80 shows
        let (mut o, mut h) = with_icons();
        h.square = true;
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, 4);

        // sizes scale with the pixels per unit
        let (mut o, mut h) = with_icons();
        h.frame.as_mut().unwrap().ppu = 2.0;
        o.pois(&mut h);
        let v = &h.triangles[0];
        let (_, y0, _, y1) = bbox(
            &v.iter()
                .copied()
                .filter(|p| p.color == hp)
                .collect::<Vec<_>>(),
        );
        assert!((y1 - y0 - 16.0).abs() < 0.01);
    }

    /// A 16x16 part with one sprite covering it, at texture (0.25..0.5).
    fn art16() -> crate::sprites::IconArt {
        crate::sprites::IconArt {
            x0: 0.0,
            y0: 0.0,
            x1: 16.0,
            y1: 16.0,
            quads: vec![crate::sprites::SpriteQuad {
                name: *b"menuicon\0\0\0\0\0\0\0\0",
                node: 1,
                texture: 0xabc,
                corners: [(0.0, 0.0), (16.0, 0.0), (0.0, 16.0), (16.0, 16.0)],
                uv: [(0.25, 0.25), (0.5, 0.25), (0.25, 0.5), (0.5, 0.5)],
            }],
        }
    }

    #[test]
    fn pois_use_the_clients_art_when_it_resolves() {
        let (mut o, mut h) = with_icons();
        h.icon_art.insert(0x0c, art16()); // home points only
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, 3);
        assert_eq!(o.icons_last.art, 1, "the visible home point");
        assert_eq!(h.textured.len(), 1);
        let (tex, v) = &h.textured[0];
        assert_eq!(*tex, 0xabc);
        assert_eq!(v.len(), 6);
        // size 4 units -> 8 px for the 16-unit part, centred on (244, 314)
        let (x0, y0, x1, y1) = v.iter().fold(
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |(a, b, c, d), p| (a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)),
        );
        assert!((x0 - 240.0).abs() < 0.01 && (x1 - 248.0).abs() < 0.01);
        assert!((y0 - 310.0).abs() < 0.01 && (y1 - 318.0).abs() < 0.01);
        assert!(
            v.iter().all(|p| p.color == 0xff80_8080),
            "neutral colour for the game's doubling draw, alpha doubling 0x80 texels to opaque"
        );
        assert_eq!((v[0].u, v[0].v), (0.25, 0.25));
        assert_eq!((v[5].u, v[5].v), (0.5, 0.5));
        // the others still got glyphs
        assert_eq!(h.triangles.len(), 1);
        let hp = crate::icons::color(crate::poi::Kind::HomePoint);
        assert!(!h.triangles[0].iter().any(|p| p.color == hp));

        // locked art is dimmed
        let (mut o, mut h) = with_icons();
        h.icon_art.insert(0x0d, art16()); // the locked survival guide
        o.pois(&mut h);
        assert_eq!(h.textured.len(), 1);
        assert!(h.textured[0]
            .1
            .iter()
            .all(|p| p.color == crate::icons::art_diffuse(false, 100)));

        // the glyph style ignores the art
        let (mut o, mut h) = with_icons();
        h.icon_art.insert(0x0c, art16());
        o.icons.style = IconStyle::Glyph;
        o.pois(&mut h);
        assert!(h.textured.is_empty());
        assert_eq!(o.icons_last.art, 0);
        assert_eq!(o.icons_last.drawn, 3);
    }

    #[test]
    fn pois_grow_with_the_zoom_on_the_curve() {
        // the helper's view is the stock zoom 1.0 (2 px per map px): as set
        let (mut o, mut h) = with_icons();
        h.icon_art.insert(0x0c, art16());
        let height = |h: &MockHost| {
            let (y0, y1) = h.textured[0]
                .1
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
            y1 - y0
        };
        o.pois(&mut h);
        assert!((height(&h) - 8.0).abs() < 0.01);
        // zoomed in twice: 2 ^ 0.75
        let mut mm = h.minimap.unwrap();
        mm.u_per_screen_px = 1.0 / 2048.0;
        h.minimap = Some(mm);
        h.textured.clear();
        o.pois(&mut h);
        assert!((height(&h) - 8.0 * 2f32.powf(0.75)).abs() < 0.01);
        // a curve of 0 holds the size; 1 follows the map
        o.icons.zoom_curve = 0;
        h.textured.clear();
        o.pois(&mut h);
        assert!((height(&h) - 8.0).abs() < 0.01);
        o.icons.zoom_curve = 100;
        h.textured.clear();
        o.pois(&mut h);
        assert!((height(&h) - 16.0).abs() < 0.01);
        // zoomed out to half: the shrink curve, not the zoom curve
        mm.u_per_screen_px = 1.0 / 512.0;
        h.minimap = Some(mm);
        o.icons.shrink_curve = 35;
        h.textured.clear();
        o.pois(&mut h);
        assert!((height(&h) - 8.0 * 0.5f32.powf(0.35)).abs() < 0.01);
        o.icons.shrink_curve = 0;
        h.textured.clear();
        o.pois(&mut h);
        assert!(
            (height(&h) - 8.0).abs() < 0.01,
            "0 holds the size zoomed out"
        );
        mm.u_per_screen_px = 1.0 / 2048.0;
        h.minimap = Some(mm);
        // the full map measures from its fit zoom: 500 px tall screen, fit
        // 500/512 px per map px; at 4 px per map px (u 1/2048) the icons are
        // (4 / fit) ^ 0.75 of the full map's own size
        o.icons.zoom_curve = 75;
        o.full.on = true;
        o.full_cfg.icon_size = 4;
        h.screen = Some((1000.0, 500.0));
        h.textured.clear();
        o.pois(&mut h);
        let fit: f32 = 500.0 / 512.0;
        assert!((height(&h) - 8.0 * (4.0 / fit).powf(0.75)).abs() < 0.01);
        // no screen size yet: the size as set
        h.screen = None;
        h.textured.clear();
        o.pois(&mut h);
        assert!((height(&h) - 8.0).abs() < 0.01);
    }

    #[test]
    fn pois_take_the_full_maps_own_size_while_it_is_on() {
        let (mut o, mut h) = with_icons();
        h.icon_art.insert(0x0c, art16());
        o.full_cfg.icon_size = 8;
        o.icons.size = 4;
        o.pois(&mut h);
        let span = |v: &[TexVertex]| {
            v.iter()
                .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)))
        };
        let (y0, y1) = span(&h.textured[0].1);
        assert!((y1 - y0 - 8.0).abs() < 0.01, "the minimap's size: 4 units");
        o.full.on = true;
        h.textured.clear();
        o.pois(&mut h);
        let (y0, y1) = span(&h.textured[0].1);
        assert!((y1 - y0 - 16.0).abs() < 0.01, "the full map's: 8 units");
        // the glyphs too: the one home point alone, 16 px plus the outline
        o.icons.style = IconStyle::Glyph;
        o.icons.show_locked = false;
        o.icons.show_exits = false;
        h.triangles.clear();
        o.pois(&mut h);
        assert_eq!(o.icons_last.drawn, 1);
        let (_, y0, _, y1) = bbox(&h.triangles[0]);
        assert!((y1 - y0 - 18.0).abs() < 0.01, "{}", y1 - y0);
    }

    // --- the full-screen map -----------------------------------------------

    fn with_full() -> (Overlay, MockHost) {
        let mut h = MockHost::typical();
        h.screen = Some((1000.0, 500.0));
        h.view = crate::full::View {
            left: 100.0,
            top: 200.0,
            ppu: 1.0,
            u_per_screen_px: 1.0 / 1024.0,
            center: (224.0, 324.0),
            diameter: 220.0,
            map_h: 220.0,
            frame: (248.0, 248.0),
            opacity: 0xcc,
        };
        h.minimap = Some(crate::marker::Minimap {
            center: (500.0, 250.0),
            u_per_map_px: 1.0 / 512.0,
            u_per_screen_px: 1.0 / 1024.0,
            player_uv: (300.0 / 512.0, 180.0 / 512.0),
            radius_px: 500.0,
        });
        (Overlay::default(), h)
    }

    #[test]
    fn full_enter_rewrites_the_view_and_exit_restores_it() {
        let (mut o, mut h) = with_full();
        let stock = h.view;
        o.full_enter(&mut h);
        assert!(o.full.on);
        assert!((o.full.zoom - 500.0 / 512.0).abs() < 1e-4, "fit by default");
        let v = h.view;
        assert_eq!(v.center, (500.0, 250.0));
        assert_eq!(v.ppu, 1.0, "the stock scale stays");
        assert!(
            (v.diameter * v.ppu - 500.0).abs() < 1e-3,
            "the quad grows in units to a square on the height"
        );
        assert!((v.left - 250.0).abs() < 1e-3 && v.top.abs() < 1e-3);
        assert_eq!(o.full.center, (256.0, 256.0), "centred on the map");
        assert!(h.square, "square clip covers the whole quad");
        assert_eq!(o.full.view, Some(v));
        // every frame re-applies (the stock may have reset the fields)
        h.view = stock;
        h.square = false;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view, v);
        assert!(h.square);
        // entering twice is harmless
        o.full_enter(&mut h);
        assert_eq!(o.full.saved, Some((stock, false)));
        o.full_exit(&mut h);
        assert!(!o.full.on);
        assert_eq!(h.view, stock);
        assert!(!h.square);
        // the opening zoom setting is a percentage of the fit
        o.full_cfg.zoom = 200;
        o.full_enter(&mut h);
        assert!((o.full.zoom - 2.0 * 500.0 / 512.0).abs() < 1e-4);
        o.full_exit(&mut h);
        // no screen size: nothing applied, still on
        h.screen = None;
        o.full_enter(&mut h);
        assert!(o.full.on && o.full.view.is_none());
        assert_eq!(h.view, stock);
    }

    #[test]
    fn full_mask_sizes_the_quad_apart_from_the_zoom() {
        let (mut o, mut h) = with_full();
        o.full_cfg.mask = 50;
        o.full_enter(&mut h);
        let z = o.full.zoom;
        let v = h.view;
        assert!((v.diameter * v.ppu - 250.0).abs() < 1e-3, "half the height");
        assert_eq!(v.frame, (v.diameter, v.diameter));
        assert_eq!(v.center, (500.0, 250.0), "still centred");
        assert!((v.left - 375.0).abs() < 1e-3 && (v.top - 125.0).abs() < 1e-3);
        assert!(
            (o.full.zoom - 500.0 / 512.0).abs() < 1e-4,
            "the fit is the screen's, not the mask's"
        );
        assert!((v.u_per_screen_px - 1.0 / (512.0 * z)).abs() < 1e-9);
        // changed while on: the next frame takes it
        o.full_cfg.mask = 200;
        o.map_gate(&mut h);
        assert!((h.view.diameter * h.view.ppu - 1000.0).abs() < 1e-3);
        // the wider frame must still be filled by the image: the zoom
        // rises to the frame's fit (and the geometry already carries it)
        assert!((o.full.zoom - 1000.0 / 512.0).abs() < 1e-4, "zoom raised");
        assert!((h.view.u_per_screen_px - 1.0 / 1000.0).abs() < 1e-9);
        assert_eq!(o.full.center, (256.0, 256.0));
        o.full_exit(&mut h);
    }

    #[test]
    fn full_refuses_without_a_map_and_closes_when_the_map_goes() {
        let (mut o, mut h) = with_full();
        let stock = h.view;
        h.map_loaded = false;
        o.full_enter(&mut h);
        assert!(!o.full.on, "nothing to show: not entered");
        assert_eq!(h.view, stock);
        assert!(h.captures.is_empty(), "the pad and mouse stay the game's");
        assert_eq!(h.printed, vec![crate::command::MSG_NO_MAP]);
        h.printed.clear();
        // on, then zoning (the map goes): closed on the next frame, quietly
        h.map_loaded = true;
        o.full_enter(&mut h);
        assert!(o.full.on);
        h.map_loaded = false;
        assert!(!o.map_gate(&mut h));
        assert!(!o.full.on);
        assert_eq!(h.view, stock);
        assert!(!h.square);
        assert_eq!(h.captures, vec![true, false]);
        assert!(h.printed.is_empty(), "closing says nothing");
    }

    #[test]
    fn full_opacity_follows_the_minimap_or_the_setting() {
        let (mut o, mut h) = with_full();
        // `minimap`: the minimap's byte, untouched and tracked live
        o.full_cfg.opacity = None;
        o.full_enter(&mut h);
        assert_eq!(h.view.opacity, 0xcc);
        h.view.opacity = 0x80; // `//ffxidb opacity 50` while the map is open
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 0x80, "left as the minimap has it");
        o.full_exit(&mut h);
        assert_eq!(h.view.opacity, 0x80, "the meanwhile change sticks");
        // a percentage of its own: applied every frame, the stock byte back on exit
        o.full_cfg.opacity = Some(60);
        o.full_enter(&mut h);
        assert_eq!(h.view.opacity, 153);
        h.view.opacity = 0x80;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 153, "re-applied each frame");
        // changing the setting while on takes effect on the next frame
        o.full_cfg.opacity = Some(100);
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 254);
        o.full_exit(&mut h);
        assert_eq!(h.view.opacity, 0x80, "what was there at entry");
        assert_eq!(h.view.diameter, 220.0, "the rest of the view too");
    }

    #[test]
    fn full_opacity_fades_to_the_moving_setting_and_back() {
        let (mut o, mut h) = with_full();
        // defaults: opaque standing, half on the move
        o.full_enter(&mut h);
        assert_eq!(h.view.opacity, 254);
        h.now_ms = 16;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 254, "standing: opaque");
        // a step: the fade starts, half way after a quarter second
        h.player_pos = Some((301.0, 180.2));
        h.now_ms = 32;
        assert!(!o.map_gate(&mut h));
        assert!(h.view.opacity > 240, "just started: {}", h.view.opacity);
        h.now_ms = 32 + full::FADE_MS / 2;
        h.player_pos = Some((301.3, 180.2)); // still walking
        assert!(!o.map_gate(&mut h));
        // 266 ms of the 500 since the last standing frame
        assert!(
            (h.view.opacity as i32 - 186).abs() <= 2,
            "half way: {}",
            h.view.opacity
        );
        h.now_ms = 32 + full::FADE_MS;
        h.player_pos = Some((301.5, 180.2));
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 127, "the moving opacity");
        // stops: half strength through the grace, then back up
        let stop = h.now_ms;
        h.now_ms = stop + full::STOP_GRACE_MS - 1;
        assert!(!o.map_gate(&mut h));
        assert_eq!(
            h.view.opacity, 127,
            "a still frame mid-stride changes nothing"
        );
        h.now_ms = stop + full::STOP_GRACE_MS;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 127, "the fade back starts here");
        h.now_ms = stop + full::STOP_GRACE_MS + full::FADE_MS / 2;
        assert!(!o.map_gate(&mut h));
        assert!(
            (h.view.opacity as i32 - 191).abs() <= 2,
            "half way back: {}",
            h.view.opacity
        );
        h.now_ms = stop + full::STOP_GRACE_MS + full::FADE_MS;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 254, "back to standing");
        // the moving setting changing applies on the next frame
        o.full_cfg.moving_opacity = 20;
        h.player_pos = Some((302.0, 180.2));
        h.now_ms += 16;
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 51, "a changed setting snaps");
        // exit mid-fade: the stock byte comes back whole
        o.full_exit(&mut h);
        assert_eq!(h.view.opacity, 0xcc, "what was there at entry");
        // reopened while walking: at the moving opacity from the first frame
        o.full_cfg.moving_opacity = 50;
        o.full_enter(&mut h);
        assert_eq!(h.view.opacity, 254, "the first frame seeds the position");
        h.player_pos = Some((303.0, 180.2));
        h.now_ms += 16;
        assert!(!o.map_gate(&mut h));
        h.now_ms += full::FADE_MS;
        h.player_pos = Some((304.0, 180.2));
        assert!(!o.map_gate(&mut h));
        assert_eq!(h.view.opacity, 127);
    }

    #[test]
    fn full_pan_shifts_the_centre_and_the_mouse_is_owned() {
        let (mut o, mut h) = with_full();
        o.pan(&mut h);
        assert!(h.center_shifts.is_empty(), "off: untouched");
        assert!(!o.mouse(&mut h, crate::full::MOUSE_DOWN, 0, 0, (10.0, 10.0)));
        o.full_enter(&mut h);
        o.full.set_zoom(2.0);
        // the player is at map px (300, 180) in the stock's stored uv
        o.full.center = (300.0, 180.0);
        assert!(o.mouse(&mut h, crate::full::MOUSE_DOWN, 0, 0, (10.0, 10.0)));
        assert!(o.mouse(&mut h, crate::full::MOUSE_MOVE, 0, 0, (30.0, 10.0)));
        assert_eq!(h.mouse_set, vec![(10.0, 10.0), (30.0, 10.0)]);
        assert!((o.full.center.0 - 290.0).abs() < 1e-4);
        o.pan(&mut h);
        assert_eq!(h.center_shifts.len(), 1);
        assert!((h.center_shifts[0].0 + 10.0 / 512.0).abs() < 1e-6);
        assert_eq!(h.center_shifts[0].1, 0.0);
        assert!((o.full.pan.0 + 10.0).abs() < 1e-4 && o.full.pan.1 == 0.0);
        // the player walks 10 map px east: the centre stays put, so the
        // shift from the player grows to 20 (pinned, not following)
        let mut mm = h.minimap.unwrap();
        mm.player_uv = (310.0 / 512.0, 180.0 / 512.0);
        h.minimap = Some(mm);
        o.pan(&mut h);
        assert!((h.center_shifts[1].0 + 20.0 / 512.0).abs() < 1e-6);
        assert!((o.full.pan.0 + 20.0).abs() < 1e-4);
        assert!((o.full.center.0 - 290.0).abs() < 1e-4);
        mm.player_uv = (300.0 / 512.0, 180.0 / 512.0);
        h.minimap = Some(mm);
        o.pan(&mut h);
        // the marker: the frame origin moves by minus the pan in screen px
        // (2 px per map px here) at the frame bind, and is put back at the
        // render tail; the mask bind does nothing
        let before = h.view;
        o.frame_bind(&mut h, crate::api::TEX_MASK);
        assert!(h.origin_shifts.is_empty());
        o.frame_bind(&mut h, crate::api::TEX_FRAME);
        assert_eq!(h.origin_shifts, vec![(20.0, 0.0)]);
        assert_eq!(h.view.left, before.left + 20.0);
        o.render(&mut h);
        assert_eq!(h.view, before);
        // no pan: no shift
        o.full.pan = (0.0, 0.0);
        o.frame_bind(&mut h, crate::api::TEX_FRAME);
        assert_eq!(h.origin_shifts.len(), 1);
    }

    #[test]
    fn close_key_shuts_the_full_map_and_is_blocked_with_its_release() {
        use crate::offsets::windower::{DIK_ESCAPE, KEY_PRESSED};
        let (mut o, mut h) = with_full();
        let stock = h.view;
        // off: nothing is taken, not even the close key
        assert!(!o.key(&mut h, DIK_ESCAPE, KEY_PRESSED, 0));
        assert!(!o.key(&mut h, DIK_ESCAPE, 0, 0));
        o.full_enter(&mut h);
        // other keys, and a key another plugin already blocked, pass
        assert!(!o.key(&mut h, 0x1c, KEY_PRESSED, 0));
        assert!(!o.key(&mut h, DIK_ESCAPE, KEY_PRESSED, 1));
        assert!(o.full.on);
        // the close key: map off, press and release both blocked. The
        // flags and blocked bytes arrive with uninitialised upper bytes.
        assert!(o.key(
            &mut h,
            DIK_ESCAPE,
            0xdead_ee00 | KEY_PRESSED | 0x03,
            0x0012_3400
        ));
        assert!(!o.full.on);
        assert_eq!(h.view, stock);
        assert!(
            o.key(&mut h, DIK_ESCAPE, 0xdead_ee00, 0x0012_3400),
            "the release of a consumed press"
        );
        assert!(!o.key(&mut h, DIK_ESCAPE, 0, 0), "a later release passes");
        // no close key configured
        o.full_cfg.close_key = 0;
        o.full_enter(&mut h);
        assert!(!o.key(&mut h, DIK_ESCAPE, KEY_PRESSED, 0));
        assert!(o.full.on);
        // watching prints each event
        o.key_watch = true;
        o.key(&mut h, 0x1c, KEY_PRESSED, 0);
        assert_eq!(h.printed.last().unwrap(), "  key 0x1c down flags 0x40");
    }

    #[test]
    fn sticks_pan_and_zoom_the_full_map_and_are_captured_while_it_is_on() {
        let (mut o, mut h) = with_full();
        o.full_cfg.hold_button = 0;
        o.full_cfg.zoom = 200; // room to pan: the fit has none
        h.now_ms = 5000;
        h.sticks = Some([1.0, 0.0, 0.0, 0.0]);
        o.map_gate(&mut h);
        assert!(h.captures.is_empty(), "off: the pad is the game's");
        o.full_enter(&mut h);
        assert_eq!(h.captures, vec![true]);
        assert_eq!(h.hold, Some(0));
        let z = o.full.zoom;
        let pan = o.full.center;
        o.map_gate(&mut h);
        assert_eq!(o.full.center, pan, "the first frame only starts the clock");
        // 100 ms of full right: the map slides 150 screen px right, so the
        // view centre goes left (west) by that in map px, like a drag
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert!((o.full.center.0 - (pan.0 - 150.0 / z)).abs() < 1e-3);
        assert_eq!(o.full.center.1, pan.1);
        // up slides the map up the screen: the centre goes down the map
        let pan = o.full.center;
        h.sticks = Some([0.0, 1.0, 0.0, 0.0]);
        h.now_ms += 50;
        o.map_gate(&mut h);
        assert_eq!(o.full.center.0, pan.0);
        assert!((o.full.center.1 - (pan.1 + 75.0 / z)).abs() < 1e-3);
        // inside the dead zone: nothing; a stall is capped at 100 ms
        let pan = o.full.center;
        h.sticks = Some([0.15, -0.15, 0.0, 0.0]);
        h.now_ms += 5000;
        o.map_gate(&mut h);
        assert_eq!(o.full.center, pan);
        h.sticks = Some([-1.0, 0.0, 0.0, 0.0]);
        h.now_ms += 5000;
        o.map_gate(&mut h);
        assert!(
            (o.full.center.0 - (pan.0 + 150.0 / z)).abs() < 1e-3,
            "capped stall"
        );
        // right stick up zooms in about the screen centre, down zooms out
        assert_eq!(o.full.zoom, z);
        h.sticks = Some([0.0, 0.0, 0.0, 1.0]);
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert!((o.full.zoom - z * PAD_ZOOM_PER_S.powf(0.1)).abs() < 1e-3);
        h.sticks = Some([0.0, 0.0, 0.0, -1.0]);
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert!((o.full.zoom - z).abs() < 1e-3);
        // no pad state at all: nothing moves
        let pan = o.full.center;
        h.sticks = None;
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert_eq!(o.full.center, pan);
        // closing hands the sticks back
        o.full_exit(&mut h);
        assert_eq!(h.captures, vec![true, false]);
        assert_eq!(o.stick_ms, None);
        o.full_exit(&mut h);
        assert_eq!(h.captures.len(), 2, "already off: not repeated");
    }

    #[test]
    fn sticks_work_only_behind_the_hold_button_when_one_is_set() {
        let (mut o, mut h) = with_full();
        assert_eq!(o.full_cfg.hold_button, 0x0200, "rb by default");
        o.full_cfg.zoom = 200;
        h.now_ms = 5000;
        h.sticks = Some([1.0, 0.0, 0.0, 1.0]);
        o.full_enter(&mut h);
        assert_eq!(h.hold, Some(0x0200), "the intercept is told the chord");
        o.map_gate(&mut h);
        let (z, pan) = (o.full.zoom, o.full.center);
        // no intercept (a DirectInput pad): the button cannot be seen, so
        // the sticks are left to the game
        h.buttons = None;
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert_eq!((o.full.zoom, o.full.center), (z, pan));
        // the button up: the sticks are the game's
        h.buttons = Some(0x1000);
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert_eq!((o.full.zoom, o.full.center), (z, pan));
        // the button down: they pan and zoom, timed from the last frame
        h.buttons = Some(0x1200);
        h.now_ms += 100;
        o.map_gate(&mut h);
        assert!((o.full.center.0 - (pan.0 - 150.0 / z)).abs() < 1e-3);
        assert!((o.full.zoom - z * PAD_ZOOM_PER_S.powf(0.1)).abs() < 1e-3);
        // a changed chord reaches the intercept at the next capture call
        o.full_exit(&mut h);
        o.full_cfg.hold_button = 0x0100;
        o.full_enter(&mut h);
        assert_eq!(h.hold, Some(0x0100));
    }

    #[test]
    fn cancel_button_press_shuts_the_full_map() {
        let (mut o, mut h) = with_full();
        o.full_cfg.cancel_button = 0x2000; // b, as the hold button names it
        h.buttons = Some(0x2000);
        assert!(!o.map_gate(&mut h), "off: the pad is not read");
        assert_eq!(o.pad_prev, None);
        o.full_enter(&mut h);
        o.map_gate(&mut h);
        assert!(o.full.on, "already held when the map opened: not a press");
        h.buttons = Some(0);
        o.map_gate(&mut h);
        h.buttons = Some(0x2000 | 0x1000);
        o.map_gate(&mut h);
        assert!(!o.full.on, "a fresh press closes it");
        // another button, with the watch on, is printed by name and ignored
        o.full_enter(&mut h);
        o.pad_watch = true;
        h.buttons = Some(0x2000 | 0x1000 | 0x0010);
        o.map_gate(&mut h);
        assert!(o.full.on);
        assert_eq!(
            h.printed.last().unwrap(),
            "  pad pressed: start (held 0x3010)"
        );
        // the intercept drops out (no XInput read yet): the next state seen
        // seeds again, so a button down then is not a press
        h.buttons = None;
        o.map_gate(&mut h);
        assert_eq!(o.pad_prev, None);
        h.buttons = Some(0x2000);
        o.map_gate(&mut h);
        assert!(o.full.on, "first sight after a gap is not a press");
        // no button configured: nothing happens
        o.full_cfg.cancel_button = 0;
        h.buttons = Some(0);
        o.map_gate(&mut h);
        h.buttons = Some(0x2000);
        o.map_gate(&mut h);
        assert!(o.full.on);
    }

    #[test]
    fn full_mode_shows_pointer_coordinates() {
        let (mut o, mut h) = with_full();
        o.coords.enabled = true;
        o.full_enter(&mut h);
        o.overlay(&mut h);
        assert!(o.pointer_mode);
        assert_eq!(h.visible, Some(false), "hidden until the pointer moves");
        h.mouse = (520.0, 240.0); // 20 px right, 10 up of the centre at 2 px/map px
        o.overlay(&mut h);
        assert_eq!(h.text.as_deref(), Some(&*format_coords(310, 175)));
        assert_eq!(h.visible, Some(true));
    }

    #[test]
    fn full_map_names_the_point_under_the_pointer() {
        use crate::poi::Kind;
        let (mut o, mut h) = with_full();
        o.coords.enabled = true;
        o.icons.enabled = true;
        o.icons.style = IconStyle::Glyph;
        h.current_map = Some((230, 1));
        h.map_record = Some(crate::poi::MapRecord {
            scale: 5,
            off_x: 0,
            off_y: 0,
        });
        h.poi = Some(vec![
            (poi(0, 1, 310.0, 175.0), true),  // home point at screen (520, 240)
            (poi(2, 1, 310.0, 185.0), false), // locked guide at (520, 260)
        ]);
        o.full_enter(&mut h);
        // a frame as RenderImpl runs it: the icons from the frame bind,
        // the label from the tail
        fn frame(o: &mut Overlay, h: &mut MockHost) {
            o.frame_bind(h, crate::api::TEX_FRAME);
            o.render(h);
        }
        frame(&mut o, &mut h); // hidden until the pointer moves
        h.mouse = (521.0, 241.0);
        frame(&mut o, &mut h);
        assert_eq!(o.icons_last.hover, Some((Kind::HomePoint, true)));
        assert_eq!(
            h.text.as_deref(),
            Some(&*format!("Home Point {}", format_coords(310, 175)))
        );
        assert_eq!(h.visible, Some(true));
        // the locked one is named through its blink-off too
        h.now_ms += ICON_BLINK_ON_MS + 1;
        h.mouse = (519.0, 261.0);
        frame(&mut o, &mut h);
        assert_eq!(o.icons_last.hover, Some((Kind::SurvivalGuide, false)));
        assert_eq!(o.icons_last.drawn, 1, "the blink still hides it");
        assert_eq!(
            h.text.as_deref(),
            Some(&*format!(
                "Survival Guide (locked) {}",
                format_coords(309, 185)
            ))
        );
        // off every icon: the coordinates alone
        h.mouse = (600.0, 300.0);
        frame(&mut o, &mut h);
        assert_eq!(o.icons_last.hover, None);
        assert_eq!(h.text.as_deref(), Some(&*format_coords(350, 205)));
        // icons off: nothing to be over
        h.mouse = (521.0, 241.0);
        o.icons.enabled = false;
        frame(&mut o, &mut h);
        assert_eq!(o.icons_last.hover, None);
        assert_eq!(h.text.as_deref(), Some(&*format_coords(310, 175)));
        // the minimap: the pointer is not on it
        o.icons.enabled = true;
        o.full_exit(&mut h);
        frame(&mut o, &mut h);
        assert_eq!(o.icons_last.hover, None);
    }

    #[test]
    fn hover_text_leads_with_the_entity_then_the_kind() {
        use crate::poi::Kind;
        let c = format_coords(1, 2);
        assert_eq!(hover_text(None, None, 1, 2), c);
        assert_eq!(
            hover_text(None, Some((Kind::Waypoint, true)), 1, 2),
            format!("Waypoint {}", c)
        );
        assert_eq!(
            hover_text(None, Some((Kind::HomePoint, false)), 1, 2),
            format!("Home Point (locked) {}", c)
        );
        assert_eq!(
            hover_text(Some("Zanneki"), None, 1, 2),
            format!("Zanneki {}", c)
        );
        assert_eq!(
            hover_text(Some("Zanneki"), Some((Kind::HomePoint, true)), 1, 2),
            format!("Zanneki Home Point {}", c)
        );
        assert_eq!(hover_text(Some(""), None, 1, 2), c, "no name: nothing");
    }

    #[test]
    fn entity_hover_is_taken_on_the_full_map_only_and_lasts_a_frame() {
        let (mut o, mut h) = with_full();
        assert!(!o.hover_entity("Zanneki"), "minimap: the stock label's");
        assert_eq!(o.entity_hover, None);
        o.full_enter(&mut h);
        assert!(
            o.hover_entity("Zanneki"),
            "full map: ours, the stock skipped"
        );
        assert_eq!(o.entity_hover.as_deref(), Some("Zanneki"));
        assert!(o.hover_entity(""), "an empty name still skips the stock");
        assert_eq!(
            o.entity_hover.as_deref(),
            Some("Zanneki"),
            "and keeps the last"
        );
        o.map_gate(&mut h);
        assert_eq!(o.entity_hover, None, "cleared for the next frame's dots");
    }

    #[test]
    fn idle_alpha_is_full_then_fades_to_nothing() {
        assert_eq!(idle_alpha(0), 255);
        assert_eq!(idle_alpha(POINTER_IDLE_MS), 255);
        assert_eq!(idle_alpha(POINTER_IDLE_MS + POINTER_FADE_MS / 2), 128);
        assert_eq!(idle_alpha(POINTER_IDLE_MS + POINTER_FADE_MS), 0);
        assert_eq!(idle_alpha(u32::MAX), 0);
        assert_eq!(scale_alpha(0xa020_2020, 255), 0xa020_2020);
        assert_eq!(scale_alpha(0xa020_2020, 128), 0x5020_2020);
        assert_eq!(scale_alpha(0xffff_ffff, 0), 0x00ff_ffff);
    }

    #[test]
    fn pointer_overlay_hides_until_the_mouse_moves_and_fades_when_idle() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        h.mouse = (700.0, 400.0);
        h.now_ms = 1000;
        o.coords.hide_on_map = false;
        o.map_gate(&mut h);
        // opened: nothing until the pointer moves, however long it rests
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        assert_eq!(h.draws, 0);
        h.now_ms += 60_000;
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        assert!(h.colors.is_empty(), "no colour change while hidden at full");
        // a move: shown at the configured colours (already on the element)
        h.mouse = (710.0, 400.0);
        o.render(&mut h);
        assert_eq!(h.visible, Some(true));
        assert_eq!(h.text.as_deref(), Some(UNCALIBRATED_TEXT));
        assert_eq!(h.draws, 1);
        assert!(h.colors.is_empty());
        // resting for the idle time: still full
        h.now_ms += POINTER_IDLE_MS;
        o.render(&mut h);
        assert_eq!(h.visible, Some(true));
        assert!(h.colors.is_empty());
        // half way through the fade: both colours at half alpha
        h.now_ms += POINTER_FADE_MS / 2;
        o.render(&mut h);
        assert_eq!(h.visible, Some(true));
        assert_eq!(
            h.colors.last(),
            Some(&(
                scale_alpha(o.coords.text_color, 128),
                scale_alpha(o.coords.bg_color, 128)
            ))
        );
        let n = h.colors.len();
        o.render(&mut h);
        assert_eq!(h.colors.len(), n, "the same alpha is not re-applied");
        // faded out: hidden, nothing drawn
        h.now_ms += POINTER_FADE_MS / 2;
        let draws = h.draws;
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        assert_eq!(h.draws, draws);
        // a move brings it straight back at full strength
        h.mouse = (720.0, 400.0);
        o.render(&mut h);
        assert_eq!(h.visible, Some(true));
        assert_eq!(
            h.colors.last(),
            Some(&(o.coords.text_color, o.coords.bg_color)),
            "the configured colours restored"
        );
        // back on the frame: full strength, and the next opening starts
        // hidden again even with the pointer where it was
        h.now_ms += POINTER_IDLE_MS + POINTER_FADE_MS;
        o.render(&mut h);
        assert_eq!(h.visible, Some(false));
        h.map_window_open = false;
        o.map_gate(&mut h);
        o.render(&mut h);
        assert!(!o.pointer_mode);
        assert_eq!(h.visible, Some(true));
        assert_eq!(
            h.colors.last(),
            Some(&(o.coords.text_color, o.coords.bg_color))
        );
        assert_eq!(h.text.as_deref(), Some("(300, 180) I-6"));
        h.map_window_open = true;
        o.map_gate(&mut h);
        o.render(&mut h);
        assert!(o.pointer_mode);
        assert_eq!(h.visible, Some(false), "re-armed on re-entry");
    }

    #[test]
    fn apply_settings_puts_the_colours_back_unscaled() {
        let mut o = enabled();
        let mut h = MockHost::typical();
        h.map_window_open = true;
        o.coords.hide_on_map = false;
        o.map_gate(&mut h);
        wake(&mut o, &mut h);
        o.render(&mut h);
        h.now_ms += POINTER_IDLE_MS + POINTER_FADE_MS / 2;
        o.render(&mut h);
        assert_eq!(o.idle.alpha, 128);
        // ApplySettings pushes the style, colours unscaled: the fade is
        // re-applied on the next frame rather than assumed still there
        o.apply_settings(&mut h);
        assert_eq!(o.idle.alpha, 255);
        let n = h.colors.len();
        o.render(&mut h);
        assert_eq!(h.colors.len(), n + 1);
        assert_eq!(o.idle.alpha, 128);
    }
}
