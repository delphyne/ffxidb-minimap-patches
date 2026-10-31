//! Hook.dll's text element internals. The engine draws every text element
//! *before* the plugins' `OnRender`, so a box over the map would be painted
//! over by the minimap quad. The overlay therefore runs the element's own
//! update and draw routines itself from the tail of `RenderImpl`.
//!
//! Hook.dll is relocated at load. Its base is recovered from the element's
//! vtable pointer and accepted only when the `SetLocation` slot lands where
//! this Hook.dll (md5 `ff0f1df1...`) has it; otherwise the routines stay
//! unresolved and the engine draws the element as usual (it then shows only
//! outside the map).

use crate::mem::Mem;
use crate::offsets::text::{DRAW_RVA, SET_LOCATION, SET_LOCATION_RVA, UPDATE_RVA, VTBL_RVA};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookRoutines {
    /// thiscall(el): rebuild raster/vertices if dirty
    pub update: u32,
    /// thiscall(el): draw background + text (needs +0xe2 && +0x1c)
    pub draw: u32,
}

/// Resolve the routines for `element`, or None when Hook.dll is not the
/// version these RVAs are for (or the element is null).
pub fn resolve(mem: &impl Mem, element: u32) -> Option<HookRoutines> {
    if element == 0 {
        return None;
    }
    let vtable = mem.u32(element);
    let base = vtable.wrapping_sub(VTBL_RVA);
    let set_location = mem.u32(vtable + SET_LOCATION);
    if set_location.wrapping_sub(base) != SET_LOCATION_RVA {
        return None;
    }
    Some(HookRoutines {
        update: base + UPDATE_RVA,
        draw: base + DRAW_RVA,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    fn fake_hook(base: u32, setloc_rva: u32) -> (FakeMem, u32) {
        let mut m = FakeMem::new();
        m.map(base + VTBL_RVA, 0x100);
        m.put_u32(base + VTBL_RVA + SET_LOCATION, base + setloc_rva);
        let el = m.alloc(0x200);
        m.put_u32(el, base + VTBL_RVA);
        (m, el)
    }

    #[test]
    fn resolves_against_the_known_hook_dll() {
        let base = 0x6a40_0000;
        let (m, el) = fake_hook(base, SET_LOCATION_RVA);
        assert_eq!(
            resolve(&m, el),
            Some(HookRoutines {
                update: base + UPDATE_RVA,
                draw: base + DRAW_RVA
            })
        );
    }

    #[test]
    fn rejects_a_different_hook_dll_and_null() {
        let (m, el) = fake_hook(0x6a40_0000, SET_LOCATION_RVA + 0x20);
        assert_eq!(resolve(&m, el), None);
        assert_eq!(resolve(&m, 0), None);
    }
}
