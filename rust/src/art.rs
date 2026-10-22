//! Square-mode artwork, embedded by build.rs from `FFXIDB_ART_DIR`.
//! `HAVE_ART` is false when the DLL was built without it.

pub use crate::offsets::ROUND_INSETS;

include!(concat!(env!("OUT_DIR"), "/art.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn insets_are_fractions() {
        for v in SQUARE_INSETS.iter().chain(ROUND_INSETS.iter()) {
            assert!(
                *v >= 0.0 && *v < 0.5,
                "inset {v} is not a fraction of the quad"
            );
        }
        // top+bottom >= top, left+right >= left
        assert!(SQUARE_INSETS[1] >= SQUARE_INSETS[0]);
        assert!(SQUARE_INSETS[3] >= SQUARE_INSETS[2]);
    }

    #[test]
    fn art_is_png_when_present() {
        if HAVE_ART {
            assert_eq!(&FRAME_PNG[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&MASK_PNG[..8], b"\x89PNG\r\n\x1a\n");
        } else {
            assert!(FRAME_PNG.is_empty() && MASK_PNG.is_empty());
        }
    }
}
