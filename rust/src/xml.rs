//! The `<Coords>` block in `settings/FFXIDB.xml`.
//!
//! The stock settings tree is flat and its section loader keeps only elements
//! whose first child is a text node, so a nested block is skipped. The shim
//! hooks the loader and offers every child element of a section to
//! [`load_element`]; `<Coords>` is consumed here, everything else goes back
//! to the stock path. On save, the stock full rewrite deletes every child of
//! `<settings>` and recreates `<global>`; the shim calls [`write_coords_block`]
//! right after, through an [`XmlSink`] that the target implements with the
//! plugin's own TinyXML.
//!
//! Reading is plain pointer-walking over TinyXML's node layout, so it is
//! tested against a fabricated tree.

use crate::mem::Mem;
use crate::msvc::read_string;
use crate::offsets::tixml::*;
use crate::parse::ieq;
use crate::settings::{Coords, KEYS, K_ENABLED};

/// Upper bound on children visited, so a corrupt tree cannot hang the load.
const MAX_CHILDREN: usize = 256;

/// The node's value: the element name, or the text of a text node.
pub fn node_value(mem: &impl Mem, node: u32) -> Vec<u8> {
    read_string(mem, node + VALUE)
}

/// If `elem` is a `<Coords>` element, apply its children to `coords` and
/// return true (consumed). Each child element whose name is a known setting
/// is applied with its text child's value (an empty value when it has none);
/// a bare text child (the old flat `<Coords>true</Coords>`) is read as
/// `Enabled`. Invalid values are ignored.
pub fn load_element(mem: &impl Mem, elem: u32, coords: &mut Coords) -> bool {
    if !ieq(&node_value(mem, elem), b"Coords") {
        return false;
    }
    let mut child = mem.u32(elem + FIRST_CHILD);
    for _ in 0..MAX_CHILDREN {
        if child == 0 {
            break;
        }
        match mem.u32(child + TYPE) {
            T_TEXT => {
                let _ = coords.set(K_ENABLED, &node_value(mem, child));
            }
            T_ELEMENT => {
                if let Some(idx) = Coords::find_key(&node_value(mem, child)) {
                    let first = mem.u32(child + FIRST_CHILD);
                    let value = if first != 0 && mem.u32(first + TYPE) == T_TEXT {
                        node_value(mem, first)
                    } else {
                        Vec::new()
                    };
                    let _ = coords.set(idx, &value);
                }
            }
            _ => {}
        }
        child = mem.u32(child + NEXT_SIBLING);
    }
    true
}

/// Where the block is written. Handles are TinyXML node pointers on the
/// target and anything convenient in tests.
pub trait XmlSink {
    /// Append `<name/>` under `parent`; returns the new element.
    fn add_element(&mut self, parent: u32, name: &str) -> u32;
    /// Append a text node under `parent`.
    fn add_text(&mut self, parent: u32, text: &str);
}

/// Append `<Coords>` with every setting, in [`KEYS`] order, under `parent`.
pub fn write_coords_block(sink: &mut impl XmlSink, parent: u32, coords: &Coords) {
    let block = sink.add_element(parent, "Coords");
    for (i, key) in KEYS.iter().enumerate() {
        let e = sink.add_element(block, key);
        sink.add_text(e, &coords.format(i));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mem::FakeMem;

    /// Builds TinyXML-shaped nodes in a FakeMem.
    pub struct TreeBuilder {
        pub mem: FakeMem,
    }

    #[allow(clippy::new_without_default)]
    impl TreeBuilder {
        pub fn new() -> Self {
            TreeBuilder {
                mem: FakeMem::new(),
            }
        }

        fn put_string(&mut self, at: u32, s: &[u8]) {
            if s.len() <= 15 {
                self.mem.write(at, s);
                self.mem.put_u32(at + 0x10, s.len() as u32);
                self.mem.put_u32(at + 0x14, 0xf);
            } else {
                let heap = self.mem.alloc_bytes(s);
                self.mem.put_u32(at, heap);
                self.mem.put_u32(at + 0x10, s.len() as u32);
                self.mem.put_u32(at + 0x14, s.len() as u32 + 1);
            }
        }

        pub fn node(&mut self, ty: u32, value: &[u8]) -> u32 {
            let n = self.mem.alloc(0x8c);
            self.mem.put_u32(n + TYPE, ty);
            self.put_string(n + VALUE, value);
            n
        }

        pub fn element(&mut self, name: &str) -> u32 {
            self.node(T_ELEMENT, name.as_bytes())
        }

        pub fn text(&mut self, s: &str) -> u32 {
            self.node(T_TEXT, s.as_bytes())
        }

        pub fn comment(&mut self, s: &str) -> u32 {
            self.node(T_COMMENT, s.as_bytes())
        }

        /// Append `child` as the last child of `parent`.
        pub fn append(&mut self, parent: u32, child: u32) {
            let first = self.mem.u32(parent + FIRST_CHILD);
            if first == 0 {
                self.mem.put_u32(parent + FIRST_CHILD, child);
                return;
            }
            let mut cur = first;
            loop {
                let next = self.mem.u32(cur + NEXT_SIBLING);
                if next == 0 {
                    self.mem.put_u32(cur + NEXT_SIBLING, child);
                    return;
                }
                cur = next;
            }
        }

        /// `<name>text</name>` under `parent`.
        pub fn leaf(&mut self, parent: u32, name: &str, text: &str) -> u32 {
            let e = self.element(name);
            let t = self.text(text);
            self.append(e, t);
            self.append(parent, e);
            e
        }
    }

    impl XmlSink for TreeBuilder {
        fn add_element(&mut self, parent: u32, name: &str) -> u32 {
            let e = self.element(name);
            self.append(parent, e);
            e
        }
        fn add_text(&mut self, parent: u32, text: &str) {
            let t = self.text(text);
            self.append(parent, t);
        }
    }

    #[test]
    fn loads_a_full_block_in_any_case_and_ignores_junk() {
        let mut b = TreeBuilder::new();
        let coords = b.element("coords"); // element names compare case-insensitively
        b.leaf(coords, "enabled", "true");
        b.leaf(coords, "FontSize", "18");
        b.leaf(coords, "BackgroundColor", "#80102030"); // 15-char name: SSO boundary
        b.leaf(coords, "Font", "A Very Long Font Name Indeed"); // heap string
        b.leaf(coords, "Y", "-12");
        b.leaf(coords, "VAlign", "TOP");
        b.leaf(coords, "HAlign", "right");
        b.leaf(coords, "MapW", "1024");
        b.leaf(coords, "Bogus", "1"); // unknown key
        b.leaf(coords, "X", "notanumber"); // invalid value: ignored
        let c = b.comment("a comment");
        b.append(coords, c);
        let empty = b.element("MapH"); // element without a text child: empty value, ignored
        b.append(coords, empty);

        let mut c = Coords::default();
        assert!(load_element(&b.mem, coords, &mut c));
        assert!(c.enabled);
        assert_eq!(c.font_size, 18);
        assert_eq!(c.bg_color, 0x80102030);
        assert_eq!(c.font.as_deref(), Some("A Very Long Font Name Indeed"));
        assert_eq!(c.y, -12);
        assert_eq!(c.valign, crate::settings::VAlign::Top);
        assert_eq!(c.halign, crate::settings::HAlign::Right);
        assert_eq!(c.map_rect.w, 1024);
        assert_eq!(c.x, 0);
        assert_eq!(c.map_rect.h, 0);
    }

    #[test]
    fn other_elements_are_not_consumed() {
        let mut b = TreeBuilder::new();
        let x = b.element("ShowPC");
        let t = b.text("true");
        b.append(x, t);
        let mut c = Coords::default();
        assert!(!load_element(&b.mem, x, &mut c));
        assert_eq!(c, Coords::default());
    }

    #[test]
    fn legacy_flat_value_enables() {
        let mut b = TreeBuilder::new();
        let coords = b.element("Coords");
        let t = b.text("true");
        b.append(coords, t);
        let mut c = Coords::default();
        assert!(load_element(&b.mem, coords, &mut c));
        assert!(c.enabled);
    }

    #[test]
    fn comment_values_read_as_defaults() {
        // The bug of 2026-10-21: values were saved as <!--true--> comments.
        // Such a file must load as defaults, not crash or enable anything.
        let mut b = TreeBuilder::new();
        let coords = b.element("Coords");
        let e = b.element("Enabled");
        let cm = b.comment("true");
        b.append(e, cm);
        b.append(coords, e);
        let mut c = Coords::default();
        assert!(load_element(&b.mem, coords, &mut c));
        assert!(!c.enabled);
    }

    #[test]
    fn save_then_load_round_trips() {
        let mut saved = Coords::default();
        saved.set(K_ENABLED, b"true").unwrap();
        saved.set(2, b"20").unwrap();
        saved.set(3, b"#FF00FF00").unwrap();
        saved.set(5, b"-3").unwrap();
        saved.set(7, b"center").unwrap();
        saved.set(11, b"33").unwrap();
        saved.set(13, b"900").unwrap();
        saved.set(14, b"901").unwrap();

        let mut b = TreeBuilder::new();
        let global = b.element("global");
        write_coords_block(&mut b, global, &saved);

        let block = b.mem.u32(global + FIRST_CHILD);
        assert_eq!(node_value(&b.mem, block), b"Coords");
        // every key present, in order, each with exactly one text child
        let mut child = b.mem.u32(block + FIRST_CHILD);
        for key in KEYS {
            assert_ne!(child, 0, "{key} missing");
            assert_eq!(node_value(&b.mem, child), key.as_bytes());
            let t = b.mem.u32(child + FIRST_CHILD);
            assert_eq!(
                b.mem.u32(t + TYPE),
                T_TEXT,
                "{key}: value must be a TEXT node"
            );
            assert_eq!(b.mem.u32(t + NEXT_SIBLING), 0);
            child = b.mem.u32(child + NEXT_SIBLING);
        }
        assert_eq!(child, 0);

        let mut loaded = Coords::default();
        assert!(load_element(&b.mem, block, &mut loaded));
        assert_eq!(loaded, saved);
    }
}
