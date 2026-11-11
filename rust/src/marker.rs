//! The wide-scan tracking marker on the minimap: where the tracked target
//! lands on screen (the stock dot placement's formula), how it is pinned to
//! the frame edge when it is out of view, and the triangles that draw the
//! plus. Pure geometry; the host draws the triangles. The pin limit is the
//! middle of the frame's line: the solid outer edge of the frame art (the
//! frame quad inset by the art's margins, see `layout`) less half the line's
//! thickness; it lies a few px outside the dot clip radius below. The
//! overlay computes it.
//!
//! Stock placement (`1006e140`): a map pixel `m` goes to
//! `centre + (m * u_per_map_px - player_uv) / u_per_screen_px`, where
//! `player_uv` is the player's map position in texture units (RenderImpl
//! stores it at `this+0xa8`) — so the player sits at the centre and the
//! scale is `u_per_map_px / u_per_screen_px` screen px per map px. The dots
//! are clipped at `radius_px = diameter * ppu / 2` from the centre, by
//! Euclidean distance (round frame) or Chebyshev distance (square frame).

/// One screen-space vertex of a solid-colour triangle (ARGB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorVertex {
    pub x: f32,
    pub y: f32,
    pub color: u32,
}

/// The minimap's view as RenderImpl left it this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minimap {
    pub center: (f32, f32),
    pub u_per_map_px: f32,
    pub u_per_screen_px: f32,
    pub player_uv: (f32, f32),
    /// The dot clip radius, screen px.
    pub radius_px: f32,
}

impl Minimap {
    /// Screen position of a map pixel; None before the map has a scale.
    pub fn to_screen(&self, map: (f32, f32)) -> Option<(f32, f32)> {
        if self.u_per_screen_px.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
            || !self.u_per_map_px.is_finite()
        {
            return None;
        }
        let x =
            (map.0 * self.u_per_map_px - self.player_uv.0) / self.u_per_screen_px + self.center.0;
        let y =
            (map.1 * self.u_per_map_px - self.player_uv.1) / self.u_per_screen_px + self.center.1;
        if x.is_finite() && y.is_finite() {
            Some((x, y))
        } else {
            None
        }
    }
}

impl Minimap {
    /// The map pixel under a screen position (the inverse of `to_screen`).
    pub fn to_map(&self, screen: (f32, f32)) -> Option<(f32, f32)> {
        // NaN guards: a NaN scale must fail these too, so no plain `<=`
        if self.u_per_map_px.is_nan()
            || self.u_per_map_px <= 0.0
            || !self.u_per_screen_px.is_finite()
        {
            return None;
        }
        let x = ((screen.0 - self.center.0) * self.u_per_screen_px + self.player_uv.0)
            / self.u_per_map_px;
        let y = ((screen.1 - self.center.1) * self.u_per_screen_px + self.player_uv.1)
            / self.u_per_map_px;
        if x.is_finite() && y.is_finite() {
            Some((x, y))
        } else {
            None
        }
    }
}

/// Keep `p` within `limit` of `center`: unchanged when it already is, else
/// moved along its direction onto the boundary (a circle, or a square when
/// `square`). Returns the position and whether it was pinned.
pub fn pin(center: (f32, f32), p: (f32, f32), limit: f32, square: bool) -> ((f32, f32), bool) {
    let (dx, dy) = (p.0 - center.0, p.1 - center.1);
    let dist = if square {
        dx.abs().max(dy.abs())
    } else {
        (dx * dx + dy * dy).sqrt()
    };
    if !dist.is_finite() {
        return (center, true);
    }
    if dist <= limit {
        return (p, false);
    }
    if limit <= 0.0 || dist == 0.0 {
        return (center, true);
    }
    let k = limit / dist;
    ((center.0 + dx * k, center.1 + dy * k), true)
}

/// Two triangles covering the rectangle `[x0, x1) x [y0, y1)`.
fn rect(out: &mut Vec<ColorVertex>, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
    let v = |x, y| ColorVertex { x, y, color };
    out.extend_from_slice(&[
        v(x0, y0),
        v(x1, y0),
        v(x0, y1),
        v(x1, y0),
        v(x1, y1),
        v(x0, y1),
    ]);
}

/// A plus centred on `c` with arms of `half` and bars `thick` wide, as a
/// triangle list (three rectangles, so no pixel is covered twice and a
/// translucent colour stays even).
pub fn plus(c: (f32, f32), half: f32, thick: f32, color: u32) -> Vec<ColorVertex> {
    let mut out = Vec::with_capacity(18);
    let t = thick * 0.5;
    rect(&mut out, c.0 - half, c.1 - t, c.0 + half, c.1 + t, color); // horizontal bar
    rect(&mut out, c.0 - t, c.1 - half, c.0 + t, c.1 - t, color); // upper arm
    rect(&mut out, c.0 - t, c.1 + t, c.0 + t, c.1 + half, color); // lower arm
    out
}

/// The plus with a dark outline `outline` wide behind it (drawn first). The
/// outline takes the colour's alpha so a translucent marker stays
/// translucent.
pub fn plus_with_outline(
    c: (f32, f32),
    half: f32,
    thick: f32,
    outline: f32,
    color: u32,
) -> Vec<ColorVertex> {
    let dark = color & 0xff00_0000;
    let mut out = plus(c, half + outline, thick + 2.0 * outline, dark);
    out.extend(plus(c, half, thick, color));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    /// A 512 px map at 1/512 texture units per px, zoomed so 1 map px is
    /// 2 screen px, player at map (300, 180), minimap centred at (500, 400).
    fn view() -> Minimap {
        Minimap {
            center: (500.0, 400.0),
            u_per_map_px: 1.0 / 512.0,
            u_per_screen_px: 1.0 / 1024.0,
            player_uv: (300.0 / 512.0, 180.0 / 512.0),
            radius_px: 100.0,
        }
    }

    #[test]
    fn player_is_at_the_centre_and_scale_follows_the_ratio() {
        let v = view();
        assert!(close(v.to_screen((300.0, 180.0)).unwrap(), (500.0, 400.0)));
        assert!(close(v.to_screen((310.0, 175.0)).unwrap(), (520.0, 390.0)));
        let unset = Minimap {
            u_per_screen_px: 0.0,
            ..v
        };
        assert_eq!(unset.to_screen((300.0, 180.0)), None);
        assert!(close(v.to_map((520.0, 390.0)).unwrap(), (310.0, 175.0)));
        assert!(close(v.to_map((500.0, 400.0)).unwrap(), (300.0, 180.0)));
        let flat = Minimap {
            u_per_map_px: 0.0,
            ..v
        };
        assert_eq!(flat.to_map((500.0, 400.0)), None);
    }

    #[test]
    fn pin_leaves_near_targets_and_clamps_far_ones() {
        let c = (100.0, 100.0);
        assert_eq!(pin(c, (130.0, 140.0), 50.0, false), ((130.0, 140.0), false));
        // 3-4-5 triangle: distance 100 -> scaled to 50
        let (p, pinned) = pin(c, (160.0, 180.0), 50.0, false);
        assert!(pinned);
        assert!(close(p, (130.0, 140.0)));
        // straight up
        let (p, pinned) = pin(c, (100.0, -500.0), 50.0, false);
        assert!(pinned && close(p, (100.0, 50.0)));
        // square frame: Chebyshev, so a diagonal target reaches the corner
        let (p, pinned) = pin(c, (300.0, 300.0), 50.0, true);
        assert!(pinned && close(p, (150.0, 150.0)));
        let (p, pinned) = pin(c, (300.0, 110.0), 50.0, true);
        assert!(pinned && close(p, (150.0, 102.5)));
        // inside the square but outside the circle: only the round frame pins
        assert!(!pin(c, (145.0, 145.0), 50.0, true).1);
        assert!(pin(c, (145.0, 145.0), 50.0, false).1);
        // degenerate limits
        assert_eq!(pin(c, (160.0, 180.0), 0.0, false), (c, true));
        assert_eq!(pin(c, (f32::NAN, 0.0), 50.0, false), (c, true));
        assert_eq!(
            pin(c, c, 0.0, false),
            (c, false),
            "at the centre: nothing to pin"
        );
    }

    fn bbox(v: &[ColorVertex]) -> (f32, f32, f32, f32) {
        v.iter().fold(
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    }

    #[test]
    fn plus_covers_the_arms_without_overlap() {
        let v = plus((100.0, 100.0), 10.0, 2.0, 0xffff_0000);
        assert_eq!(v.len(), 18);
        assert_eq!(bbox(&v), (90.0, 90.0, 110.0, 110.0));
        assert!(v.iter().all(|p| p.color == 0xffff_0000));
        // the three rectangles are the bar and the two half arms
        let rects: Vec<_> = v.chunks(6).map(bbox).collect();
        assert_eq!(rects[0], (90.0, 99.0, 110.0, 101.0));
        assert_eq!(rects[1], (99.0, 90.0, 101.0, 99.0));
        assert_eq!(rects[2], (99.0, 101.0, 101.0, 110.0));
    }

    #[test]
    fn outline_is_drawn_first_in_the_colours_alpha() {
        let v = plus_with_outline((100.0, 100.0), 10.0, 2.0, 1.0, 0x80ff_0000);
        assert_eq!(v.len(), 36);
        assert_eq!(bbox(&v[..18]), (89.0, 89.0, 111.0, 111.0));
        assert!(v[..18].iter().all(|p| p.color == 0x8000_0000));
        assert_eq!(bbox(&v[18..]), (90.0, 90.0, 110.0, 110.0));
        assert!(v[18..].iter().all(|p| p.color == 0x80ff_0000));
    }
}
