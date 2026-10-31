//! FFXiMain's wide-scan tracking state: the target the player chose to track
//! from the wide-scan list, whose position the server keeps sending (packet
//! 0x0F5) and which the game's full-screen map marks with a large plus.
//!
//! The state lives inside the game-state block that a static pointer in
//! FFXiMain's `.data` points at. Both are found the way Windower's LuaCore
//! finds them for `wide_scan_get_tracking_info`: a byte signature on the
//! game's own "is tracking?" routine (`TRACK_SIG`), whose `mov eax,[imm32]`
//! names the pointer and whose `test dword [eax+disp32],0xffff` names the
//! offset of the tracked index. See docs/plugin-internals.md, "Wide scan".

use crate::mem::Mem;
use crate::offsets::widescan::*;
use crate::sig::Pattern;

/// Where the tracking struct is: `struct = [state_ptr] + offset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackAddrs {
    /// Address of the game-state pointer (the `mov eax,[imm32]` operand).
    pub state_ptr: u32,
    /// Offset of the tracking struct inside the game state.
    pub offset: u32,
}

/// The struct's contents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tracking {
    pub status: u32,
    pub x: f32,
    pub z: f32,
    pub y: f32,
    pub index: u16,
    pub level: u8,
}

impl Tracking {
    /// The game's own condition for drawing the marker (`FUN_0bdd94d0` in
    /// the 2026-10-22 image): an index, a level, and status 1.
    pub fn active(&self) -> bool {
        self.index != 0 && self.level != 0 && self.status == STATUS_TRACKING
    }

    /// The position in entity layout order (x, z, y), for the stock
    /// world -> map transform.
    pub fn world(&self) -> [f32; 3] {
        [self.x, self.z, self.y]
    }
}

/// Derive the addresses from the matched code bytes (`code` starts at the
/// match and holds at least `SIG_DISP + 4` bytes).
pub fn addrs_from_match(code: &[u8]) -> Option<TrackAddrs> {
    if code.len() < SIG_DISP + 4 {
        return None;
    }
    let dw = |at: usize| u32::from_le_bytes([code[at], code[at + 1], code[at + 2], code[at + 3]]);
    let state_ptr = dw(SIG_IMM);
    let disp = dw(SIG_DISP);
    // the index sits INDEX bytes into the struct; the struct must fit in the
    // block (an absurd displacement means the code is not what we think)
    if state_ptr < 0x1_0000 || !(INDEX..=0x100_0000).contains(&disp) {
        return None;
    }
    Some(TrackAddrs {
        state_ptr,
        offset: disp - INDEX,
    })
}

/// Find the signature in a copy of FFXiMain's image; None unless it matches
/// exactly once and decodes.
pub fn resolve(image: &[u8]) -> Option<TrackAddrs> {
    let pat = Pattern::parse(TRACK_SIG)?;
    let at = pat.find_unique(image)?;
    addrs_from_match(&image[at..])
}

/// Read the struct; None when the game state does not exist yet.
pub fn read_tracking(mem: &impl Mem, a: &TrackAddrs) -> Option<Tracking> {
    let state = mem.u32(a.state_ptr);
    if state == 0 {
        return None;
    }
    let t = state.wrapping_add(a.offset);
    Some(Tracking {
        status: mem.u32(t + STATUS),
        x: mem.f32(t + X),
        z: mem.f32(t + Z),
        y: mem.f32(t + Y),
        index: mem.u16(t + INDEX),
        level: mem.u8(t + LEVEL),
    })
}

/// Once-per-process resolution: `addrs` stays None after a failed scan.
#[derive(Clone, Copy, Debug, Default)]
pub struct WsState {
    pub checked: bool,
    pub addrs: Option<TrackAddrs>,
}

impl WsState {
    /// Resolve from `image` (FFXiMain's live bytes) the first time; later
    /// calls do nothing. `image` is only read when not yet checked, so the
    /// caller may pass an empty slice afterwards.
    pub fn init(&mut self, image: impl FnOnce() -> Vec<u8>) {
        if self.checked {
            return;
        }
        self.checked = true;
        self.addrs = resolve(&image());
    }

    pub fn tracking(&self, mem: &impl Mem) -> Option<Tracking> {
        read_tracking(mem, self.addrs.as_ref()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    /// The code bytes logged from the 2026-10-22 image at RVA 0xf94d0.
    const CODE: [u8; 48] = [
        0xa1, 0x98, 0xfd, 0x1b, 0x0c, 0x85, 0xc0, 0x74, 0x2a, 0xf7, 0x80, 0xa8, 0xae, 0x03, 0x00,
        0xff, 0xff, 0x00, 0x00, 0x76, 0x1e, 0x8a, 0x88, 0xaa, 0xae, 0x03, 0x00, 0xf7, 0xc1, 0xff,
        0x00, 0x00, 0x00, 0x76, 0x10, 0x8b, 0x88, 0x98, 0xae, 0x03, 0x00, 0x05, 0x98, 0xae, 0x03,
        0x00, 0x83, 0xf9,
    ];

    #[test]
    fn decodes_the_real_match() {
        let a = addrs_from_match(&CODE).unwrap();
        assert_eq!(a.state_ptr, 0x0c1b_fd98);
        assert_eq!(
            a.offset, 0x3ae98,
            "index at +0x3aea8, struct 0x10 before it"
        );
        assert_eq!(addrs_from_match(&CODE[..14]), None, "too short");
        let mut bad = CODE;
        bad[SIG_DISP..SIG_DISP + 4].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            addrs_from_match(&bad),
            None,
            "displacement before the struct start"
        );
    }

    #[test]
    fn resolves_in_an_image_once() {
        let mut img = vec![0x90u8; 0x4000];
        img[0x1000..0x1030].copy_from_slice(&CODE);
        let a = resolve(&img).unwrap();
        assert_eq!(a.offset, 0x3ae98);
        // a second copy makes it ambiguous
        img[0x3000..0x3030].copy_from_slice(&CODE);
        assert_eq!(resolve(&img), None);
        assert_eq!(resolve(&[]), None);
    }

    #[test]
    fn reads_the_struct_through_the_pointer() {
        let mut m = FakeMem::new();
        let state = m.alloc(0x40000);
        let ptr = m.alloc(4);
        let a = TrackAddrs {
            state_ptr: ptr,
            offset: 0x3ae98,
        };
        assert_eq!(read_tracking(&m, &a), None, "no game state yet");
        m.put_u32(ptr, state);
        let t = state + 0x3ae98;
        m.put_u32(t + STATUS, 1);
        m.put_f32(t + X, 12.5);
        m.put_f32(t + Z, -3.0);
        m.put_f32(t + Y, 100.25);
        m.put_u32(t + INDEX, 0x0045_0123); // index 0x123, level 0x45
        let tr = read_tracking(&m, &a).unwrap();
        assert_eq!(
            tr,
            Tracking {
                status: 1,
                x: 12.5,
                z: -3.0,
                y: 100.25,
                index: 0x123,
                level: 0x45,
            }
        );
        assert!(tr.active());
        assert_eq!(tr.world(), [12.5, -3.0, 100.25]);
        // not active: no index, no level, or another status
        m.put_u32(t + INDEX, 0x0045_0000);
        assert!(!read_tracking(&m, &a).unwrap().active());
        m.put_u32(t + INDEX, 0x0000_0123);
        assert!(!read_tracking(&m, &a).unwrap().active());
        m.put_u32(t + INDEX, 0x0045_0123);
        m.put_u32(t + STATUS, 0);
        assert!(!read_tracking(&m, &a).unwrap().active());
    }

    #[test]
    fn state_scans_once() {
        let mut st = WsState::default();
        let mut calls = 0;
        let mut img = vec![0u8; 0x100];
        img[0x10..0x40].copy_from_slice(&CODE);
        st.init(|| {
            calls += 1;
            img.clone()
        });
        assert!(st.checked);
        assert!(st.addrs.is_some());
        st.init(|| {
            calls += 1;
            Vec::new()
        });
        assert_eq!(calls, 1, "the image is read once");
        let mut none = WsState::default();
        none.init(Vec::new);
        assert!(none.checked && none.addrs.is_none());
        assert_eq!(none.tracking(&FakeMem::new()), None);
    }
}
