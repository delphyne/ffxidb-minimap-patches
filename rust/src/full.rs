//! The full-screen map: the stock minimap grown to a square on the
//! screen's height (or a fraction of it, the mask size), with a solid mask
//! and no frame, panned by dragging and zoomed with the wheel.
//! Everything the stock renderer draws (map, dots, labels, ranges) comes
//! along for free; the patch only rewrites the view fields every frame,
//! moves the view centre from the player, where RenderImpl has just put
//! it, to the pinned map point (the `pan` hook), and owns the mouse
//! while the mode is on (the `mouse` hook at MouseImpl's entry). Pure
//! geometry and input logic; the overlay applies it through the host.
//!
//! The quad is grown by raising its size *in minimap units* while the
//! pixels per unit stay the stock value: the stock renderer sizes every
//! dot, label and marker by the pixels per unit, so raising that instead
//! (a first version did) blows them up with the map.

/// The stock view fields the full map overwrites every frame while it is
/// on (and restores on exit): the frame quad's top-left and size in units,
/// the map quad's diameter in units, the pixels per unit, the texture
/// units per screen pixel (the zoom), the centre and the opacity byte.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub left: f32,
    pub top: f32,
    pub ppu: f32,
    pub u_per_screen_px: f32,
    pub center: (f32, f32),
    /// The map quad's width and height in units (`+0x24`, `+0x28`).
    pub diameter: f32,
    pub map_h: f32,
    pub frame: (f32, f32),
    /// The stock opacity byte (`+0x30`, alpha 0..255): the map and frame
    /// quads' diffuse alpha, what `//ffxidb opacity` sets.
    pub opacity: u8,
}

/// Screen px per map px.
pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 64.0;
/// Zoom factor per wheel notch and per `zoom+`/`zoom-` command.
pub const WHEEL_STEP: f32 = 1.15;
pub const CMD_STEP: f32 = 1.25;
/// The map image's size in map px (the stock `+0x14` is 1/512).
pub const MAP_PX: f32 = 512.0;

/// The opacity byte for a percentage, as the stock setter computes it:
/// `floor(percent * 2.55)` in doubles, so 100 gives 254 (2.55 is not
/// exact), the same byte `//ffxidb opacity 100` stores.
pub fn opacity_byte(percent: u32) -> u8 {
    (percent.min(100) as f64 * 2.55) as u8
}

/// The percentage an opacity byte stands for, the inverse of
/// `opacity_byte` (254 is 100, as the stock setter rounds).
pub fn opacity_percent(byte: u8) -> u32 {
    ((byte as f64 / 2.55).round() as u32).min(100)
}

/// How long the full map takes to fade between its still and moving
/// opacities, ms.
pub const FADE_MS: u32 = 500;
/// How long the player has to hold a position before counting as
/// stopped, ms: the client does not step the position on every rendered
/// frame, and the odd still frame mid-stride must not start a fade back.
pub const STOP_GRACE_MS: u32 = 150;
/// The least change in the player's map position (map px) that counts as
/// a move; the position is recomputed from the same floats while the
/// player stands, so anything beyond float noise is a step.
pub const MOVE_EPS_PX: f32 = 1e-4;

/// Is the player moving? Fed the player's map position every frame; a
/// change beyond `MOVE_EPS_PX` marks a move, and the player counts as
/// moving until `STOP_GRACE_MS` have passed without one. No position
/// (no player entity) reads as standing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    last_pos: Option<(f32, f32)>,
    /// When the position last changed (None: never, or reset).
    last_move_ms: Option<u32>,
    last_now: u32,
}

impl Motion {
    /// Forget the history: the next frame seeds the position and reads as
    /// standing.
    pub fn reset(&mut self) {
        *self = Motion::default();
    }

    /// Take this frame's position and clock; true while moving.
    pub fn tick(&mut self, now: u32, pos: Option<(f32, f32)>) -> bool {
        if let (Some(p), Some(q)) = (pos, self.last_pos) {
            if (p.0 - q.0).abs() > MOVE_EPS_PX || (p.1 - q.1).abs() > MOVE_EPS_PX {
                self.last_move_ms = Some(now);
            }
        }
        self.last_pos = pos;
        self.last_now = now;
        self.moving()
    }

    /// The last tick's answer.
    pub fn moving(&self) -> bool {
        match self.last_move_ms {
            Some(t) => self.last_now.wrapping_sub(t) < STOP_GRACE_MS,
            None => false,
        }
    }
}

/// The full map's opacity byte, eased between the still and the moving
/// values: linear, the whole span in `FADE_MS`, so a turn-around part way
/// comes back in proportionally less. The level is kept in byte units as
/// a float so slow frames and small spans still move. A change of either
/// value (a setting given while the map is open) snaps, like the stock
/// `opacity` command does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fade {
    /// The current level in byte units (None: snap to the target on the
    /// next tick, as when the map has just opened).
    level: Option<f32>,
    last_ms: Option<u32>,
    /// The (still, moving) bytes last ticked with.
    ends: (u8, u8),
}

impl Fade {
    /// Snap to the target on the next tick.
    pub fn reset(&mut self) {
        *self = Fade::default();
    }

    /// Step toward `moving` (true) or `still` (false) by the time since
    /// the last tick; the byte to write this frame.
    pub fn tick(&mut self, now: u32, moving: bool, still: u8, moving_byte: u8) -> u8 {
        let target = if moving { moving_byte } else { still } as f32;
        let span = (still as f32 - moving_byte as f32).abs();
        let dt = match self.last_ms {
            Some(t) => now.wrapping_sub(t).min(FADE_MS) as f32,
            None => 0.0,
        };
        self.last_ms = Some(now);
        if self.ends != (still, moving_byte) {
            self.ends = (still, moving_byte);
            self.level = None;
        }
        let level = match self.level {
            None => target,
            Some(l) => {
                let step = span * dt / FADE_MS as f32;
                if (target - l).abs() <= step {
                    target
                } else if target > l {
                    l + step
                } else {
                    l - step
                }
            }
        };
        self.level = Some(level);
        level.round().clamp(0.0, 255.0) as u8
    }
}

/// Mouse event kinds as MouseImpl receives them.
pub const MOUSE_MOVE: u32 = 0;
pub const MOUSE_DOWN: u32 = 1;
pub const MOUSE_UP: u32 = 2;
pub const MOUSE_WHEEL: u32 = 10;

/// The zoom that shows the whole map: the 512 px image on the screen's
/// smaller side.
pub fn fit_zoom(screen: (f32, f32)) -> f32 {
    (screen.0.min(screen.1) / MAP_PX).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The view for a screen at the stock pixels per unit: the map quad is a
/// centred square of `mask` times the screen's height (its diameter in
/// units grown to match; 1 = the full height, 0.5 = half of it), the
/// frame quad the same size and centred with it, the zoom and opacity as
/// given. The mask is the window the map is seen through; the zoom is
/// what is seen in it.
pub fn geometry(screen: (f32, f32), ppu: f32, zoom: f32, opacity: u8, mask: f32) -> Option<View> {
    if !(screen.0 > 0.0 && screen.1 > 0.0 && ppu > 0.0 && zoom > 0.0 && mask > 0.0) {
        return None;
    }
    let side = screen.1 * mask;
    let units = side / ppu;
    let center = (screen.0 * 0.5, screen.1 * 0.5);
    Some(View {
        left: center.0 - side * 0.5,
        top: center.1 - side * 0.5,
        ppu,
        u_per_screen_px: 1.0 / (MAP_PX * zoom),
        center,
        diameter: units,
        map_h: units,
        frame: (units, units),
        opacity,
    })
}

/// The least zoom at which the map image fills a frame of `side` screen
/// px, so no gap opens inside the frame.
pub fn min_zoom(side: f32) -> f32 {
    (side / MAP_PX).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// A stick after a radial dead zone of `dz` (fraction of full deflection):
/// zero inside it, rescaled so the zone's edge is zero and full deflection
/// stays 1 (the magnitude is capped at 1 either way).
pub fn stick(v: (f32, f32), dz: f32) -> (f32, f32) {
    let m = (v.0 * v.0 + v.1 * v.1).sqrt();
    // NaN falls out here too
    if m.partial_cmp(&dz) != Some(std::cmp::Ordering::Greater) || dz >= 1.0 {
        return (0.0, 0.0);
    }
    let k = ((m - dz) / (1.0 - dz)).min(1.0) / m;
    (v.0 * k, v.1 * k)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Full {
    pub on: bool,
    /// This session's zoom, screen px per map px.
    pub zoom: f32,
    /// The view centre, map px: pinned, so the player's dot moves across
    /// it (the stock renderer centres on the player every frame; the pan
    /// hook moves the centre here).
    pub center: (f32, f32),
    /// This frame's offset from the player to `center`, map px, as the
    /// pan hook computed it; the frame bind undoes it in screen px.
    pub pan: (f32, f32),
    pub dragging: bool,
    pub last_mouse: (f32, f32),
    /// The stock view and square flag, saved when the mode was entered.
    pub saved: Option<(View, bool)>,
    /// This frame's geometry (None until the screen size is known).
    pub view: Option<View>,
}

impl Full {
    /// Start the mode: remember the stock state, take the zoom (0 = fit),
    /// centre the view on the map image (so the whole map sits centred on
    /// screen at the fit zoom).
    pub fn enter(&mut self, stock: View, square: bool, screen: Option<(f32, f32)>, zoom: f32) {
        self.on = true;
        self.saved = Some((stock, square));
        self.dragging = false;
        self.zoom = if zoom > 0.0 {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            screen.map_or(2.0, fit_zoom)
        };
        self.view = None;
        self.pan = (0.0, 0.0);
        self.center_map();
    }

    /// Stop the mode; returns what to restore.
    pub fn exit(&mut self) -> Option<(View, bool)> {
        self.on = false;
        self.dragging = false;
        self.view = None;
        self.saved.take()
    }

    /// Put the map image's centre at the view centre.
    pub fn center_map(&mut self) {
        self.center = (MAP_PX * 0.5, MAP_PX * 0.5);
        self.constrain();
    }

    /// Put the player (at the given map position, when known) at the view
    /// centre, once: the view stays there as the player walks on.
    pub fn center_player(&mut self, player: Option<(f32, f32)>) {
        if let Some(p) = player {
            self.center = p;
            self.constrain();
        }
    }

    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(MIN_ZOOM, MAX_ZOOM);
        self.constrain();
    }

    /// The frame's side in screen px, once the geometry is known.
    pub fn frame_px(&self) -> Option<f32> {
        self.view.map(|v| v.frame.0 * v.ppu)
    }

    /// Keep the frame on the map image, as the game's own map does: the
    /// zoom no less than fills the frame, the centre no nearer an image
    /// edge than half the frame, so no gap opens inside it. Nothing until
    /// the geometry is known (the first frame applies it).
    pub fn constrain(&mut self) {
        let Some(side) = self.frame_px() else {
            return;
        };
        self.zoom = self.zoom.max(min_zoom(side));
        let half = (side / (2.0 * self.zoom)).min(MAP_PX * 0.5);
        self.center.0 = self.center.0.clamp(half, MAP_PX - half);
        self.center.1 = self.center.1.clamp(half, MAP_PX - half);
    }

    /// Zoom by `factor` keeping the map point under `at` (screen px) still.
    pub fn zoom_about(&mut self, factor: f32, at: (f32, f32)) {
        let old = self.zoom;
        self.set_zoom(old * factor);
        if let Some(v) = self.view {
            let k = 1.0 / old - 1.0 / self.zoom;
            self.center.0 += (at.0 - v.center.0) * k;
            self.center.1 += (at.1 - v.center.1) * k;
        }
        self.constrain();
    }

    /// A mouse event while the mode is on. Returns true when consumed: a
    /// left drag pans (the map follows the pointer, as far as the frame
    /// stays on the image), the wheel zooms about the pointer. `flag` set
    /// means another handler already took it.
    pub fn mouse(&mut self, kind: u32, delta: i32, flag: u32, pos: (f32, f32)) -> bool {
        if !self.on || flag != 0 {
            return false;
        }
        match kind {
            MOUSE_DOWN => {
                self.dragging = true;
                self.last_mouse = pos;
                true
            }
            MOUSE_MOVE => {
                if !self.dragging {
                    return false;
                }
                let z = self.zoom.max(MIN_ZOOM);
                self.center.0 -= (pos.0 - self.last_mouse.0) / z;
                self.center.1 -= (pos.1 - self.last_mouse.1) / z;
                self.last_mouse = pos;
                self.constrain();
                true
            }
            MOUSE_UP => {
                let was = self.dragging;
                self.dragging = false;
                was
            }
            MOUSE_WHEEL => {
                let notches = if delta.abs() >= 120 {
                    delta / 120
                } else {
                    delta.signum()
                };
                if notches != 0 {
                    self.zoom_about(WHEEL_STEP.powi(notches), pos);
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn stick_dead_zone_is_radial_and_rescaled() {
        assert_eq!(stick((0.0, 0.0), 0.25), (0.0, 0.0));
        assert_eq!(stick((0.2, 0.1), 0.25), (0.0, 0.0), "inside the zone");
        let (x, y) = stick((1.0, 0.0), 0.25);
        assert!(close(x, 1.0) && y == 0.0, "full deflection stays full");
        let (x, y) = stick((0.0, -0.625), 0.25);
        assert!(
            x == 0.0 && close(y, -0.5),
            "half way out of the zone is half"
        );
        let (x, y) = stick((1.0, 1.0), 0.25);
        assert!(
            close(x, 1.0 / 2f32.sqrt()) && close(y, x),
            "capped at unit magnitude"
        );
        assert_eq!(stick((f32::NAN, 0.0), 0.25), (0.0, 0.0));
        assert_eq!(stick((1.0, 0.0), 1.0), (0.0, 0.0), "a zone of all: nothing");
    }

    #[test]
    fn fit_shows_the_whole_map_on_the_smaller_side() {
        assert!(close(fit_zoom((3840.0, 2160.0)), 2160.0 / 512.0));
        assert!(close(fit_zoom((1024.0, 768.0)), 1.5));
        assert_eq!(fit_zoom((1.0, 1.0)), MIN_ZOOM);
    }

    #[test]
    fn geometry_is_a_square_on_the_height_at_the_stock_scale() {
        let v = geometry((3840.0, 2160.0), 2.5, 4.0, 0xcc, 1.0).unwrap();
        assert_eq!(v.ppu, 2.5, "the stock pixels per unit stay");
        assert!(
            close(v.diameter * v.ppu, 2160.0),
            "map quad is a square on the height"
        );
        assert_eq!(v.frame, (v.diameter, v.diameter));
        assert_eq!(v.map_h, v.diameter);
        assert_eq!(v.center, (1920.0, 1080.0));
        assert!(close(v.left, 1920.0 - 1080.0) && close(v.top, 0.0));
        assert!(close(v.u_per_screen_px, 1.0 / 2048.0));
        assert_eq!(v.opacity, 0xcc);
        // half the height, still centred, the zoom untouched
        let h = geometry((3840.0, 2160.0), 2.5, 4.0, 0xcc, 0.5).unwrap();
        assert!(close(h.diameter * h.ppu, 1080.0));
        assert_eq!(h.frame, (h.diameter, h.diameter));
        assert_eq!(h.center, v.center);
        assert!(close(h.left, 1920.0 - 540.0) && close(h.top, 540.0));
        assert_eq!(h.u_per_screen_px, v.u_per_screen_px);
        // above 1 it can cover a wide screen again
        let w = geometry((3840.0, 2160.0), 2.5, 4.0, 0xcc, 3840.0 / 2160.0).unwrap();
        assert!(close(w.diameter * w.ppu, 3840.0) && close(w.left, 0.0));
        assert_eq!(geometry((0.0, 100.0), 2.5, 4.0, 0xff, 1.0), None);
        assert_eq!(geometry((100.0, 100.0), 0.0, 4.0, 0xff, 1.0), None);
        assert_eq!(geometry((100.0, 100.0), 2.5, 4.0, 0xff, 0.0), None);
    }

    #[test]
    fn opacity_byte_matches_the_stock_setter() {
        assert_eq!(
            opacity_byte(100),
            254,
            "floor(254.999..), as the stock does"
        );
        assert_eq!(opacity_byte(50), 127);
        assert_eq!(opacity_byte(1), 2);
        assert_eq!(opacity_byte(0), 0);
        assert_eq!(opacity_byte(1000), 254, "clamped like the stock command");
    }

    fn full() -> Full {
        let mut f = Full::default();
        f.enter(View::default(), false, Some((1000.0, 500.0)), 0.0);
        f.view = geometry((1000.0, 500.0), 1.0, f.zoom, 0xff, 1.0);
        f
    }

    #[test]
    fn enter_takes_the_setting_or_fits_centres_the_map_and_exit_restores() {
        let stock = View {
            left: 10.0,
            top: 20.0,
            ppu: 1.0,
            u_per_screen_px: 1.0 / 1024.0,
            center: (134.0, 144.0),
            diameter: 220.0,
            map_h: 220.0,
            frame: (248.0, 248.0),
            opacity: 0xcc,
        };
        let mut f = Full {
            center: (1.0, 2.0),
            pan: (3.0, 4.0),
            ..Full::default()
        };
        f.enter(stock, true, Some((1000.0, 500.0)), 0.0);
        assert!(f.on);
        assert!(close(f.zoom, 500.0 / 512.0));
        assert_eq!(f.center, (256.0, 256.0), "view centre at the map's centre");
        assert_eq!(f.pan, (0.0, 0.0), "no frame yet");
        f.enter(stock, true, Some((1000.0, 500.0)), 3.0);
        assert!(close(f.zoom, 3.0));
        f.enter(stock, true, None, 0.0);
        assert!(close(f.zoom, 2.0), "no screen size yet: a sane default");
        f.enter(stock, true, None, 1000.0);
        assert!(close(f.zoom, MAX_ZOOM));
        f.center_player(Some((300.0, 180.0)));
        assert_eq!(f.center, (300.0, 180.0), "the player, once");
        f.center_player(None);
        assert_eq!(f.center, (300.0, 180.0), "unknown position: unchanged");
        f.center_map();
        assert_eq!(f.center, (256.0, 256.0));
        f.dragging = true;
        assert_eq!(f.exit(), Some((stock, true)));
        assert!(!f.on && !f.dragging);
        assert_eq!(f.exit(), None);
    }

    #[test]
    fn dragging_pans_against_the_zoom() {
        let mut f = full();
        f.set_zoom(2.0);
        assert!(
            !f.mouse(MOUSE_MOVE, 0, 0, (100.0, 100.0)),
            "a move without a drag is not ours"
        );
        assert!(f.mouse(MOUSE_DOWN, 0, 0, (100.0, 100.0)));
        assert!(f.mouse(MOUSE_MOVE, 0, 0, (140.0, 90.0)));
        // the map followed the pointer: 40 px right = 20 map px, so the
        // view centre moved 20 map px left
        assert!(close(f.center.0, 236.0) && close(f.center.1, 261.0));
        assert!(f.mouse(MOUSE_UP, 0, 0, (140.0, 90.0)));
        assert!(!f.mouse(MOUSE_UP, 0, 0, (140.0, 90.0)), "no drag to end");
        assert!(
            !f.mouse(MOUSE_DOWN, 0, 1, (0.0, 0.0)),
            "already handled elsewhere"
        );
        f.on = false;
        assert!(!f.mouse(MOUSE_DOWN, 0, 0, (0.0, 0.0)));
    }

    #[test]
    fn the_frame_stays_on_the_map_image() {
        // the frame is 500 px: at 2 px per map px it shows 250 map px, so
        // the centre can go no nearer an edge than 125
        let mut f = full();
        f.set_zoom(2.0);
        f.center_player(Some((10.0, 600.0)));
        assert_eq!(f.center, (125.0, 387.0));
        assert!(f.mouse(MOUSE_DOWN, 0, 0, (100.0, 100.0)));
        assert!(f.mouse(MOUSE_MOVE, 0, 0, (-900.0, 1100.0)));
        assert_eq!(f.center, (387.0, 125.0), "a drag stops at the edge");
        // zooming out stops where the image just fills the frame, and
        // pulls the centre in with it
        f.set_zoom(0.1);
        assert!(close(f.zoom, 500.0 / 512.0));
        assert_eq!(f.center, (256.0, 256.0), "the whole map: nothing to pan");
        assert!(close(min_zoom(1024.0), 2.0));
        assert_eq!(min_zoom(1.0), MIN_ZOOM);
        f.set_zoom(2.0);
        assert!(f.mouse(MOUSE_WHEEL, -120 * 20, 0, (0.0, 0.0)));
        assert!(close(f.zoom, 500.0 / 512.0), "the wheel too");
        assert_eq!(f.center, (256.0, 256.0));
        // without the geometry nothing is known yet: left alone
        f.view = None;
        f.set_zoom(0.3);
        f.center_player(Some((10.0, 600.0)));
        assert!(close(f.zoom, 0.3));
        assert_eq!(f.center, (10.0, 600.0));
    }

    #[test]
    fn the_wheel_zooms_about_the_pointer() {
        let mut f = full();
        f.set_zoom(2.0);
        // pointer 100 px right of the centre (500, 250)
        assert!(f.mouse(MOUSE_WHEEL, 120, 0, (600.0, 250.0)));
        assert!(close(f.zoom, 2.0 * WHEEL_STEP));
        // the map point under the pointer stays: the centre moves right by
        // 100 * (1/2 - 1/2.3) map px
        assert!(close(
            f.center.0,
            256.0 + 100.0 * (0.5 - 1.0 / (2.0 * WHEEL_STEP))
        ));
        assert!(close(f.center.1, 256.0));
        let z = f.zoom;
        assert!(f.mouse(MOUSE_WHEEL, -1, 0, (500.0, 250.0)));
        assert!(
            close(f.zoom, z / WHEEL_STEP),
            "a small delta counts as one notch"
        );
        assert!(f.mouse(MOUSE_WHEEL, 0, 0, (500.0, 250.0)));
        assert!(close(f.zoom, z / WHEEL_STEP), "zero delta: nothing");
        f.set_zoom(1000.0);
        assert!(close(f.zoom, MAX_ZOOM));
        assert!(!f.mouse(7, 0, 0, (0.0, 0.0)), "unknown kinds pass through");
    }

    #[test]
    fn opacity_percent_inverts_the_byte() {
        for pct in 0..=100 {
            assert_eq!(opacity_percent(opacity_byte(pct)), pct, "{pct}");
        }
        assert_eq!(opacity_percent(255), 100);
    }

    #[test]
    fn motion_counts_a_step_and_holds_through_the_grace() {
        let mut m = Motion::default();
        assert!(!m.tick(0, Some((10.0, 10.0))), "the first frame seeds");
        assert!(!m.tick(16, Some((10.0, 10.0))), "standing");
        assert!(m.tick(32, Some((10.05, 10.0))), "a step");
        assert!(m.tick(48, Some((10.05, 10.0))), "a still frame mid-stride");
        assert!(m.tick(32 + STOP_GRACE_MS - 1, Some((10.05, 10.0))));
        assert!(!m.tick(32 + STOP_GRACE_MS, Some((10.05, 10.0))), "stopped");
        assert!(
            !m.tick(1000, Some((10.05, 10.0 + MOVE_EPS_PX / 2.0))),
            "float noise is not a step"
        );
        assert!(!m.tick(1016, None), "no entity: standing");
        assert!(!m.tick(1032, Some((50.0, 50.0))), "reappearing seeds again");
        m.last_move_ms = Some(1032);
        m.reset();
        assert_eq!(m, Motion::default());
        // the clock wrapping around is just a dt
        assert!(!m.tick(u32::MAX - 10, Some((0.0, 0.0))));
        assert!(m.tick(u32::MAX - 5, Some((1.0, 0.0))));
        assert!(m.tick(5, Some((1.0, 0.0))), "16 ms later, still moving");
    }

    #[test]
    fn fade_snaps_first_then_eases_over_half_a_second() {
        let mut f = Fade::default();
        assert_eq!(
            f.tick(0, false, 254, 127),
            254,
            "snaps to the target at first"
        );
        assert_eq!(f.tick(16, false, 254, 127), 254);
        // moving: a 127-step span over FADE_MS
        let b = f.tick(16 + FADE_MS / 2, true, 254, 127);
        assert!(
            (b as i32 - 191).abs() <= 1,
            "half way after half the time: {b}"
        );
        assert_eq!(f.tick(16 + FADE_MS, true, 254, 127), 127, "arrived");
        assert_eq!(f.tick(16 + 2 * FADE_MS, true, 254, 127), 127, "and stays");
        // turning around part way comes back in proportion
        let t0 = 16 + 2 * FADE_MS;
        let b = f.tick(t0 + FADE_MS / 4, false, 254, 127);
        assert!((b as i32 - 159).abs() <= 1, "a quarter back: {b}");
        assert_eq!(f.tick(t0 + FADE_MS, false, 254, 127), 254);
        // a stalled frame counts as at most FADE_MS
        let mut g = Fade::default();
        g.tick(0, false, 254, 0);
        assert_eq!(g.tick(10_000, true, 254, 0), 0);
        // no span: nothing to fade
        let mut h = Fade::default();
        h.tick(0, false, 100, 100);
        assert_eq!(h.tick(1, true, 100, 100), 100);
        // either value changing (`full opacity` while open) snaps
        let mut k = Fade::default();
        k.tick(0, false, 254, 127);
        assert_eq!(k.tick(1, false, 127, 0), 127);
        assert_eq!(
            k.tick(2, false, 127, 50),
            127,
            "the other end: no visible change"
        );
        assert_eq!(
            k.tick(3, true, 127, 50),
            127,
            "and then a fade to it starts"
        );
        assert_eq!(k.tick(3 + FADE_MS, true, 127, 50), 50);
        k.reset();
        assert_eq!(k.tick(0, true, 254, 127), 127, "reset snaps again");
    }
}
