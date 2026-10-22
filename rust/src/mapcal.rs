//! `coords mapcal`: fit the screen rect of the 512 px map image from two
//! (pointer, map pixel) samples. Each sample is the pointer on a known map
//! pixel: the player's own marker, or the top-left corner of a named grid
//! cell. The second sample completes the fit:
//!
//! ```text
//! scale  = Δmouse / Δmap          (per axis, must be > 0)
//! left   = mouse1 - map1 * scale  (per axis)
//! size   = 512 * scale
//! ```
//!
//! Samples must be at least one cell (32 map px) apart on both axes.

use crate::grid::MAP_SIZE;
use crate::settings::MapRect;

pub const MIN_SEPARATION: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub mouse: (f32, f32),
    pub map: (f32, f32),
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// First sample stored; run `mapcal` again on a second point.
    FirstTaken,
    /// Both samples taken and fitted.
    Rect(MapRect),
    /// Samples too close or reversed on an axis; both discarded.
    TooClose,
}

#[derive(Default, Debug)]
pub struct Calibrator {
    pub pending: Option<Sample>,
}

impl Calibrator {
    pub fn reset(&mut self) {
        self.pending = None;
    }

    pub fn samples_taken(&self) -> u32 {
        self.pending.is_some() as u32
    }

    pub fn add(&mut self, s: Sample) -> Outcome {
        match self.pending.take() {
            None => {
                self.pending = Some(s);
                Outcome::FirstTaken
            }
            Some(first) => match fit(&first, &s) {
                Some(r) => Outcome::Rect(r),
                None => Outcome::TooClose,
            },
        }
    }
}

/// The rect for two samples, or None when they are too close or reversed.
pub fn fit(a: &Sample, b: &Sample) -> Option<MapRect> {
    let dmx = b.map.0 - a.map.0;
    let dmy = b.map.1 - a.map.1;
    // negated comparisons on purpose: a NaN must fail these tests too
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !(dmx.abs() >= MIN_SEPARATION) || !(dmy.abs() >= MIN_SEPARATION) {
        return None;
    }
    let sx = (b.mouse.0 - a.mouse.0) / dmx;
    let sy = (b.mouse.1 - a.mouse.1) / dmy;
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !(sx > 0.0) || !(sy > 0.0) {
        return None; // reversed per axis, or NaN
    }
    let left = a.mouse.0 - a.map.0 * sx;
    let top = a.mouse.1 - a.map.1 * sy;
    Some(MapRect {
        x: left.round_ties_even() as i32,
        y: top.round_ties_even() as i32,
        w: (MAP_SIZE * sx).round_ties_even() as i32,
        h: (MAP_SIZE * sy).round_ties_even() as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::cell_origin;

    /// A map image drawn at `rect`: where the pointer is for a map pixel.
    fn screen(rect: &MapRect, map: (f32, f32)) -> (f32, f32) {
        (
            rect.x as f32 + map.0 * rect.w as f32 / 512.0,
            rect.y as f32 + map.1 * rect.h as f32 / 512.0,
        )
    }

    #[test]
    fn two_cell_corners_recover_the_rect() {
        let rect = MapRect {
            x: 100,
            y: 50,
            w: 1024,
            h: 1024,
        };
        let m1 = cell_origin(1, 2); // B-2
        let m2 = cell_origin(14, 15); // O-15
        let mut c = Calibrator::default();
        assert_eq!(
            c.add(Sample {
                mouse: screen(&rect, m1),
                map: m1
            }),
            Outcome::FirstTaken
        );
        assert_eq!(c.samples_taken(), 1);
        assert_eq!(
            c.add(Sample {
                mouse: screen(&rect, m2),
                map: m2
            }),
            Outcome::Rect(rect)
        );
        assert_eq!(c.samples_taken(), 0);
    }

    #[test]
    fn non_square_and_offset_rects() {
        let rect = MapRect {
            x: -37,
            y: 212,
            w: 700,
            h: 900,
        };
        let m1 = (16.0, 48.0);
        let m2 = (400.0, 300.0);
        let r = fit(
            &Sample {
                mouse: screen(&rect, m1),
                map: m1,
            },
            &Sample {
                mouse: screen(&rect, m2),
                map: m2,
            },
        )
        .unwrap();
        assert_eq!(r, rect);
    }

    #[test]
    fn player_marker_then_cell() {
        let rect = MapRect {
            x: 300,
            y: 100,
            w: 512,
            h: 512,
        }; // 1:1
        let player = (203.0, 377.0);
        let cell = cell_origin(0, 1);
        let r = fit(
            &Sample {
                mouse: screen(&rect, player),
                map: player,
            },
            &Sample {
                mouse: screen(&rect, cell),
                map: cell,
            },
        );
        assert_eq!(r, Some(rect));
    }

    #[test]
    fn too_close_or_reversed_is_rejected_and_discards_both() {
        let rect = MapRect {
            x: 0,
            y: 0,
            w: 512,
            h: 512,
        };
        let mut c = Calibrator::default();
        let a = (16.0, 16.0);
        let b = (47.0, 300.0); // 31 px apart on x
        c.add(Sample {
            mouse: screen(&rect, a),
            map: a,
        });
        assert_eq!(
            c.add(Sample {
                mouse: screen(&rect, b),
                map: b
            }),
            Outcome::TooClose
        );
        assert_eq!(c.pending, None, "both samples dropped");
        // reversed: the pointer moved left while the map pixel moved right
        let a = Sample {
            mouse: (500.0, 100.0),
            map: (16.0, 16.0),
        };
        let b = Sample {
            mouse: (100.0, 500.0),
            map: (400.0, 400.0),
        };
        assert_eq!(fit(&a, &b), None);
        // identical samples
        assert_eq!(fit(&a, &a), None);
    }

    #[test]
    fn reset_clears_the_first_sample() {
        let mut c = Calibrator::default();
        c.add(Sample {
            mouse: (0.0, 0.0),
            map: (16.0, 16.0),
        });
        c.reset();
        assert_eq!(c.samples_taken(), 0);
        assert_eq!(
            c.add(Sample {
                mouse: (0.0, 0.0),
                map: (16.0, 16.0)
            }),
            Outcome::FirstTaken
        );
    }
}
