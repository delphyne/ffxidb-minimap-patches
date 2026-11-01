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
use crate::offsets::pad::{
    ACCESSOR_SIG, HELD, MIN_MATCHES, SIG_PTR, STICKS, XINPUT_GET_STATE_NAME, XINPUT_LOADER_SIG,
    XINPUT_SIG_NAME, XINPUT_SIG_SLOT,
};
use crate::sig::Pattern;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadAddrs {
    /// The global holding the input object's address.
    pub state_ptr: u32,
}

/// The table slot the game calls its XInput wrapper's `XInputGetState_`
/// through: the loader match whose pushed name is that export. None unless
/// exactly one match names it.
pub fn resolve_xinput_slot(image: &[u8], base: u32) -> Option<u32> {
    let pat = Pattern::parse(XINPUT_LOADER_SIG)?;
    let dword = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().unwrap());
    let mut found = None;
    for h in pat.find_all(image, 64) {
        let name = dword(h + XINPUT_SIG_NAME).wrapping_sub(base) as usize;
        let n = XINPUT_GET_STATE_NAME.len();
        if name + n <= image.len() && &image[name..name + n] == XINPUT_GET_STATE_NAME {
            if found.is_some() {
                return None;
            }
            found = Some(dword(h + XINPUT_SIG_SLOT));
        }
    }
    found
}

/// The sticks from the input object's bytes, each axis -1..1 (the bytes
/// are centred on 0x80). The axis order and the sign of y are the
/// assumptions noted at [`STICKS`]; this is only the fallback.
pub fn read_sticks(mem: &impl Mem, a: &PadAddrs) -> Option<[f32; 4]> {
    let obj = mem.u32(a.state_ptr);
    if obj == 0 {
        return None;
    }
    let axis = |i: u32| ((mem.u8(obj + STICKS + i) as f32 - 128.0) / 127.0).clamp(-1.0, 1.0);
    Some([axis(0), axis(1), axis(2), axis(3)])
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
    /// The XInput wrapper's `XInputGetState_` slot, for the intercept.
    pub xinput_slot: Option<u32>,
}

impl PadState {
    /// Resolve from `image` (loaded at `base`) the first time; later calls
    /// do nothing.
    pub fn init(&mut self, base: u32, image: impl FnOnce() -> Vec<u8>) {
        if self.checked {
            return;
        }
        self.checked = true;
        let img = image();
        self.addrs = resolve(&img);
        self.xinput_slot = resolve_xinput_slot(&img, base);
    }

    pub fn held(&self, mem: &impl Mem) -> Option<u64> {
        read_held(mem, self.addrs.as_ref()?)
    }

    pub fn sticks(&self, mem: &impl Mem) -> Option<[f32; 4]> {
        read_sticks(mem, self.addrs.as_ref()?)
    }
}

#[cfg(test)]
mod stick_tests {
    use super::*;

    /// A fake image with the loader's three GetProcAddress calls.
    fn loader_image(base: u32, names: &[&[u8]]) -> Vec<u8> {
        let mut img = vec![0u8; 0x400];
        let mut at = 0x100usize;
        let mut strings = 0x300usize;
        for (i, n) in names.iter().enumerate() {
            img[strings..strings + n.len()].copy_from_slice(n);
            let code: Vec<u8> = [0x68u8]
                .iter()
                .copied()
                .chain((base + strings as u32).to_le_bytes())
                .chain([0x50, 0xff, 0xd6, 0xa3])
                .chain((0xc136550u32 + 4 * i as u32).to_le_bytes())
                .collect();
            img[at..at + code.len()].copy_from_slice(&code);
            at += code.len() + 6;
            strings += 0x20;
        }
        img
    }

    #[test]
    fn xinput_slot_is_the_match_naming_get_state() {
        let base = 0x0bce0000;
        let img = loader_image(
            base,
            &[
                b"XInputGetState_\0",
                b"XInputSetState_\0",
                b"XInputEnable_\0",
            ],
        );
        assert_eq!(resolve_xinput_slot(&img, base), Some(0xc136550));
        let img = loader_image(base, &[b"XInputSetState_\0", b"XInputEnable_\0"]);
        assert_eq!(resolve_xinput_slot(&img, base), None, "no GetState");
        let img = loader_image(base, &[b"XInputGetState_\0", b"XInputGetState_\0"]);
        assert_eq!(resolve_xinput_slot(&img, base), None, "ambiguous");
    }

    #[test]
    fn sticks_read_the_centred_bytes() {
        use crate::mem::FakeMem;
        let mut m = FakeMem::new();
        let obj = m.alloc(0x300);
        let ptr = m.alloc_bytes(&obj.to_le_bytes());
        m.write(obj + STICKS, &[0xff, 0x01, 0x80, 0xc0]);
        let a = PadAddrs { state_ptr: ptr };
        let s = read_sticks(&m, &a).unwrap();
        assert!((s[0] - 1.0).abs() < 1e-6, "0xff is full positive");
        assert!((s[1] + 1.0).abs() < 1e-6, "0x01 is full negative");
        assert_eq!(s[2], 0.0, "0x80 is centred");
        assert!((s[3] - 0.5).abs() < 0.01);
        m.write(ptr, &[0, 0, 0, 0]);
        assert_eq!(read_sticks(&m, &a), None, "no input object yet");
    }
}

/// The raw XInput buttons (`XINPUT_GAMEPAD_*` bits of `wButtons`) by the
/// names the `full holdbutton` setting takes. The triggers are not
/// buttons in XInput (they are analogue bytes) and are not here.
pub const XINPUT_BUTTONS: [(&str, u16); 14] = [
    ("dpadup", 0x0001),
    ("dpaddown", 0x0002),
    ("dpadleft", 0x0004),
    ("dpadright", 0x0008),
    ("start", 0x0010),
    ("back", 0x0020),
    ("lthumb", 0x0040),
    ("rthumb", 0x0080),
    ("lb", 0x0100),
    ("rb", 0x0200),
    ("a", 0x1000),
    ("b", 0x2000),
    ("x", 0x4000),
    ("y", 0x8000),
];

/// The raw XInput button mask for `name` (case-insensitive; `none` is 0),
/// or None for an unknown name.
pub fn xinput_button(name: &[u8]) -> Option<u16> {
    let lower = name.to_ascii_lowercase();
    if lower == b"none" || lower == b"off" {
        return Some(0);
    }
    XINPUT_BUTTONS
        .iter()
        .find(|(n, _)| n.as_bytes() == lower.as_slice())
        .map(|(_, m)| *m)
}

/// The name of a single-button `mask` (`none` for 0), or its hex for a
/// combination or an unknown bit.
pub fn xinput_button_name(mask: u16) -> String {
    if mask == 0 {
        return "none".to_string();
    }
    match XINPUT_BUTTONS.iter().find(|(_, m)| *m == mask) {
        Some((n, _)) => n.to_string(),
        None => format!("{mask:#06x}"),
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
    fn xinput_button_names_round_trip() {
        assert_eq!(xinput_button(b"rb"), Some(0x0200));
        assert_eq!(xinput_button(b"RB"), Some(0x0200));
        assert_eq!(xinput_button(b"LB"), Some(0x0100));
        assert_eq!(xinput_button(b"none"), Some(0));
        assert_eq!(xinput_button(b"Off"), Some(0));
        assert_eq!(xinput_button(b"lt"), None, "the triggers are not buttons");
        assert_eq!(xinput_button(b""), None);
        assert_eq!(xinput_button_name(0), "none");
        assert_eq!(xinput_button_name(0x0200), "rb");
        assert_eq!(xinput_button_name(0x0300), "0x0300", "a combination");
        for (n, m) in XINPUT_BUTTONS {
            assert_eq!(xinput_button(n.as_bytes()), Some(m));
            assert_eq!(xinput_button_name(m), n);
            assert_eq!(m.count_ones(), 1);
        }
        assert_eq!(
            xinput_button_name(crate::offsets::pad::DEFAULT_HOLD_BUTTON),
            "rb"
        );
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
        st.init(0x0bce0000, || image(MIN_MATCHES, |_| ptr));
        assert!(st.checked);
        assert_eq!(st.held(&mem), Some((1 << 32) | 0x200));
        let mut none = PadState::default();
        none.init(0x0bce0000, Vec::new);
        assert!(none.checked && none.addrs.is_none() && none.held(&mem).is_none());
    }
}
