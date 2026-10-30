//! The patch's blocks (`<Coords>`, `<Track>`, `<Icons>`, `<Full>`) in `settings/FFXIDB.xml`.
//!
//! The stock settings tree is flat and its section loader keeps only elements
//! whose first child is a text node, so a nested block is skipped. The shim
//! hooks the loader and offers every child element of a section to
//! [`load_element`]; the patch's blocks are consumed here, everything else
//! goes back to the stock path. On save, the stock full rewrite deletes every
//! child of `<settings>` and recreates `<global>`; the shim calls
//! [`write_blocks`] right after, through an [`XmlSink`] that the target
//! implements with the plugin's own TinyXML.
//!
//! Reading is plain pointer-walking over TinyXML's node layout, so it is
//! tested against a fabricated tree.

use crate::mem::Mem;
use crate::msvc::read_string;
use crate::offsets::tixml::*;
use crate::parse::ieq;
use crate::settings::{Block, Coords, Full, Icons, Track};

/// Upper bound on children visited, so a corrupt tree cannot hang the load.
const MAX_CHILDREN: usize = 256;

/// The node's value: the element name, or the text of a text node.
pub fn node_value(mem: &impl Mem, node: u32) -> Vec<u8> {
    read_string(mem, node + VALUE)
}

/// If `elem` is the block's element, apply its children to `block` and
/// return true (consumed). Each child element whose name is a known setting
/// is applied with its text child's value (an empty value when it has none);
/// a bare text child goes to [`Block::set_legacy_text`]. Invalid values are
/// ignored.
pub fn load_block<B: Block>(mem: &impl Mem, elem: u32, block: &mut B) -> bool {
    if !ieq(&node_value(mem, elem), B::NAME.as_bytes()) {
        return false;
    }
    let mut child = mem.u32(elem + FIRST_CHILD);
    for _ in 0..MAX_CHILDREN {
        if child == 0 {
            break;
        }
        match mem.u32(child + TYPE) {
            T_TEXT => block.set_legacy_text(&node_value(mem, child)),
            T_ELEMENT => {
                if let Some(idx) = B::key(&node_value(mem, child)) {
                    let first = mem.u32(child + FIRST_CHILD);
                    let value = if first != 0 && mem.u32(first + TYPE) == T_TEXT {
                        node_value(mem, first)
                    } else {
                        Vec::new()
                    };
                    let _ = block.set(idx, &value);
                }
            }
            _ => {}
        }
        child = mem.u32(child + NEXT_SIBLING);
    }
    true
}

/// Offer a section child to every block; true when one consumed it.
pub fn load_element(
    mem: &impl Mem,
    elem: u32,
    coords: &mut Coords,
    track: &mut Track,
    icons: &mut Icons,
    full: &mut Full,
) -> bool {
    load_block(mem, elem, coords)
        || load_block(mem, elem, track)
        || load_block(mem, elem, icons)
        || load_block(mem, elem, full)
}

/// Where the block is written. Handles are TinyXML node pointers on the
/// target and anything convenient in tests.
pub trait XmlSink {
    /// Append `<name/>` under `parent`; returns the new element.
    fn add_element(&mut self, parent: u32, name: &str) -> u32;
    /// Append a text node under `parent`.
    fn add_text(&mut self, parent: u32, text: &str);
}

/// Append the block with every setting, in key order, under `parent`.
pub fn write_block<B: Block>(sink: &mut impl XmlSink, parent: u32, block: &B) {
    let b = sink.add_element(parent, B::NAME);
    for (i, key) in B::KEYS.iter().enumerate() {
        let e = sink.add_element(b, key);
        sink.add_text(e, &block.format(i));
    }
}

/// Append every block of the patch under `parent` (`<global>`).
pub fn write_blocks(
    sink: &mut impl XmlSink,
    parent: u32,
    coords: &Coords,
    track: &Track,
    icons: &Icons,
    full: &Full,
) {
    write_block(sink, parent, coords);
    write_block(sink, parent, track);
    write_block(sink, parent, icons);
    write_block(sink, parent, full);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mem::FakeMem;
    use crate::settings::{KEYS, K_ENABLED};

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
        let mut t = Track::default();
        assert!(load_element(
            &b.mem,
            coords,
            &mut c,
            &mut t,
            &mut Icons::default(),
            &mut Full::default()
        ));
        assert_eq!(t, Track::default());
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
        let mut t = Track::default();
        assert!(!load_element(
            &b.mem,
            x,
            &mut c,
            &mut t,
            &mut Icons::default(),
            &mut Full::default()
        ));
        assert_eq!(c, Coords::default());
        assert_eq!(t, Track::default());
    }

    #[test]
    fn legacy_flat_value_enables() {
        let mut b = TreeBuilder::new();
        let coords = b.element("Coords");
        let t = b.text("true");
        b.append(coords, t);
        let mut c = Coords::default();
        assert!(load_block(&b.mem, coords, &mut c));
        assert!(c.enabled);
    }

    #[test]
    fn track_block_loads_and_has_no_legacy_form() {
        let mut b = TreeBuilder::new();
        let track = b.element("track");
        b.leaf(track, "Enabled", "true");
        b.leaf(track, "Color", "#80FFFF00");
        b.leaf(track, "Size", "12");
        b.leaf(track, "Font", "Arial"); // not this block's key
        let bare = b.text("true");
        b.append(track, bare);
        let mut c = Coords::default();
        let mut t = Track::default();
        assert!(load_element(
            &b.mem,
            track,
            &mut c,
            &mut t,
            &mut Icons::default(),
            &mut Full::default()
        ));
        assert_eq!(
            t,
            Track {
                enabled: true,
                color: 0x80ff_ff00,
                size: 12
            }
        );
        assert_eq!(c, Coords::default());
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
        assert!(load_block(&b.mem, coords, &mut c));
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

        let mut saved_track = Track::default();
        saved_track.set(0, b"true").unwrap();
        saved_track.set(2, b"20").unwrap();
        let mut saved_icons = Icons::default();
        saved_icons.set(0, b"true").unwrap();
        saved_icons.set(1, b"9").unwrap();

        let mut b = TreeBuilder::new();
        let global = b.element("global");
        let mut saved_full = Full::default();
        saved_full.set(0, b"150").unwrap();
        write_blocks(
            &mut b,
            global,
            &saved,
            &saved_track,
            &saved_icons,
            &saved_full,
        );

        let block = b.mem.u32(global + FIRST_CHILD);
        assert_eq!(node_value(&b.mem, block), b"Coords");
        let track_block = b.mem.u32(block + NEXT_SIBLING);
        assert_eq!(node_value(&b.mem, track_block), b"Track");
        let icons_block = b.mem.u32(track_block + NEXT_SIBLING);
        assert_eq!(node_value(&b.mem, icons_block), b"Icons");
        let full_block = b.mem.u32(icons_block + NEXT_SIBLING);
        assert_eq!(node_value(&b.mem, full_block), b"Full");
        assert_eq!(b.mem.u32(full_block + NEXT_SIBLING), 0);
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
        let mut loaded_track = Track::default();
        assert!(load_element(
            &b.mem,
            block,
            &mut loaded,
            &mut loaded_track,
            &mut Icons::default(),
            &mut Full::default()
        ));
        assert_eq!(loaded, saved);
        assert_eq!(
            loaded_track,
            Track::default(),
            "the Coords block touches nothing else"
        );
        assert!(load_element(
            &b.mem,
            track_block,
            &mut loaded,
            &mut loaded_track,
            &mut Icons::default(),
            &mut Full::default()
        ));
        assert_eq!(loaded_track, saved_track);
        let mut loaded_icons = Icons::default();
        assert!(load_element(
            &b.mem,
            icons_block,
            &mut loaded,
            &mut loaded_track,
            &mut loaded_icons,
            &mut Full::default()
        ));
        assert_eq!(loaded_icons, saved_icons);
        let mut loaded_full = Full::default();
        assert!(load_element(
            &b.mem,
            full_block,
            &mut loaded,
            &mut loaded_track,
            &mut loaded_icons,
            &mut loaded_full
        ));
        assert_eq!(loaded_full, saved_full);
    }
}
