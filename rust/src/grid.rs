//! Map pixels and grid cells. The numbers are the plugin's own map-space
//! coordinates (pixels on the 512 px zone image, `FUN_map_coords`); the
//! client's grid is 32 px cells whose origin is 16 px in from the image edge,
//! truncated toward zero (calibrated 2026-10-21 against Windower's
//! get_map_data sweep in Lower Jeuno):
//!
//! ```text
//! letter = 'A' + trunc((px - 16) / 32)      number = trunc((py - 16) / 32) + 1
//! ```

use crate::menu::MapView;
use crate::settings::MapRect;

pub const CELL: i32 = 32;
pub const ORIGIN: i32 = 16;
pub const MAP_SIZE: f32 = 512.0;

/// Column letter for a map x pixel, clamped to A..Z.
pub fn cell_letter(px: i32) -> u8 {
    let col = ((px - ORIGIN) / CELL).clamp(0, 25); // `/` truncates toward zero, like idiv
    b'A' + col as u8
}

/// Row number for a map y pixel (not clamped; the client does not either).
pub fn cell_number(py: i32) -> i32 {
    (py - ORIGIN) / CELL + 1
}

/// `(x, y) L-N`
pub fn format_coords(px: i32, py: i32) -> String {
    format!(
        "({}, {}) {}-{}",
        px,
        py,
        cell_letter(px) as char,
        cell_number(py)
    )
}

/// Map pixel of the top-left corner of grid cell (letter index, number).
pub fn cell_origin(letter: u8, number: u32) -> (f32, f32) {
    (
        (ORIGIN + CELL * letter as i32) as f32,
        (ORIGIN + CELL * (number as i32 - 1)) as f32,
    )
}

/// Map pixel under a screen point, through the calibrated image rect:
/// `trunc((mouse - left) * 512 / width)`. None when not calibrated.
pub fn map_px_from_screen(mouse: (f32, f32), rect: &MapRect) -> Option<(i32, i32)> {
    if !rect.is_calibrated() {
        return None;
    }
    let px = (mouse.0 - rect.x as f32) * MAP_SIZE / rect.w as f32;
    let py = (mouse.1 - rect.y as f32) * MAP_SIZE / rect.h as f32;
    Some((px as i32, py as i32)) // `as` truncates toward zero, like cvttss2si
}

/// Map pixel under a screen point through the game's live view. `ui_px` is
/// screen pixels per menu unit (the mouse is in screen pixels, the view in
/// menu units). None when the point is outside the 512 px image.
pub fn map_px_from_view(mouse: (f32, f32), view: &MapView, ui_px: f32) -> Option<(i32, i32)> {
    if !(ui_px > 0.0 && view.zoom > 0.0) {
        return None;
    }
    let (ox, oy) = view.visible_origin();
    let px = mouse.0 / ui_px / view.zoom + ox;
    let py = mouse.1 / ui_px / view.zoom + oy;
    if !(0.0..MAP_SIZE).contains(&px) || !(0.0..MAP_SIZE).contains(&py) {
        return None;
    }
    Some((px as i32, py as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The view logged on 2026-10-22 at rest, minimum zoom, after the opening
    /// scroll (UI 1536x864, screen 3840x2160 so 2.5 px per unit).
    fn rest_view() -> MapView {
        MapView {
            pan: (-239.0, -157.5),
            base: (-239.0, -256.0),
            zoom: 3.0,
            ui_size: (1536.0, 864.0),
        }
    }

    #[test]
    fn live_view_min_zoom_spans_the_width() {
        let v = rest_view();
        assert_eq!(v.visible_origin(), (0.0, 98.5));
        // left screen edge is image x 0; the right edge is just past 511
        assert_eq!(map_px_from_view((0.0, 0.0), &v, 2.5), Some((0, 98)));
        assert_eq!(map_px_from_view((3839.0, 0.0), &v, 2.5), Some((511, 98)));
        assert_eq!(map_px_from_view((3840.0, 0.0), &v, 2.5), None);
        // 288 image rows are visible: 98.5 .. 386.5
        assert_eq!(map_px_from_view((0.0, 2159.0), &v, 2.5), Some((0, 386)));
        // one grid cell is 32 * 3 * 2.5 = 240 screen px wide
        assert_eq!(
            map_px_from_view((240.0 * 2.0, 0.0), &v, 2.5),
            Some((64, 98))
        );
    }

    #[test]
    fn live_view_zoomed_and_panned() {
        let v = MapView {
            pan: (-89.0, -49.5),
            base: (-239.0, -256.0),
            zoom: 12.0,
            ui_size: (1536.0, 864.0),
        };
        assert_eq!(v.visible_origin(), (150.0, 206.5));
        // 128 x 72 image px visible; the far corner is inside the image
        assert_eq!(map_px_from_view((0.0, 0.0), &v, 2.5), Some((150, 206)));
        assert_eq!(
            map_px_from_view((3839.0, 2159.0), &v, 2.5),
            Some((277, 278))
        );
        // the top of the image scrolled off: pointer above row 0 is impossible
        // here, but a view panned to the top edge gives None above it
        let top = MapView {
            pan: (-239.0, -256.0),
            ..rest_view()
        };
        assert_eq!(map_px_from_view((0.0, -1.0), &top, 2.5), None);
        assert_eq!(map_px_from_view((0.0, 0.0), &top, 2.5), Some((0, 0)));
    }

    #[test]
    fn live_view_rejects_bad_factors() {
        let v = rest_view();
        assert_eq!(map_px_from_view((10.0, 10.0), &v, 0.0), None);
        let flat = MapView { zoom: 0.0, ..v };
        assert_eq!(map_px_from_view((10.0, 10.0), &flat, 2.5), None);
    }

    #[test]
    fn letters_follow_the_client_grid() {
        assert_eq!(cell_letter(16), b'A');
        assert_eq!(cell_letter(47), b'A');
        assert_eq!(cell_letter(48), b'B');
        assert_eq!(cell_letter(16 + 32 * 25), b'Z');
        assert_eq!(cell_letter(511), b'P');
        // outside the image: clamped
        assert_eq!(cell_letter(0), b'A');
        assert_eq!(cell_letter(-200), b'A');
        assert_eq!(cell_letter(5000), b'Z');
    }

    #[test]
    fn numbers_follow_the_client_grid() {
        assert_eq!(cell_number(16), 1);
        assert_eq!(cell_number(47), 1);
        assert_eq!(cell_number(48), 2);
        assert_eq!(cell_number(511), 16);
        // truncation toward zero, as the cave's idiv did
        assert_eq!(cell_number(15), 1);
        assert_eq!(cell_number(-20), 0);
    }

    #[test]
    fn formatting() {
        assert_eq!(format_coords(300, 180), "(300, 180) I-6");
        assert_eq!(format_coords(0, 0), "(0, 0) A-1");
        assert_eq!(format_coords(-5, -5), "(-5, -5) A-1");
    }

    #[test]
    fn cell_origin_is_the_inverse_of_the_grid() {
        for l in 0..26u8 {
            for n in 1..=16u32 {
                let (x, y) = cell_origin(l, n);
                assert_eq!(cell_letter(x as i32), b'A' + l);
                assert_eq!(cell_number(y as i32), n as i32);
                // one pixel before the corner belongs to the previous cell
                if l > 0 {
                    assert_eq!(cell_letter(x as i32 - 1), b'A' + l - 1);
                }
            }
        }
    }

    #[test]
    fn screen_to_map_through_the_rect() {
        let rect = MapRect {
            x: 100,
            y: 50,
            w: 1024,
            h: 1024,
        };
        assert_eq!(map_px_from_screen((100.0, 50.0), &rect), Some((0, 0)));
        assert_eq!(
            map_px_from_screen((1123.0, 1073.0), &rect),
            Some((511, 511))
        );
        assert_eq!(
            map_px_from_screen((101.0, 50.0), &rect),
            Some((0, 0)),
            "truncates"
        );
        assert_eq!(map_px_from_screen((102.0, 52.0), &rect), Some((1, 1)));
        assert_eq!(map_px_from_screen((90.0, 50.0), &rect), Some((-5, 0)));
        let uncal = MapRect {
            x: 1,
            y: 1,
            w: 0,
            h: 10,
        };
        assert_eq!(map_px_from_screen((0.0, 0.0), &uncal), None);
    }
}
