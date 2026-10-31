//! The game's gamepad state, read for the full-screen map's cancel button.
//!
//! FFXiMain keeps one input object (pointer in a global) whose button
//! fields are 64-bit masks of *logical* buttons: the raw pad buttons are
//! mapped through the user's `padsin` assignment into bit indexes fixed by
//! the client, so an index means the same function on every controller.
//! `+0x220` is the held mask for this poll, `+0x228` the presses (rising
//! edges, which menus consume), `+0x238` presses with auto-repeat. The
//! object is found through the client's per-button accessor functions,
//! which all open with the same `mov eax,[ptr]; mov eax,[eax+0x238]`
//! shape ([`crate::offsets::pad::ACCESSOR_SIG`]); every match must embed the
//! same pointer. Presses are derived here from the held mask, frame to
//! frame, so a press a menu already consumed is still seen.

use crate::mem::Mem;
use crate::offsets::pad::{ACCESSOR_SIG, HELD, MIN_MATCHES, SIG_PTR};
use crate::sig::Pattern;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadAddrs {
    /// The global holding the input object's address.
    pub state_ptr: u32,
}

/// Find the input object's pointer global in `image` (FFXiMain's live
/// bytes): every accessor match must agree on it.
pub fn resolve(image: &[u8]) -> Option<PadAddrs> {
    let pat = Pattern::parse(ACCESSOR_SIG)?;
    let hits = pat.find_all(image, 64);
    if hits.len() < MIN_MATCHES {
        return None;
    }
    let ptr_at =
        |at: usize| u32::from_le_bytes(image[at + SIG_PTR..at + SIG_PTR + 4].try_into().unwrap());
    let p = ptr_at(hits[0]);
    if p != 0 && hits.iter().all(|&h| ptr_at(h) == p) {
        Some(PadAddrs { state_ptr: p })
    } else {
        None
    }
}

/// The logical buttons held this poll, or None when there is no input
/// object yet.
pub fn read_held(mem: &impl Mem, a: &PadAddrs) -> Option<u64> {
    let obj = mem.u32(a.state_ptr);
    if obj == 0 {
        return None;
    }
    let lo = mem.u32(obj + HELD) as u64;
    let hi = mem.u32(obj + HELD + 4) as u64;
    Some(lo | (hi << 32))
}

#[derive(Debug, Default)]
pub struct PadState {
    pub checked: bool,
    pub addrs: Option<PadAddrs>,
}

impl PadState {
    /// Resolve from `image` the first time; later calls do nothing.
    pub fn init(&mut self, image: impl FnOnce() -> Vec<u8>) {
        if self.checked {
            return;
        }
        self.checked = true;
        self.addrs = resolve(&image());
    }

    pub fn held(&self, mem: &impl Mem) -> Option<u64> {
        read_held(mem, self.addrs.as_ref()?)
    }
}

/// The bit indexes set in `mask`, for messages.
pub fn bits(mask: u64) -> Vec<u32> {
    (0..64).filter(|b| mask & (1u64 << b) != 0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    /// One accessor's opening bytes from the 2026-10-30 image (`0be01dc4`),
    /// pointer `0c1c1d44`.
    const MATCH: [u8; 28] = [
        0xa1, 0x44, 0x1d, 0x1c, 0x0c, 0x8b, 0x80, 0x38, 0x02, 0x00, 0x00, 0xe9, 0x98, 0x00, 0x00,
        0x00, 0x8b, 0x0d, 0x44, 0x1d, 0x1c, 0x0c, 0x8b, 0x81, 0x28, 0x02, 0x00, 0x00,
    ];

    fn image(copies: usize, ptr_of: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut img = vec![0x90u8; 64];
        for i in 0..copies {
            let mut m = MATCH;
            m[1..5].copy_from_slice(&ptr_of(i).to_le_bytes());
            m[18..22].copy_from_slice(&ptr_of(i).to_le_bytes());
            img.extend_from_slice(&m);
            img.extend_from_slice(&[0xcc; 7]);
        }
        img
    }

    #[test]
    fn resolves_when_every_accessor_agrees() {
        assert_eq!(Pattern::parse(ACCESSOR_SIG).unwrap().len(), MATCH.len());
        let a = resolve(&image(MIN_MATCHES, |_| 0x0c1c_1d44)).unwrap();
        assert_eq!(a.state_ptr, 0x0c1c_1d44);
        assert_eq!(
            resolve(&image(MIN_MATCHES - 1, |_| 0x0c1c_1d44)),
            None,
            "too few"
        );
        assert_eq!(
            resolve(&image(MIN_MATCHES, |i| 0x0c1c_1d44 + (i == 3) as u32 * 4)),
            None,
            "disagreeing pointers"
        );
        assert_eq!(resolve(&[]), None);
    }

    #[test]
    fn reads_the_held_mask_through_the_pointer() {
        let mut mem = FakeMem::new();
        let obj = mem.alloc(0x260);
        let ptr = mem.alloc(4);
        let a = PadAddrs { state_ptr: ptr };
        assert_eq!(read_held(&mem, &a), None, "no object yet");
        mem.write(ptr, &obj.to_le_bytes());
        assert_eq!(read_held(&mem, &a), Some(0));
        mem.write(obj + HELD, &0x0000_0200u32.to_le_bytes());
        mem.write(obj + HELD + 4, &0x0000_0001u32.to_le_bytes());
        assert_eq!(read_held(&mem, &a), Some((1 << 32) | 0x200));
        assert_eq!(bits((1 << 32) | 0x200), vec![9, 32]);
        let mut st = PadState::default();
        st.init(|| image(MIN_MATCHES, |_| ptr));
        assert!(st.checked);
        assert_eq!(st.held(&mem), Some((1 << 32) | 0x200));
        let mut none = PadState::default();
        none.init(Vec::new);
        assert!(none.checked && none.addrs.is_none() && none.held(&mem).is_none());
    }
}
