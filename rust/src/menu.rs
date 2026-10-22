//! FFXiMain's menu system: is the game's full-screen map window open?
//!
//! The on-disk FFXiMain.dll is packed; these offsets came from a live image
//! dump (see docs/plugin-internals.md, "FFXiMain menus"). Because they are
//! for one client build, nothing is read until the guard bytes at
//! `GUARD_RVA` match (`push "menu    mapframe"; mov ecx, manager`); on a
//! mismatch the feature stays off.
//!
//! The walk mirrors the game's own `FindMenu`: node -> next, skip dead
//! nodes, compare the 16-byte name at `[[item+4]+0x46]` with the game's own
//! name constant. The window's object exists only while it is open, so
//! "found and not in the closed state" means open.

use crate::mem::Mem;
use crate::offsets::ffx::*;

/// Upper bound on list nodes visited, so a corrupt list cannot hang a frame.
pub const MAX_NODES: usize = 1024;

/// Do the bytes at the guard site match the client these offsets are for?
pub fn check_guard(mem: &impl Mem, base: u32) -> bool {
    let g = base.wrapping_add(GUARD_RVA);
    mem.u8(g) == 0x68
        && mem.u32(g + 1).wrapping_sub(base) == NAME_RVA
        && mem.u8(g + 5) == 0xb9
        && mem.u32(g + 6).wrapping_sub(base) == MGR_RVA
}

/// The "mapframe" menu object, or None when the window is not open.
pub fn find_map_menu(mem: &impl Mem, base: u32) -> Option<u32> {
    let mut name = [0u8; 16];
    mem.read(base.wrapping_add(NAME_RVA), &mut name);
    let mut node = mem.u32(base.wrapping_add(MGR_RVA));
    for _ in 0..MAX_NODES {
        if node == 0 {
            return None;
        }
        if mem.u8(node + NODE_DEAD) == 0 {
            let item = mem.u32(node + NODE_ITEM);
            if item != 0 {
                let hdr = mem.u32(item + MENU_HDR);
                if hdr != 0 {
                    let mut n = [0u8; 16];
                    mem.read(hdr + HDR_NAME, &mut n);
                    if n == name {
                        return Some(item);
                    }
                }
            }
        }
        node = mem.u32(node + NODE_NEXT);
    }
    None
}

/// True while the game's map window is open.
pub fn map_is_open(mem: &impl Mem, base: u32) -> bool {
    match find_map_menu(mem, base) {
        Some(menu) => mem.u32(menu + MENU_STATE) != STATE_CLOSED,
        None => false,
    }
}

/// Once-per-process resolution of FFXiMain.dll: `base` is 0 until the module
/// is loaded and its guard bytes match.
#[derive(Default, Debug, Clone, Copy)]
pub struct FfxState {
    pub checked: bool,
    pub base: u32,
}

impl FfxState {
    /// `module` is FFXiMain.dll's load address, or 0 when not loaded yet (in
    /// which case nothing is decided and the next call tries again).
    pub fn init(&mut self, mem: &impl Mem, module: u32) {
        if self.checked || module == 0 {
            return;
        }
        self.checked = true;
        if check_guard(mem, module) {
            self.base = module;
        }
    }

    pub fn map_is_open(&self, mem: &impl Mem) -> bool {
        self.base != 0 && map_is_open(mem, self.base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    const BASE: u32 = 0x0240_0000;
    const NAME: &[u8; 16] = b"menu    mapframe";

    /// A fake FFXiMain image with the guard bytes, the name constant and an
    /// empty manager list.
    fn image() -> FakeMem {
        let mut m = FakeMem::new();
        m.map(BASE, 0x62_2000);
        m.write(BASE + NAME_RVA, NAME);
        m.put_u8(BASE + GUARD_RVA, 0x68);
        m.put_u32(BASE + GUARD_RVA + 1, BASE + NAME_RVA);
        m.put_u8(BASE + GUARD_RVA + 5, 0xb9);
        m.put_u32(BASE + GUARD_RVA + 6, BASE + MGR_RVA);
        m
    }

    /// Append a menu node with the given 16-byte name; returns (node, menu).
    fn push_menu(m: &mut FakeMem, name: &[u8; 16], dead: bool, state: u32) -> (u32, u32) {
        let hdr = m.alloc(0x60);
        m.write(hdr + HDR_NAME, name);
        let menu = m.alloc(0xd4);
        m.put_u32(menu + MENU_HDR, hdr);
        m.put_u32(menu + MENU_STATE, state);
        let node = m.alloc(0x18);
        m.put_u32(node + NODE_ITEM, menu);
        m.put_u8(node + NODE_DEAD, dead as u8);
        // link at the tail
        let mut cur = BASE + MGR_RVA;
        loop {
            let next = m.u32(cur);
            if next == 0 {
                m.put_u32(cur, node);
                break;
            }
            cur = next + NODE_NEXT;
        }
        (node, menu)
    }

    #[test]
    fn guard_accepts_the_known_client_only() {
        let m = image();
        assert!(check_guard(&m, BASE));
        let mut bad = image();
        bad.put_u32(BASE + GUARD_RVA + 1, BASE + NAME_RVA + 0x10);
        assert!(!check_guard(&bad, BASE));
        let mut bad2 = image();
        bad2.put_u8(BASE + GUARD_RVA, 0x6a);
        assert!(!check_guard(&bad2, BASE));
        // relocation: the same image at a different base still passes
        let mut m2 = FakeMem::new();
        let b2 = 0x0300_0000;
        m2.map(b2, 0x62_2000);
        m2.put_u8(b2 + GUARD_RVA, 0x68);
        m2.put_u32(b2 + GUARD_RVA + 1, b2 + NAME_RVA);
        m2.put_u8(b2 + GUARD_RVA + 5, 0xb9);
        m2.put_u32(b2 + GUARD_RVA + 6, b2 + MGR_RVA);
        assert!(check_guard(&m2, b2));
    }

    #[test]
    fn empty_list_means_closed() {
        let m = image();
        assert_eq!(find_map_menu(&m, BASE), None);
        assert!(!map_is_open(&m, BASE));
    }

    #[test]
    fn finds_the_map_among_other_menus_and_skips_dead_nodes() {
        let mut m = image();
        push_menu(&mut m, b"menu    frames  ", false, 0);
        push_menu(&mut m, NAME, true, 0); // a dead node with the right name
        let (_, map) = push_menu(&mut m, NAME, false, 0);
        push_menu(&mut m, b"menu    comwin  ", false, 0);
        assert_eq!(find_map_menu(&m, BASE), Some(map));
        assert!(map_is_open(&m, BASE));
    }

    #[test]
    fn closed_state_is_not_open() {
        let mut m = image();
        push_menu(&mut m, NAME, false, STATE_CLOSED);
        assert!(find_map_menu(&m, BASE).is_some());
        assert!(!map_is_open(&m, BASE));
    }

    #[test]
    fn null_item_and_null_header_are_skipped() {
        let mut m = image();
        let (node, menu) = push_menu(&mut m, NAME, false, 0);
        m.put_u32(menu + MENU_HDR, 0); // header gone
        assert_eq!(find_map_menu(&m, BASE), None);
        m.put_u32(node + NODE_ITEM, 0); // item gone
        assert_eq!(find_map_menu(&m, BASE), None);
    }

    #[test]
    fn a_cyclic_list_terminates() {
        let mut m = image();
        let (n1, _) = push_menu(&mut m, b"menu    frames  ", false, 0);
        let (n2, _) = push_menu(&mut m, b"menu    comwin  ", false, 0);
        m.put_u32(n2 + NODE_NEXT, n1); // cycle
        assert_eq!(find_map_menu(&m, BASE), None);
    }

    #[test]
    fn state_waits_for_the_module_then_decides_once() {
        let m = image();
        let mut st = FfxState::default();
        st.init(&m, 0);
        assert!(!st.checked, "not loaded yet: try again later");
        st.init(&m, BASE);
        assert!(st.checked);
        assert_eq!(st.base, BASE);
        let mut bad = FfxState::default();
        let mut img = image();
        img.put_u8(BASE + GUARD_RVA, 0);
        bad.init(&img, BASE);
        assert!(
            bad.checked && bad.base == 0,
            "mismatch: feature off for good"
        );
        assert!(!bad.map_is_open(&img));
    }
}
