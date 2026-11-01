//! The game's XInput call, intercepted while the full-screen map is on.
//!
//! FFXiMain reads the gamepad through its own XInput wrapper DLL, calling
//! `XInputGetState_(user, XINPUT_STATE*)` (cdecl) through a function pointer
//! in a writable table (`offsets::pad::XINPUT_LOADER_SIG` finds the slot).
//! With the full map open the sticks have to pan and zoom it, not walk the
//! character and spin the camera, so the slot is pointed at [`get_state`]:
//! it calls the original, keeps the thumb and button values here, and
//! while capture is on zeroes the thumbs in the state the game sees. With a
//! hold button set (the chord: the right bumper by default) that happens
//! only while the button is down, and the button itself is hidden from
//! the game meanwhile; the rest of the time the sticks reach the game
//! untouched. Other buttons pass through (the cancel button is read from
//! the game's own mask as before).
//!
//! Everything here is a plain static (the game calls on its main thread,
//! the plugin reads from its render hook on the same thread). The slot is
//! restored by [`uninstall`] before the DLL is unloaded: nothing of this
//! module may stay referenced from the game afterwards.

use std::mem::transmute;
use std::ptr::{read_unaligned, write_unaligned};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::offsets::pad::{XI_BUTTONS, XI_THUMB};

/// The patched table slot (0 = not installed).
static SLOT: AtomicU32 = AtomicU32::new(0);
/// What the slot held before.
static ORIG: AtomicU32 = AtomicU32::new(0);
/// Withhold the sticks from the game.
static CAPTURE: AtomicBool = AtomicBool::new(false);
/// The raw XInput button(s) the sticks are withheld behind while capturing
/// (0: always).
static HOLD: AtomicU32 = AtomicU32::new(0);
/// The last successful read's raw buttons (`wButtons`, before any hiding).
static BUTTONS: AtomicU32 = AtomicU32::new(0);
/// The last successful read's thumbs, four i16 packed low to high: left x,
/// left y, right x, right y (XInput's sign: up and right positive).
static THUMBS: AtomicU64 = AtomicU64::new(0);
/// A successful read has happened since install.
static SEEN: AtomicBool = AtomicBool::new(false);

type GetState = unsafe extern "C" fn(user: u32, state: *mut u8) -> u32;

/// `ERROR_DEVICE_NOT_CONNECTED`, what XInput answers for no pad.
const NOT_CONNECTED: u32 = 1167;

unsafe extern "C" fn get_state(user: u32, state: *mut u8) -> u32 {
    let orig = ORIG.load(Ordering::Relaxed);
    if orig == 0 {
        return NOT_CONNECTED;
    }
    let r = transmute::<usize, GetState>(orig as usize)(user, state);
    if r == 0 && !state.is_null() {
        let mut raw = [0u8; XI_STATE_LEN];
        for (i, b) in raw.iter_mut().enumerate() {
            *b = read_unaligned(state.add(i));
        }
        let (thumbs, buttons) = filter(
            &mut raw,
            CAPTURE.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed) as u16,
        );
        for (i, b) in raw.iter().enumerate() {
            write_unaligned(state.add(i), *b);
        }
        THUMBS.store(thumbs, Ordering::Relaxed);
        BUTTONS.store(buttons as u32, Ordering::Relaxed);
        SEEN.store(true, Ordering::Relaxed);
    }
    r
}

/// The bytes of an `XINPUT_STATE` that matter here.
pub const XI_STATE_LEN: usize = XI_THUMB + 8;

/// What the intercept does to one successful read, on a copy of the
/// state's bytes: returns the thumbs (four i16 packed low to high) and the
/// raw buttons as the pad reported them, and rewrites `state` to what the
/// game is to see. Capturing with no hold button zeroes the thumbs;
/// capturing with one zeroes them, and clears the hold button's bits, only
/// while the button is down; not capturing changes nothing.
pub fn filter(state: &mut [u8; XI_STATE_LEN], capture: bool, hold: u16) -> (u64, u16) {
    let buttons = u16::from_le_bytes([state[XI_BUTTONS], state[XI_BUTTONS + 1]]);
    let mut thumbs = 0u64;
    for i in 0..4 {
        let at = XI_THUMB + 2 * i;
        thumbs |= (u16::from_le_bytes([state[at], state[at + 1]]) as u64) << (16 * i);
    }
    let withhold = capture && (hold == 0 || buttons & hold != 0);
    if withhold {
        for b in &mut state[XI_THUMB..XI_THUMB + 8] {
            *b = 0;
        }
        let seen = (buttons & !hold).to_le_bytes();
        state[XI_BUTTONS] = seen[0];
        state[XI_BUTTONS + 1] = seen[1];
    }
    (thumbs, buttons)
}

fn ours() -> u32 {
    get_state as *const () as usize as u32
}

/// Point `slot` at the intercept, remembering what it held. False when the
/// slot is empty (the game has no XInput wrapper loaded) or holds something
/// unexpected after a previous install.
pub unsafe fn install(slot: u32) -> bool {
    if slot == 0 {
        return false;
    }
    let cur = read_unaligned(slot as usize as *const u32);
    if cur == ours() {
        return SLOT.load(Ordering::Relaxed) == slot;
    }
    if cur == 0 || SLOT.load(Ordering::Relaxed) != 0 {
        return false;
    }
    ORIG.store(cur, Ordering::Relaxed);
    SEEN.store(false, Ordering::Relaxed);
    SLOT.store(slot, Ordering::Relaxed);
    write_unaligned(slot as usize as *mut u32, ours());
    true
}

/// Put the original pointer back if the slot still holds the intercept.
pub unsafe fn uninstall() {
    let slot = SLOT.swap(0, Ordering::Relaxed);
    CAPTURE.store(false, Ordering::Relaxed);
    if slot == 0 {
        return;
    }
    let orig = ORIG.swap(0, Ordering::Relaxed);
    if read_unaligned(slot as usize as *const u32) == ours() {
        write_unaligned(slot as usize as *mut u32, orig);
    }
    SEEN.store(false, Ordering::Relaxed);
}

pub fn installed() -> bool {
    SLOT.load(Ordering::Relaxed) != 0
}

pub fn set_capture(on: bool) {
    CAPTURE.store(on, Ordering::Relaxed);
}

/// The raw XInput button(s) capture waits for (0: none, the sticks are
/// withheld whenever capturing).
pub fn set_hold(mask: u16) {
    HOLD.store(mask as u32, Ordering::Relaxed);
}

pub fn hold() -> u16 {
    HOLD.load(Ordering::Relaxed) as u16
}

/// The raw buttons of the last successful read, None until the intercept
/// has seen one.
pub fn buttons() -> Option<u16> {
    if !installed() || !SEEN.load(Ordering::Relaxed) {
        return None;
    }
    Some(BUTTONS.load(Ordering::Relaxed) as u16)
}

pub fn capturing() -> bool {
    CAPTURE.load(Ordering::Relaxed)
}

/// The thumbs of the last successful read (left x, left y, right x, right
/// y), None until the intercept has seen one.
pub fn thumbs() -> Option<[i16; 4]> {
    if !installed() || !SEEN.load(Ordering::Relaxed) {
        return None;
    }
    let p = THUMBS.load(Ordering::Relaxed);
    Some([
        (p & 0xffff) as u16 as i16,
        (p >> 16 & 0xffff) as u16 as i16,
        (p >> 32 & 0xffff) as u16 as i16,
        (p >> 48 & 0xffff) as u16 as i16,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(buttons: u16, thumbs: [i16; 4]) -> [u8; XI_STATE_LEN] {
        let mut s = [0u8; XI_STATE_LEN];
        s[XI_BUTTONS..XI_BUTTONS + 2].copy_from_slice(&buttons.to_le_bytes());
        for (i, t) in thumbs.iter().enumerate() {
            s[XI_THUMB + 2 * i..XI_THUMB + 2 * i + 2].copy_from_slice(&t.to_le_bytes());
        }
        s
    }

    fn thumbs_of(s: &[u8; XI_STATE_LEN]) -> [i16; 4] {
        let mut t = [0i16; 4];
        for (i, v) in t.iter_mut().enumerate() {
            *v = i16::from_le_bytes([s[XI_THUMB + 2 * i], s[XI_THUMB + 2 * i + 1]]);
        }
        t
    }

    fn buttons_of(s: &[u8; XI_STATE_LEN]) -> u16 {
        u16::from_le_bytes([s[XI_BUTTONS], s[XI_BUTTONS + 1]])
    }

    #[test]
    fn filter_withholds_the_sticks_behind_the_hold_button() {
        let thumbs = [1000, -2000, 3000, -32768];
        let packed = 0x8000_0bb8_f830_03e8u64;
        // not capturing: nothing changes, everything is still reported
        let mut s = state(0x1200, thumbs);
        assert_eq!(filter(&mut s, false, 0x0200), (packed, 0x1200));
        assert_eq!(thumbs_of(&s), thumbs);
        assert_eq!(buttons_of(&s), 0x1200);
        // capturing with no hold button: the sticks go, the buttons stay
        let mut s = state(0x1000, thumbs);
        assert_eq!(filter(&mut s, true, 0), (packed, 0x1000));
        assert_eq!(thumbs_of(&s), [0; 4]);
        assert_eq!(buttons_of(&s), 0x1000);
        // capturing behind rb, rb up: the sticks reach the game
        let mut s = state(0x1000, thumbs);
        assert_eq!(filter(&mut s, true, 0x0200), (packed, 0x1000));
        assert_eq!(thumbs_of(&s), thumbs);
        assert_eq!(buttons_of(&s), 0x1000);
        // rb down: the sticks go, and so does rb; the rest stays
        let mut s = state(0x1200, thumbs);
        assert_eq!(filter(&mut s, true, 0x0200), (packed, 0x1200));
        assert_eq!(thumbs_of(&s), [0; 4]);
        assert_eq!(buttons_of(&s), 0x1000);
    }
}
