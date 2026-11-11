//! Hook.dll's text element internals. The engine draws every text element
//! *before* the plugins' `OnRender`, so a box over the map would be painted
//! over by the minimap quad. The overlay therefore runs the element's own
//! update and draw routines itself from the tail of `RenderImpl`.
//!
//! Hook.dll is relocated at load and updated by Windower, so the routines
//! are found in its loaded image by signature (`offsets::text::*_SIG`, cut
//! from 4.7.9.8): the element's vtable must lie in Hook.dll's image and its
//! `SetLocation` slot must point at that routine's known head; the update
//! and draw routines must each match once. Otherwise the routines stay
//! unresolved and the engine draws the element as usual (it then shows only
//! outside the map).

use crate::mem::Mem;
use crate::offsets::text::{DRAW_SIG, SET_LOCATION, SET_LOCATION_SIG, UPDATE_SIG};
use crate::sig::Pattern;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookRoutines {
    /// thiscall(el): rebuild raster/vertices if dirty
    pub update: u32,
    /// thiscall(el): draw background + text (needs +0xe2 && +0x1c)
    pub draw: u32,
}

/// Resolve the routines for `element` against Hook.dll loaded at `module`
/// with the image copy `image` (RVA-indexed), or None when the element is
/// null or Hook.dll is not a build these signatures fit.
pub fn resolve(mem: &impl Mem, element: u32, module: u32, image: &[u8]) -> Option<HookRoutines> {
    if element == 0 || module == 0 || image.is_empty() {
        return None;
    }
    let in_image = |va: u32| {
        va.checked_sub(module)
            .filter(|&r| (r as usize) < image.len())
    };
    let vtable = mem.u32(element);
    in_image(vtable)?;
    let set_location = in_image(mem.u32(vtable + SET_LOCATION))? as usize;
    if !Pattern::parse(SET_LOCATION_SIG)?.matches_at(image, set_location) {
        return None;
    }
    let update = Pattern::parse(UPDATE_SIG)?.find_unique(image)? as u32;
    let draw = Pattern::parse(DRAW_SIG)?.find_unique(image)? as u32;
    Some(HookRoutines {
        update: module + update,
        draw: module + draw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    const BASE: u32 = 0x6a40_0000;
    const VTBL: u32 = 0x1871d4;
    const SETLOC: usize = 0x078000;
    const UPDATE: usize = 0x0789e0;
    const DRAW: usize = 0x079710;

    /// Hook.dll 4.7.9.8's shape: the three routines' fixed bytes at their RVAs.
    fn hook_image() -> Vec<u8> {
        let mut img = vec![0xccu8; 0x1a0000];
        for (sig, at) in [
            (SET_LOCATION_SIG, SETLOC),
            (UPDATE_SIG, UPDATE),
            (DRAW_SIG, DRAW),
        ] {
            let b = Pattern::parse(sig).unwrap().bytes;
            img[at..at + b.len()].copy_from_slice(&b);
        }
        img
    }

    fn element(setloc_rva: u32) -> (FakeMem, u32) {
        let mut m = FakeMem::new();
        m.map(BASE + VTBL, 0x100);
        m.put_u32(BASE + VTBL + SET_LOCATION, BASE + setloc_rva);
        let el = m.alloc(0x200);
        m.put_u32(el, BASE + VTBL);
        (m, el)
    }

    #[test]
    fn resolves_against_the_known_hook_dll() {
        let (m, el) = element(SETLOC as u32);
        assert_eq!(
            resolve(&m, el, BASE, &hook_image()),
            Some(HookRoutines {
                update: BASE + UPDATE as u32,
                draw: BASE + DRAW as u32
            })
        );
    }

    #[test]
    fn follows_a_relocated_and_a_rebuilt_hook_dll() {
        // relocated: the same image at another base
        let (m, el) = {
            let mut m = FakeMem::new();
            m.map(0x0100_0000 + VTBL, 0x100);
            m.put_u32(
                0x0100_0000 + VTBL + SET_LOCATION,
                0x0100_0000 + SETLOC as u32,
            );
            let el = m.alloc(0x200);
            m.put_u32(el, 0x0100_0000 + VTBL);
            (m, el)
        };
        let r = resolve(&m, el, 0x0100_0000, &hook_image()).unwrap();
        assert_eq!(r.draw, 0x0100_0000 + DRAW as u32);
        // rebuilt: the routines moved by 0x30 (as 4.7.3 -> 4.7.9.8 did)
        let mut img = vec![0xccu8; 0x30];
        img.extend_from_slice(&hook_image());
        let (m, el) = element(SETLOC as u32 + 0x30);
        let r = resolve(&m, el, BASE, &img).unwrap();
        assert_eq!(r.update, BASE + UPDATE as u32 + 0x30);
    }

    #[test]
    fn rejects_a_foreign_vtable_a_changed_routine_and_null() {
        let img = hook_image();
        let (m, el) = element(SETLOC as u32 + 0x20); // slot points elsewhere
        assert_eq!(resolve(&m, el, BASE, &img), None);
        let (m, el) = element(SETLOC as u32);
        assert_eq!(resolve(&m, el, BASE + 0x1000, &img), None); // vtable outside Hook.dll
        assert_eq!(resolve(&m, 0, BASE, &img), None);
        assert_eq!(resolve(&m, el, 0, &img), None);
        let mut changed = img.clone();
        changed[DRAW + 2] ^= 0xff;
        assert_eq!(resolve(&m, el, BASE, &changed), None);
        let mut twice = img.clone();
        let b = Pattern::parse(UPDATE_SIG).unwrap().bytes;
        twice[0x10000..0x10000 + b.len()].copy_from_slice(&b);
        assert_eq!(resolve(&m, el, BASE, &twice), None);
    }
}
