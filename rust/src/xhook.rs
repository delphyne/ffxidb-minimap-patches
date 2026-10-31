//! The game's XInput call, intercepted while the full-screen map is on.
//!
//! FFXiMain reads the gamepad through its own XInput wrapper DLL, calling
//! `XInputGetState_(user, XINPUT_STATE*)` (cdecl) through a function pointer
//! in a writable table (`offsets::pad::XINPUT_LOADER_SIG` finds the slot).
//! With the full map open the sticks have to pan and zoom it, not walk the
//! character and spin the camera, so the slot is pointed at [`get_state`]:
//! it calls the original, keeps the thumb values here, and while capture is
//! on zeroes them in the state the game sees. Buttons pass through (the
//! cancel button is read from the game's own mask as before).
//!
//! Everything here is a plain static (the game calls on its main thread,
//! the plugin reads from its render hook on the same thread). The slot is
//! restored by [`uninstall`] before the DLL is unloaded: nothing of this
//! module may stay referenced from the game afterwards.

use std::mem::transmute;
use std::ptr::{read_unaligned, write_unaligned};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::offsets::pad::XI_THUMB;

/// The patched table slot (0 = not installed).
static SLOT: AtomicU32 = AtomicU32::new(0);
/// What the slot held before.
static ORIG: AtomicU32 = AtomicU32::new(0);
/// Withhold the sticks from the game.
static CAPTURE: AtomicBool = AtomicBool::new(false);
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
        let p = state.add(XI_THUMB) as *mut i16;
        let mut packed = 0u64;
        for i in 0..4 {
            let v = read_unaligned(p.add(i)) as u16 as u64;
            packed |= v << (16 * i);
            if CAPTURE.load(Ordering::Relaxed) {
                write_unaligned(p.add(i), 0);
            }
        }
        THUMBS.store(packed, Ordering::Relaxed);
        SEEN.store(true, Ordering::Relaxed);
    }
    r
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
