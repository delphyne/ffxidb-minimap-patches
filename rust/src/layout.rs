//! Where the overlay box goes. All inputs are what the plugin and Hook.dll
//! give us; the output is the location Hook.dll's `SetLocation` expects.
//!
//! Units matter here and were the cause of two in-game fixes:
//!
//! * The frame quad (`this+0..`, `ppu`, frame size) and the pointer are
//!   **back-buffer pixels**.
//! * Hook.dll places and sizes text elements in **UI units** and multiplies
//!   by Windower's UI scale (`this+0xc4`, 2.5 on a `uiscale 2.5` profile)
//!   when it builds the vertices. A location of 3481 px fed in raw landed at
//!   8703, off a 3840-wide back buffer. So box sizes from `GetExtents` are
//!   scaled *up* into pixels for the layout and the final location is divided
//!   back *down*. `X`/`Y` offsets are UI units too (like `FontSize`), so they
//!   feel the same at any uiscale.
//! * The frame art has transparent margins and a faint glow; the visible
//!   frame line is the quad inset by the fractions in [`Insets`] (measured
//!   from the art). The box is anchored to that visible line.
//!
//! Sign conventions (Y with VAlign, X with HAlign):
//!
//! ```text
//! bottom  box bottom = frame bottom - Y   (Y > 0 moves it up, into the frame)
//! top     box top    = frame top    + Y   (Y > 0 moves it down, into the frame)
//! center  box centre = frame centre + Y
//! left    box left   = frame left  + X    (X > 0 moves it right, into the frame)
//! right   box right  = frame right - X
//! center  box centre = frame centre + X
//! ```

use crate::settings::{HAlign, VAlign};

/// The minimap frame quad as RenderImpl draws it: top-left in screen px,
/// pixels-per-unit and the frame size in units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f32,
    pub top: f32,
    pub ppu: f32,
    pub w_units: f32,
    pub h_units: f32,
}

impl Frame {
    pub fn width_px(&self) -> f32 {
        self.ppu * self.w_units
    }
    pub fn height_px(&self) -> f32 {
        self.ppu * self.h_units
    }
}

/// Visible-frame margins as fractions of the quad: top, top+bottom, left,
/// left+right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub top_bottom: f32,
    pub left: f32,
    pub left_right: f32,
}

impl Insets {
    pub const fn from_array(a: [f32; 4]) -> Insets {
        Insets {
            top: a[0],
            top_bottom: a[1],
            left: a[2],
            left_right: a[3],
        }
    }
}

/// The UI scale as used: an unset (<= 0) value, before any map has loaded,
/// means 1:1.
pub fn effective_scale(raw: f32) -> f32 {
    if raw > 0.0 {
        raw
    } else {
        1.0
    }
}

/// Box location (UI units) anchored to the visible frame.
///
/// `box_w`/`box_h` are the element's background-box extents in UI units (as
/// `GetExtents` reports them); `x_off`/`y_off` are the `X`/`Y` settings.
pub fn frame_position(
    frame: &Frame,
    insets: &Insets,
    ui_scale: f32,
    box_w: f32,
    box_h: f32,
    halign: HAlign,
    x_off: i32,
    valign: VAlign,
    y_off: i32,
) -> (f32, f32) {
    let s = effective_scale(ui_scale);
    let ew = box_w * s;
    let eh = box_h * s;

    let hq = frame.height_px();
    let top = frame.top + hq * insets.top;
    let hv = hq - hq * insets.top_bottom;
    let yo = y_off as f32 * s;
    let py = match valign {
        VAlign::Bottom => top + hv - eh - yo,
        VAlign::Center => top + (hv - eh) * 0.5 + yo,
        VAlign::Top => top + yo,
    };

    let wq = frame.width_px();
    let left = frame.left + wq * insets.left;
    let wv = wq - wq * insets.left_right;
    let xo = x_off as f32 * s;
    let px = match halign {
        HAlign::Center => left + (wv - ew) * 0.5 + xo,
        HAlign::Right => left + wv - ew - xo,
        HAlign::Left => left + xo,
    };

    (px / s, py / s)
}

/// Box location (UI units) centred under the pointer with its top `gap_px`
/// below the hotspot, snapped to whole pixels the way the stock hover label
/// is (`cvtss2si`, round half to even).
pub fn pointer_position(mouse: (f32, f32), ui_scale: f32, box_w: f32, gap_px: f32) -> (f32, f32) {
    let s = effective_scale(ui_scale);
    let ew = box_w * s;
    let px = (mouse.0 - ew * 0.5 + 0.5).round_ties_even();
    let py = (mouse.1 + gap_px).round_ties_even();
    (px / s, py / s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offsets::ROUND_INSETS;

    const ROUND: Insets = Insets::from_array(ROUND_INSETS);

    fn frame() -> Frame {
        // a 248-unit frame at 1 px/unit, top-left (100, 200)
        Frame {
            left: 100.0,
            top: 200.0,
            ppu: 1.0,
            w_units: 248.0,
            h_units: 248.0,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn visible_frame_is_the_quad_inset_by_the_art_margins() {
        // ring art: solid line rows 19..228 of 248 -> visible top = top + 19,
        // visible height = 210
        let (px, py) = frame_position(
            &frame(),
            &ROUND,
            1.0,
            60.0,
            20.0,
            HAlign::Center,
            0,
            VAlign::Bottom,
            0,
        );
        assert!(close(py, 200.0 + 19.0 + 210.0 - 20.0), "py = {py}");
        assert!(close(px, 100.0 + 19.0 + (210.0 - 60.0) / 2.0), "px = {px}");
    }

    #[test]
    fn alignment_sign_conventions() {
        let f = frame();
        let (vt, vh) = (219.0, 210.0); // visible top, height
        let (hl, hw) = (119.0, 210.0); // visible left, width
        let (ew, eh) = (60.0, 20.0);
        let p = |ha, x, va, y| frame_position(&f, &ROUND, 1.0, ew, eh, ha, x, va, y);
        // bottom: Y>0 moves up
        assert!(close(
            p(HAlign::Center, 0, VAlign::Bottom, 5).1,
            vt + vh - eh - 5.0
        ));
        // top: Y>0 moves down
        assert!(close(p(HAlign::Center, 0, VAlign::Top, 5).1, vt + 5.0));
        // center: Y>0 moves down
        assert!(close(
            p(HAlign::Center, 0, VAlign::Center, 5).1,
            vt + (vh - eh) / 2.0 + 5.0
        ));
        // left: X>0 moves right
        assert!(close(p(HAlign::Left, 7, VAlign::Bottom, 0).0, hl + 7.0));
        // right: X>0 moves left
        assert!(close(
            p(HAlign::Right, 7, VAlign::Bottom, 0).0,
            hl + hw - ew - 7.0
        ));
        // center: X>0 moves right
        assert!(close(
            p(HAlign::Center, 7, VAlign::Bottom, 0).0,
            hl + (hw - ew) / 2.0 + 7.0
        ));
        // negative offsets go the other way
        assert!(close(
            p(HAlign::Center, 0, VAlign::Bottom, -40).1,
            vt + vh - eh + 40.0
        ));
    }

    #[test]
    fn uiscale_regression_location_is_in_ui_units() {
        // The in-game failure: uiscale 2.5, the frame drawn at ~3481 px; a raw
        // pixel location was multiplied by 2.5 again by Hook.dll and landed at
        // 8703 on a 3840-wide buffer. The returned location, scaled back up by
        // Hook.dll, must land inside the frame quad.
        let f = Frame {
            left: 3400.0,
            top: 1500.0,
            ppu: 2.5,
            w_units: 248.0,
            h_units: 248.0,
        };
        let s = 2.5;
        let (box_w, box_h) = (60.0, 20.0); // UI units, as GetExtents reports them
        for ha in [HAlign::Center, HAlign::Left, HAlign::Right] {
            for va in [VAlign::Bottom, VAlign::Top, VAlign::Center] {
                let (px, py) = frame_position(&f, &ROUND, s, box_w, box_h, ha, 0, va, 0);
                let (sx, sy) = (px * s, py * s);
                assert!(
                    sx >= f.left && sx + box_w * s <= f.left + f.width_px() + 1e-3,
                    "{ha:?} x {sx}"
                );
                assert!(
                    sy >= f.top && sy + box_h * s <= f.top + f.height_px() + 1e-3,
                    "{va:?} y {sy}"
                );
            }
        }
    }

    #[test]
    fn uiscale_is_exactly_a_change_of_units() {
        // Laying out at scale s with UI-unit sizes/offsets must equal laying
        // out at scale 1 with everything pre-multiplied by s, divided by s.
        let f = Frame {
            left: 1000.0,
            top: 700.0,
            ppu: 2.5,
            w_units: 248.0,
            h_units: 248.0,
        };
        let s = 2.5;
        for ha in [HAlign::Center, HAlign::Left, HAlign::Right] {
            for va in [VAlign::Bottom, VAlign::Top, VAlign::Center] {
                let a = frame_position(&f, &ROUND, s, 60.0, 20.0, ha, 8, va, -6);
                let b = frame_position(&f, &ROUND, 1.0, 60.0 * s, 20.0 * s, ha, 20, va, -15);
                assert!(close(a.0 * s, b.0), "{ha:?}: {} vs {}", a.0 * s, b.0);
                assert!(close(a.1 * s, b.1), "{va:?}: {} vs {}", a.1 * s, b.1);
            }
        }
    }

    #[test]
    fn unset_scale_means_one() {
        assert_eq!(effective_scale(0.0), 1.0);
        assert_eq!(effective_scale(-1.0), 1.0);
        assert_eq!(effective_scale(2.5), 2.5);
        let a = frame_position(
            &frame(),
            &ROUND,
            0.0,
            60.0,
            20.0,
            HAlign::Center,
            0,
            VAlign::Bottom,
            0,
        );
        let b = frame_position(
            &frame(),
            &ROUND,
            1.0,
            60.0,
            20.0,
            HAlign::Center,
            0,
            VAlign::Bottom,
            0,
        );
        assert_eq!(a, b);
    }

    #[test]
    fn pointer_mode_centres_under_the_hotspot_on_whole_pixels() {
        let (px, py) = pointer_position((500.3, 300.7), 1.0, 60.0, 20.0);
        assert_eq!(px, 471.0); // round(500.3 - 30 + 0.5) = round(470.8)
        assert_eq!(py, 321.0); // round(320.7)
                               // at uiscale 2.5 the same pixels come back in UI units
        let (px2, py2) = pointer_position((500.3, 300.7), 2.5, 24.0, 20.0);
        assert!(close(px2 * 2.5, 471.0));
        assert!(close(py2 * 2.5, 321.0));
        // ties round to even, as cvtss2si does by default
        assert_eq!(pointer_position((30.0, 0.5), 1.0, 0.0, 0.0), (30.0, 0.0));
        assert_eq!(pointer_position((30.0, 1.5), 1.0, 0.0, 0.0), (30.0, 2.0));
    }
}
