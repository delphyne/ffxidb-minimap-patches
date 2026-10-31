//! The game's own icon art for the map points of interest, borrowed from the
//! client's UI sprites at run time: no extraction, no decoding.
//!
//! The map window draws an icon id through a *part* (a group of sprites) it
//! picked out of a global sprite group when it opened: `part =
//! group[index_table[icon]]`. Each sprite names its texture (resolved
//! lazily through the client's texture list) and holds four textured
//! vertices whose UVs select the icon on the sheet, plus the quad's corner
//! offsets. The group and the texture list exist independently of the map
//! window, so the icons can be drawn with the map closed.
//!
//! Two signatures find everything (`offsets::sprites`): the view's part
//! setup (group number, the accessor whose table holds the group, the icon
//! index table) and the sprite draw prologue (the texture manager pointer).
//! See docs/plugin-internals.md, "Map icon art".

use std::collections::HashMap;

use crate::mem::Mem;
use crate::offsets::sprites::*;
use crate::sig::Pattern;

/// What the signatures decode to (absolute addresses).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteAddrs {
    /// `parts_of_group`'s table: entry `group` points at a struct whose
    /// first dword is the array of part pointers.
    pub groups_table: u32,
    pub group: u32,
    /// `index_count` i16 part indices, one per icon id.
    pub index_table: u32,
    pub index_count: u32,
    /// Address of the texture manager pointer.
    pub tex_mgr_ptr: u32,
}

fn dw(image: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([image[o], image[o + 1], image[o + 2], image[o + 3]])
}

fn in_image(image: &[u8], base: u32, va: u32) -> bool {
    (va.wrapping_sub(base) as usize) < image.len()
}

/// Decode the view setup at `at` and the accessor it calls.
pub fn addrs_from_setup(
    image: &[u8],
    base: u32,
    at: usize,
    tex_mgr_ptr: u32,
) -> Option<SpriteAddrs> {
    if at + VS_LEN > image.len() {
        return None;
    }
    let group = image[at + VS_GROUP] as u32;
    let rel = dw(image, at + VS_CALL_REL) as i32 as i64;
    let accessor = (at + VS_CALL_NEXT) as i64 + rel;
    if accessor < 0 || accessor as usize + AC_LEN > image.len() {
        return None;
    }
    let a = accessor as usize;
    if image[a..a + ACCESSOR_HEAD.len()] != ACCESSOR_HEAD || image[a + AC_RET] != 0xc3 {
        return None;
    }
    if group >= image[a + AC_GROUPS] as u32 {
        return None;
    }
    let groups_table = dw(image, a + AC_TABLE);
    let index_table = dw(image, at + VS_INDEX_TABLE);
    let index_end = dw(image, at + VS_INDEX_END);
    let count = u16::from_le_bytes([image[at + VS_COUNT], image[at + VS_COUNT + 1]]) as u32;
    if !in_image(image, base, groups_table)
        || !in_image(image, base, index_table)
        || index_end <= index_table
        || (index_end - index_table) != count * 2
        || !in_image(image, base, tex_mgr_ptr)
    {
        return None;
    }
    Some(SpriteAddrs {
        groups_table,
        group,
        index_table,
        index_count: count,
        tex_mgr_ptr,
    })
}

/// Find both signatures in a copy of FFXiMain's image; None unless each
/// matches exactly once and decodes.
pub fn resolve(image: &[u8], base: u32) -> Option<SpriteAddrs> {
    let draw = Pattern::parse(SPRITE_DRAW_SIG)?.find_unique(image)?;
    if image[draw + SD_NODE_OFF] as u32 != SPRITE_NODE
        || image[draw + SD_NAME_OFF] as u32 != SPRITE_NAME
    {
        return None;
    }
    let tex_mgr_ptr = dw(image, draw + SD_TEX_MGR);
    let setup = Pattern::parse(VIEW_SETUP_SIG)?.find_unique(image)?;
    addrs_from_setup(image, base, setup, tex_mgr_ptr)
}

/// One textured quad of an icon: the texture (0 while unresolved), corner
/// offsets in part units, and texture coordinates, in the game's strip
/// order (v0, v1, v2, v3).
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteQuad {
    pub name: [u8; NAME_LEN],
    /// The texture node in the client's list, 0 until found.
    pub node: u32,
    pub texture: u32,
    pub corners: [(f32, f32); 4],
    pub uv: [(f32, f32); 4],
}

/// An icon's art: the part's extent box and its sprites.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IconArt {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub quads: Vec<SpriteQuad>,
}

impl IconArt {
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    /// The centre of the extent box, which the game's draw centres on the
    /// element position.
    pub fn center(&self) -> (f32, f32) {
        ((self.x0 + self.x1) * 0.5, (self.y0 + self.y1) * 0.5)
    }
}

/// Lower-case ASCII in place, as the client's `strlwr` does to the name.
pub fn lower16(name: &mut [u8; NAME_LEN]) {
    for b in name.iter_mut() {
        if b.is_ascii_uppercase() {
            *b = b.to_ascii_lowercase();
        }
        if *b == 0 {
            break;
        }
    }
}

/// The part (sprite group) object for an icon id, or None.
pub fn part_of_icon(mem: &impl Mem, a: &SpriteAddrs, icon: u8) -> Option<u32> {
    if icon as u32 >= a.index_count {
        return None;
    }
    let idx = mem.u16(a.index_table + icon as u32 * 2) as i16;
    if idx < 0 {
        return None;
    }
    let group = mem.u32(a.groups_table + a.group * 4);
    if group == 0 {
        return None;
    }
    let arr = mem.u32(group);
    if arr == 0 {
        return None;
    }
    let part = mem.u32(arr + idx as u32 * 4);
    if part == 0 {
        None
    } else {
        Some(part)
    }
}

/// Read a part's extent and sprites; None when it does not look like one.
pub fn read_part(mem: &impl Mem, part: u32) -> Option<IconArt> {
    let count = mem.i32(part + PART_COUNT);
    if !(1..=MAX_SPRITES as i32).contains(&count) {
        return None;
    }
    let ext = |o: u32| mem.u16(part + o) as i16 as f32;
    let mut art = IconArt {
        x0: ext(PART_X0),
        x1: ext(PART_X1),
        y0: ext(PART_Y0),
        y1: ext(PART_Y1),
        quads: Vec::new(),
    };
    if !(art.x1 > art.x0 && art.y1 > art.y0 && art.width() <= 1024.0 && art.height() <= 1024.0) {
        return None;
    }
    let mut node = mem.u32(part + PART_LIST);
    let mut visited = 0;
    while node != 0 && visited < MAX_SPRITES * 2 {
        visited += 1;
        if mem.u8(node + NODE_DEAD) == 0 {
            let sprite = mem.u32(node + NODE_ITEM);
            if sprite != 0 {
                art.quads.push(read_sprite(mem, sprite)?);
            }
        }
        node = mem.u32(node + NODE_NEXT);
    }
    if art.quads.is_empty() {
        return None;
    }
    Some(art)
}

fn read_sprite(mem: &impl Mem, sprite: u32) -> Option<SpriteQuad> {
    let mut name = [0u8; NAME_LEN];
    mem.read(sprite + SPRITE_NAME, &mut name);
    if name[0] == 0 || !name.iter().all(|&b| b == 0 || (0x20..0x7f).contains(&b)) {
        return None;
    }
    lower16(&mut name);
    let mut corners = [(0.0, 0.0); 4];
    let mut uv = [(0.0, 0.0); 4];
    for i in 0..4 {
        let v = sprite + SPRITE_VERTS + i as u32 * VERT_STRIDE;
        uv[i] = (mem.f32(v + VERT_U), mem.f32(v + VERT_V));
        if !(uv[i].0.is_finite()
            && uv[i].1.is_finite()
            && (-1.0..=2.0).contains(&uv[i].0)
            && (-1.0..=2.0).contains(&uv[i].1))
        {
            return None;
        }
        corners[i] = (
            mem.u16(sprite + SPRITE_XS + i as u32 * 2) as i16 as f32,
            mem.u16(sprite + SPRITE_YS + i as u32 * 2) as i16 as f32,
        );
    }
    Some(SpriteQuad {
        name,
        node: mem.u32(sprite + SPRITE_NODE),
        texture: 0,
        corners,
        uv,
    })
}

/// Find a texture node by its (lower-cased) name in the client's list.
pub fn find_texture_node(mem: &impl Mem, a: &SpriteAddrs, name: &[u8; NAME_LEN]) -> Option<u32> {
    let mgr = mem.u32(a.tex_mgr_ptr);
    if mgr == 0 {
        return None;
    }
    let mut node = mem.u32(mgr + TEX_LIST_HEAD);
    let mut seen = 0;
    while node != 0 && seen < MAX_TEXTURES {
        seen += 1;
        if mem.u32(node + TEX_FLAGS) & TEX_DEAD_BIT == 0 {
            let mut n = [0u8; NAME_LEN];
            mem.read(node + TEX_NAME, &mut n);
            if &n == name {
                return Some(node);
            }
        }
        node = mem.u32(node + TEX_NEXT);
    }
    None
}

/// The Direct3D texture of a live node (0 when the node is dead or empty).
pub fn node_texture(mem: &impl Mem, node: u32) -> u32 {
    if node == 0 || mem.u32(node + TEX_FLAGS) & TEX_DEAD_BIT != 0 {
        return 0;
    }
    let t = mem.u32(node + TEX_TEXTURE);
    if t != 0 {
        t
    } else {
        mem.u32(node + TEX_TEXTURE_ALT)
    }
}

/// Once-per-process resolution plus the parts read so far (per icon id;
/// `None` records an icon the client has no part for).
#[derive(Clone, Debug, Default)]
pub struct SpriteState {
    pub checked: bool,
    pub addrs: Option<SpriteAddrs>,
    pub icons: HashMap<u8, Option<IconArt>>,
}

impl SpriteState {
    pub fn init(&mut self, base: u32, image: impl FnOnce() -> Vec<u8>) {
        if self.checked {
            return;
        }
        self.checked = true;
        self.addrs = resolve(&image(), base);
    }

    /// The art for an icon with its textures resolved for this frame: the
    /// part is read once; a quad's texture node is looked up by name when
    /// missing or dead, and its texture read every time.
    pub fn art(&mut self, mem: &impl Mem, icon: u8) -> Option<IconArt> {
        let a = self.addrs?;
        let entry = self
            .icons
            .entry(icon)
            .or_insert_with(|| part_of_icon(mem, &a, icon).and_then(|p| read_part(mem, p)));
        let art = entry.as_mut()?;
        for q in art.quads.iter_mut() {
            let mut t = node_texture(mem, q.node);
            if t == 0 {
                q.node = find_texture_node(mem, &a, &q.name).unwrap_or(0);
                t = node_texture(mem, q.node);
            }
            q.texture = t;
        }
        if art.quads.iter().all(|q| q.texture == 0) {
            return None;
        }
        Some(art.clone())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mem::FakeMem;

    pub const BASE: u32 = 0x0bce_0000;
    pub const SETUP_RVA: usize = 0x1f8549;
    pub const ACCESSOR_RVA: usize = 0x1c8c30;
    pub const DRAW_RVA: usize = 0x11e980;
    pub const SETUP: [u8; 63] = [
        0x6a, 0x02, 0xe8, 0xe0, 0x06, 0xfd, 0xff, 0x8d, 0xbe, 0x14, 0x01, 0x00, 0x00, 0x83, 0xc4,
        0x04, 0xb9, 0x4c, 0x21, 0x06, 0x0c, 0x8b, 0xd7, 0x0f, 0xbf, 0x19, 0x8b, 0x28, 0x83, 0xc1,
        0x02, 0x83, 0xc2, 0x04, 0x81, 0xf9, 0x74, 0x21, 0x06, 0x0c, 0x8b, 0x5c, 0x9d, 0x00, 0x89,
        0x5a, 0xfc, 0x7c, 0xe6, 0x6a, 0x02, 0x89, 0xbe, 0x84, 0x00, 0x00, 0x00, 0x66, 0xc7, 0x46,
        0x74, 0x14, 0x00,
    ];
    pub const ACCESSOR: [u8; 24] = [
        0x8b, 0x44, 0x24, 0x04, 0x85, 0xc0, 0x7c, 0x0d, 0x83, 0xf8, 0x12, 0x7d, 0x08, 0x8b, 0x04,
        0x85, 0x50, 0x2e, 0x34, 0x0c, 0xc3, 0x33, 0xc0, 0xc3,
    ];
    pub const DRAW: [u8; 57] = [
        0x83, 0xec, 0x44, 0x56, 0x57, 0x8b, 0xf9, 0x8b, 0x47, 0x4c, 0x85, 0xc0, 0x75, 0x33, 0x8d,
        0x77, 0x32, 0x56, 0xe8, 0x51, 0x71, 0x1f, 0x00, 0x83, 0xc4, 0x04, 0x8d, 0x4c, 0x24, 0x0c,
        0x56, 0xe8, 0x6c, 0xae, 0xf1, 0xff, 0x8b, 0x0d, 0x70, 0xb9, 0x15, 0x0c, 0x8d, 0x44, 0x24,
        0x0c, 0x50, 0xe8, 0xcc, 0xc2, 0xf1, 0xff, 0x85, 0xc0, 0x89, 0x47, 0x4c,
    ];

    pub fn image() -> Vec<u8> {
        let mut img = vec![0u8; 0x700000];
        img[SETUP_RVA..SETUP_RVA + SETUP.len()].copy_from_slice(&SETUP);
        img[ACCESSOR_RVA..ACCESSOR_RVA + ACCESSOR.len()].copy_from_slice(&ACCESSOR);
        img[DRAW_RVA..DRAW_RVA + DRAW.len()].copy_from_slice(&DRAW);
        img
    }

    pub fn real_addrs() -> SpriteAddrs {
        SpriteAddrs {
            groups_table: 0x0c34_2e50,
            group: 2,
            index_table: 0x0c06_214c,
            index_count: 20,
            tex_mgr_ptr: 0x0c15_b970,
        }
    }

    #[test]
    fn decodes_the_real_match() {
        assert_eq!(resolve(&image(), BASE), Some(real_addrs()));
        assert_eq!(SETUP.len(), VS_LEN);
        assert_eq!(Pattern::parse(VIEW_SETUP_SIG).unwrap().len(), VS_LEN);
        assert_eq!(DRAW.len(), SD_LEN);
        assert_eq!(Pattern::parse(SPRITE_DRAW_SIG).unwrap().len(), SD_LEN);
    }

    #[test]
    fn rejects_damaged_matches() {
        let mut img = image();
        img[ACCESSOR_RVA + AC_RET] = 0x90;
        assert_eq!(resolve(&img, BASE), None, "accessor shape");
        let mut img = image();
        img[SETUP_RVA + VS_COUNT] = 0x13; // count disagrees with the table bounds
        assert_eq!(resolve(&img, BASE), None);
        let mut img = image();
        img[DRAW_RVA + SD_NODE_OFF] = 0x48; // another field layout
        assert_eq!(resolve(&img, BASE), None);
        let mut img = image();
        img[0x400000..0x400000 + DRAW.len()].copy_from_slice(&DRAW); // ambiguous
        assert_eq!(resolve(&img, BASE), None);
    }

    /// A client with a group of parts, an index table and a texture list.
    /// Icon 1 has a two-sprite part; icon 0 a part with a dead sprite only.
    pub struct World {
        pub mem: FakeMem,
        pub a: SpriteAddrs,
        pub tex_a: u32,
        pub tex_b: u32,
        pub node_a: u32,
    }

    fn put_i16(m: &mut FakeMem, addr: u32, v: i16) {
        m.write(addr, &v.to_le_bytes());
    }

    fn sprite(m: &mut FakeMem, name: &[u8], corners: [(i16, i16); 4], uv0: f32) -> u32 {
        let s = m.alloc(0xd0);
        let mut n = [0u8; NAME_LEN];
        n[..name.len()].copy_from_slice(name);
        m.write(s + SPRITE_NAME, &n);
        for (i, c) in corners.iter().enumerate() {
            put_i16(m, s + SPRITE_XS + i as u32 * 2, c.0);
            put_i16(m, s + SPRITE_YS + i as u32 * 2, c.1);
            let v = s + SPRITE_VERTS + i as u32 * VERT_STRIDE;
            m.put_f32(v + VERT_U, uv0 + i as f32 * 0.01);
            m.put_f32(v + VERT_V, 0.5);
        }
        s
    }

    fn list(m: &mut FakeMem, items: &[(u32, bool)]) -> u32 {
        let mut head = 0;
        for &(item, dead) in items.iter().rev() {
            let n = m.alloc(0x18);
            m.put_u32(n + NODE_NEXT, head);
            m.put_u32(n + NODE_ITEM, item);
            m.put_u8(n + NODE_DEAD, dead as u8);
            head = n;
        }
        head
    }

    fn part(m: &mut FakeMem, ext: (i16, i16, i16, i16), items: &[(u32, bool)]) -> u32 {
        let p = m.alloc(0x40);
        put_i16(m, p + PART_X0, ext.0);
        put_i16(m, p + PART_X1, ext.1);
        put_i16(m, p + PART_Y0, ext.2);
        put_i16(m, p + PART_Y1, ext.3);
        m.put_u32(p + PART_COUNT, items.len() as u32);
        let l = list(m, items);
        m.put_u32(p + PART_LIST, l);
        p
    }

    fn tex_node(m: &mut FakeMem, name: &[u8], texture: u32, dead: bool, next: u32) -> u32 {
        let n = m.alloc(0x48);
        let mut nm = [0u8; NAME_LEN];
        nm[..name.len()].copy_from_slice(name);
        m.write(n + TEX_NAME, &nm);
        m.put_u32(n + TEX_FLAGS, if dead { TEX_DEAD_BIT } else { 0 });
        m.put_u32(n + TEX_NEXT, next);
        m.put_u32(n + TEX_TEXTURE, texture);
        n
    }

    pub fn world() -> World {
        let mut m = FakeMem::new();
        let a = SpriteAddrs {
            groups_table: m.alloc(0x48),
            group: 2,
            index_table: m.alloc(40),
            index_count: 20,
            tex_mgr_ptr: m.alloc(4),
        };
        // sprites: names in the client's mixed case
        let s_dead = sprite(&mut m, b"Dead", [(0, 0), (8, 0), (0, 8), (8, 8)], 0.0);
        let s1 = sprite(
            &mut m,
            b"MenuIcon",
            [(0, 0), (16, 0), (0, 16), (16, 16)],
            0.25,
        );
        let s2 = sprite(
            &mut m,
            b"Overlay2",
            [(4, 4), (12, 4), (4, 12), (12, 12)],
            0.5,
        );
        let p0 = part(&mut m, (0, 8, 0, 8), &[(s_dead, true)]);
        let p1 = part(&mut m, (0, 16, 0, 16), &[(s1, false), (s2, false)]);
        // group 2: array of parts; icon 0 -> part index 5, icon 1 -> index 7
        let arr = m.alloc(0x40);
        m.put_u32(arr + 5 * 4, p0);
        m.put_u32(arr + 7 * 4, p1);
        let group = m.alloc(8);
        m.put_u32(group, arr);
        m.put_u32(a.groups_table + 2 * 4, group);
        put_i16(&mut m, a.index_table, 5);
        put_i16(&mut m, a.index_table + 2, 7);
        put_i16(&mut m, a.index_table + 4, -1);
        // textures: a dead "menuicon" first, then the live ones
        let tex_a = 0x1234_5670;
        let tex_b = 0x1234_5680;
        let nb = tex_node(&mut m, b"overlay2", tex_b, false, 0);
        let na = tex_node(&mut m, b"menuicon", tex_a, false, nb);
        let nd = tex_node(&mut m, b"menuicon", 0xdead, true, na);
        let mgr = m.alloc(0x10);
        m.put_u32(mgr + TEX_LIST_HEAD, nd);
        m.put_u32(a.tex_mgr_ptr, mgr);
        World {
            mem: m,
            a,
            tex_a,
            tex_b,
            node_a: na,
        }
    }

    #[test]
    fn parts_are_found_through_the_index_and_group() {
        let w = world();
        assert!(part_of_icon(&w.mem, &w.a, 1).is_some());
        assert_eq!(part_of_icon(&w.mem, &w.a, 2), None, "index -1");
        assert_eq!(part_of_icon(&w.mem, &w.a, 3), None, "no index entry");
        assert_eq!(part_of_icon(&w.mem, &w.a, 20), None, "beyond the table");
        let p = part_of_icon(&w.mem, &w.a, 1).unwrap();
        let art = read_part(&w.mem, p).unwrap();
        assert_eq!((art.width(), art.height()), (16.0, 16.0));
        assert_eq!(art.center(), (8.0, 8.0));
        assert_eq!(art.quads.len(), 2);
        assert_eq!(&art.quads[0].name[..8], b"menuicon", "lower-cased");
        assert_eq!(art.quads[0].corners[3], (16.0, 16.0));
        assert!((art.quads[1].uv[2].0 - 0.52).abs() < 1e-6);
        // a part with only dead sprites is no art
        let p0 = part_of_icon(&w.mem, &w.a, 0).unwrap();
        assert_eq!(read_part(&w.mem, p0), None);
    }

    #[test]
    fn textures_resolve_by_name_skipping_dead_nodes() {
        let mut w = world();
        let mut name = [0u8; NAME_LEN];
        name[..8].copy_from_slice(b"menuicon");
        let n = find_texture_node(&w.mem, &w.a, &name).unwrap();
        assert_eq!(n, w.node_a, "the dead node of the same name is skipped");
        assert_eq!(node_texture(&w.mem, n), w.tex_a);
        name[..8].copy_from_slice(b"nothere!");
        assert_eq!(find_texture_node(&w.mem, &w.a, &name), None);
        // alternate texture slot
        w.mem.put_u32(w.node_a + TEX_TEXTURE, 0);
        w.mem.put_u32(w.node_a + TEX_TEXTURE_ALT, 77);
        assert_eq!(node_texture(&w.mem, w.node_a), 77);
        assert_eq!(node_texture(&w.mem, 0), 0);
    }

    #[test]
    fn state_caches_parts_and_refreshes_textures() {
        let mut w = world();
        let mut st = SpriteState {
            checked: true,
            addrs: Some(w.a),
            icons: HashMap::new(),
        };
        let art = st.art(&w.mem, 1).unwrap();
        assert_eq!(art.quads[0].texture, w.tex_a);
        assert_eq!(art.quads[1].texture, w.tex_b);
        assert_eq!(st.art(&w.mem, 0), None);
        assert_eq!(st.art(&w.mem, 9), None);
        assert_eq!(st.icons.len(), 3, "misses are remembered too");
        // the texture is re-read each time; a dead node is looked up again
        w.mem.put_u32(w.node_a + TEX_FLAGS, TEX_DEAD_BIT);
        let art = st.art(&w.mem, 1).unwrap();
        assert_eq!(art.quads[0].texture, 0, "no live node of that name now");
        assert_eq!(art.quads[1].texture, w.tex_b);
        w.mem.put_u32(w.node_a + TEX_FLAGS, 0);
        w.mem.put_u32(w.node_a + TEX_TEXTURE, 99);
        assert_eq!(st.art(&w.mem, 1).unwrap().quads[0].texture, 99);
        // nothing resolved at all: no art
        let mut none = SpriteState::default();
        none.init(BASE, Vec::new);
        assert!(none.checked && none.addrs.is_none());
        assert_eq!(none.art(&w.mem, 1), None);
    }

    #[test]
    fn lower16_stops_at_the_terminator() {
        let mut n = *b"AbC\0XYZ\0\0\0\0\0\0\0\0\0";
        lower16(&mut n);
        assert_eq!(&n[..7], b"abc\0XYZ");
    }
}
