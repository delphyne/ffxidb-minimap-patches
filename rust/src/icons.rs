//! The minimap's point-of-interest glyphs: one small solid shape per kind
//! (crystal, book, waypoint, maw, exit arrows ...), drawn as triangle lists
//! through the same device path as the tracking plus. Pure geometry; the
//! host draws the triangles. The glyphs are the patch's own art, not the
//! client's icons.

use crate::marker::ColorVertex;
use crate::poi::Kind;

/// Fill colours (ARGB) per kind.
pub fn color(kind: Kind) -> u32 {
    match kind {
        Kind::HomePoint => 0xff4f_a3ff,
        Kind::Telepoint => 0xffa0_e8ff,
        Kind::SurvivalGuide => 0xffe6_b85c,
        Kind::Waypoint => 0xffb4_8cff,
        Kind::Beginner => 0xff8c_ff8c,
        Kind::ZoneChange => 0xfff0_f0f0,
        Kind::Maw | Kind::MawPast => 0xffff_8c3c,
        Kind::Up | Kind::Down => 0xfff0_f0f0,
        Kind::EschanPortal => 0xff5c_ffe6,
        Kind::EtherealIngress => 0xffff_e65c,
        Kind::Other => 0xffc0_c0c0,
    }
}

/// How much a point-of-interest icon grows with the map's zoom:
/// `(zoom / reference) ^ curve`, with the curves in hundredths: `grow`
/// above the reference (75 = the default 0.75: at twice the reference
/// zoom icons are 1.68× their size), `shrink` below it (35 = the default
/// 0.35: at half the reference 0.78×, at a quarter 0.62×, so they stay
/// visible on a zoomed-out map); 0 holds them constant. 1 when either
/// zoom is unusable.
pub fn zoom_factor(px_per_map_px: f32, reference: f32, grow: u32, shrink: u32) -> f32 {
    if !(px_per_map_px > 0.0 && reference > 0.0) || !px_per_map_px.is_finite() {
        return 1.0;
    }
    let ratio = px_per_map_px / reference;
    let curve = if ratio >= 1.0 { grow } else { shrink };
    let f = ratio.powf(curve as f32 / 100.0);
    if f.is_finite() && f > 0.0 {
        f
    } else {
        1.0
    }
}

/// `c` with its alpha scaled to `pct` percent.
pub fn with_opacity(c: u32, pct: u32) -> u32 {
    let a = (c >> 24) * pct.min(100) / 100;
    (a << 24) | (c & 0x00ff_ffff)
}

/// The diffuse colour for the client's art: neutral grey (the game's
/// doubling draw) at the opacity, dimmed and more translucent when locked.
pub fn art_diffuse(unlocked: bool, pct: u32) -> u32 {
    use crate::offsets::{ICON_ART_ALPHA, ICON_ART_RGB, ICON_LOCKED_ALPHA_PCT, ICON_LOCKED_RGB};
    let pct = pct.min(100);
    let (rgb, a) = if unlocked {
        (ICON_ART_RGB, ICON_ART_ALPHA * pct / 100)
    } else {
        (
            ICON_LOCKED_RGB,
            ICON_ART_ALPHA * pct * ICON_LOCKED_ALPHA_PCT / 10_000,
        )
    };
    (a << 24) | (rgb << 16) | (rgb << 8) | rgb
}

/// A locked entry (home point not yet registered, guide not yet read) keeps
/// its shape in a dimmed, translucent grey, as the client greys its icon.
pub fn locked_color(c: u32) -> u32 {
    let a = (c >> 24) / 2;
    let grey = |ch: u32| ((c >> ch) & 0xff) / 3 + 0x50;
    (a << 24) | (grey(16) << 16) | (grey(8) << 8) | grey(0)
}

fn v(x: f32, y: f32, color: u32) -> ColorVertex {
    ColorVertex { x, y, color }
}

/// A convex polygon as a fan from its first vertex.
fn fan(out: &mut Vec<ColorVertex>, pts: &[(f32, f32)], color: u32) {
    for i in 1..pts.len().saturating_sub(1) {
        out.push(v(pts[0].0, pts[0].1, color));
        out.push(v(pts[i].0, pts[i].1, color));
        out.push(v(pts[i + 1].0, pts[i + 1].1, color));
    }
}

/// A regular polygon of `n` sides, radius `r`, first vertex at angle
/// `start` (radians, clockwise on screen).
fn regular(c: (f32, f32), r: f32, n: usize, start: f32) -> Vec<(f32, f32)> {
    (0..n)
        .map(|i| {
            let a = start + i as f32 * std::f32::consts::TAU / n as f32;
            (c.0 + r * a.sin(), c.1 - r * a.cos())
        })
        .collect()
}

/// The glyph for `kind`, centred on `c`, fitting a square of half-side
/// `h`, as a triangle list.
pub fn glyph(kind: Kind, c: (f32, f32), h: f32, color: u32) -> Vec<ColorVertex> {
    let mut out = Vec::with_capacity(24);
    let (x, y) = c;
    match kind {
        // crystals: a tall diamond
        Kind::HomePoint | Kind::Telepoint => {
            fan(
                &mut out,
                &[(x, y - h), (x + h * 0.7, y), (x, y + h), (x - h * 0.7, y)],
                color,
            );
        }
        // a book: a wide rectangle with a notch for the spine
        Kind::SurvivalGuide => {
            let (w, t) = (h, h * 0.75);
            let s = h * 0.12;
            fan(
                &mut out,
                &[
                    (x - w, y - t),
                    (x - s, y - t),
                    (x - s, y + t),
                    (x - w, y + t),
                ],
                color,
            );
            fan(
                &mut out,
                &[
                    (x + s, y - t),
                    (x + w, y - t),
                    (x + w, y + t),
                    (x + s, y + t),
                ],
                color,
            );
        }
        // waypoints and portals: a hexagon
        Kind::Waypoint | Kind::EschanPortal => {
            fan(&mut out, &regular(c, h, 6, 0.0), color);
        }
        // a beginner's point and the ingress: a six-pointed star
        Kind::Beginner | Kind::EtherealIngress => {
            fan(&mut out, &regular(c, h, 3, 0.0), color);
            fan(&mut out, &regular(c, h, 3, std::f32::consts::PI), color);
        }
        // maws: a ring (octagon with a hole)
        Kind::Maw | Kind::MawPast => {
            let outer = regular(c, h, 8, 0.0);
            let inner = regular(c, h * 0.5, 8, 0.0);
            for i in 0..8 {
                let j = (i + 1) % 8;
                fan(&mut out, &[outer[i], outer[j], inner[j], inner[i]], color);
            }
        }
        // exits: a chevron / triangle pointing the way
        Kind::Up => fan(
            &mut out,
            &[(x, y - h), (x + h, y + h * 0.8), (x - h, y + h * 0.8)],
            color,
        ),
        Kind::Down => fan(
            &mut out,
            &[(x - h, y - h * 0.8), (x + h, y - h * 0.8), (x, y + h)],
            color,
        ),
        Kind::ZoneChange => {
            let s = h * 0.7;
            fan(
                &mut out,
                &[
                    (x - s, y - s),
                    (x + s, y - s),
                    (x + s, y + s),
                    (x - s, y + s),
                ],
                color,
            );
        }
        Kind::Other => {
            fan(&mut out, &regular(c, h * 0.8, 8, 0.0), color);
        }
    }
    out
}

/// The glyph with a dark outline `outline` wide behind it (the same shape,
/// grown), in the colour's alpha.
pub fn glyph_with_outline(
    kind: Kind,
    c: (f32, f32),
    h: f32,
    outline: f32,
    color: u32,
) -> Vec<ColorVertex> {
    let dark = color & 0xff00_0000;
    let mut out = glyph(kind, c, h + outline, dark);
    out.extend(glyph(kind, c, h, color));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bbox(v: &[ColorVertex]) -> (f32, f32, f32, f32) {
        v.iter().fold(
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    }

    fn all_kinds() -> Vec<Kind> {
        (0..=Kind::COUNT as u16).map(Kind::from_u16).collect()
    }

    #[test]
    fn every_kind_draws_whole_triangles_inside_its_box() {
        for k in all_kinds() {
            let g = glyph(k, (100.0, 100.0), 10.0, 0xffff_ffff);
            assert!(!g.is_empty(), "{k:?}");
            assert_eq!(g.len() % 3, 0, "{k:?}");
            let (x0, y0, x1, y1) = bbox(&g);
            assert!(
                x0 >= 89.99 && y0 >= 89.99 && x1 <= 110.01 && y1 <= 110.01,
                "{k:?}: {:?}",
                (x0, y0, x1, y1)
            );
            assert!(x1 - x0 >= 8.0 && y1 - y0 >= 8.0, "{k:?} is too small");
        }
    }

    #[test]
    fn outline_is_drawn_first_and_larger() {
        let g = glyph_with_outline(Kind::HomePoint, (0.0, 0.0), 10.0, 2.0, 0x80ff_0000);
        let n = glyph(Kind::HomePoint, (0.0, 0.0), 10.0, 0).len();
        assert_eq!(g.len(), 2 * n);
        assert!(g[..n].iter().all(|p| p.color == 0x8000_0000));
        assert!(g[n..].iter().all(|p| p.color == 0x80ff_0000));
        assert_eq!(bbox(&g[..n]).1, -12.0);
        assert_eq!(bbox(&g[n..]).1, -10.0);
    }

    #[test]
    fn zoom_factor_is_a_power_of_the_relative_zoom_with_a_curve_each_way() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(
            close(zoom_factor(2.0, 2.0, 75, 35), 1.0),
            "at the reference: as set"
        );
        assert!(close(zoom_factor(4.0, 2.0, 75, 35), 2f32.powf(0.75)));
        assert!(
            close(zoom_factor(1.0, 2.0, 75, 35), 0.5f32.powf(0.35)),
            "zoomed out: the shrink curve"
        );
        assert!(close(zoom_factor(0.5, 2.0, 75, 35), 0.25f32.powf(0.35)));
        assert!(close(zoom_factor(1.0, 2.0, 75, 75), 0.5f32.powf(0.75)));
        assert!(
            close(zoom_factor(4.0, 2.0, 100, 0), 2.0),
            "1 follows the map"
        );
        assert!(
            close(zoom_factor(4.0, 2.0, 0, 100), 1.0),
            "0 holds the size"
        );
        assert!(
            close(zoom_factor(1.0, 2.0, 100, 0), 1.0),
            "zoomed out, held"
        );
        assert!(close(zoom_factor(8.0, 2.0, 50, 35), 2.0));
        assert_eq!(zoom_factor(0.0, 2.0, 75, 35), 1.0);
        assert_eq!(zoom_factor(2.0, 0.0, 75, 35), 1.0);
        assert_eq!(zoom_factor(f32::NAN, 2.0, 75, 35), 1.0);
        assert_eq!(zoom_factor(f32::INFINITY, 2.0, 75, 35), 1.0);
    }

    #[test]
    fn opacity_scales_alpha_and_art_diffuse_is_neutral() {
        assert_eq!(with_opacity(0xff12_3456, 50), 0x7f12_3456);
        assert_eq!(with_opacity(0xff12_3456, 100), 0xff12_3456);
        assert_eq!(with_opacity(0x8012_3456, 0), 0x0012_3456);
        assert_eq!(
            art_diffuse(true, 100),
            0xff80_8080,
            "0x80 colour is neutral for MODULATE2X; alpha 0xff doubles a 0x80 texel to opaque"
        );
        assert_eq!(art_diffuse(true, 50), 0x7f80_8080);
        let l = art_diffuse(false, 100);
        assert_eq!(l & 0x00ff_ffff, 0x0048_4848);
        assert_eq!(l >> 24, 0xff * 60 / 100);
    }

    #[test]
    fn colours_are_opaque_and_locked_ones_dim() {
        for k in all_kinds() {
            assert_eq!(color(k) >> 24, 0xff, "{k:?}");
        }
        let l = locked_color(0xff4f_a3ff);
        assert_eq!(l >> 24, 0x7f);
        // every channel ends up mid-grey
        for ch in [0, 8, 16] {
            let c = (l >> ch) & 0xff;
            assert!((0x50..=0xa5).contains(&c), "{c:x}");
        }
    }
}
