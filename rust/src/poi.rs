//! FFXiMain's map points of interest: the home points, survival guides,
//! waypoints, maws, zone lines and floor changes the game's full-screen map
//! marks with icons. The game keeps them as per-zone resources (ids
//! `BASE_ID .. BASE_ID + 20`, one 0x280-byte page each, 32 entries of 20
//! bytes), which the map window copies into its own table when it opens and
//! filters by the displayed zone and submap (`FUN_0bed97a0` in the
//! 2026-10-22 image). The patch asks the game's resource lookup for the same
//! pages, so the list is whatever the client has: nothing to keep up to date.
//!
//! Every address is decoded from a signature on the map window's page loop
//! (`LOADER_SIG`): the ready routine (which also hands out the block holding
//! the per-kind "unlocked" bitmaps), the resource manager pointer, the lookup
//! routine, the first resource id and the data offset inside a resource. On
//! a mismatch the feature stays off. See docs/plugin-internals.md, "Map
//! points of interest".

use crate::mem::Mem;
use crate::offsets::poi::*;
use crate::sig::Pattern;

/// What the signature decodes to (absolute addresses).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoiAddrs {
    /// `thiscall(mgr, id) -> resource*` (0 when the id is unknown).
    pub lookup_fn: u32,
    /// Address of the resource manager pointer.
    pub mgr_ptr: u32,
    /// The resource id of page 0.
    pub base_id: u32,
    /// Offset of the page data pointer inside a resource object.
    pub data_off: u32,
    /// The ready routine's byte at `flag_addr`, masked with `flag_mask`,
    /// says whether the game state exists; `block` is what it returns then.
    pub flag_addr: u32,
    pub flag_mask: u8,
    pub block: u32,
}

/// Decode the loader match at `at` in `image` (loaded at `base`).
pub fn addrs_from_match(image: &[u8], base: u32, at: usize) -> Option<PoiAddrs> {
    if at + SIG_LEN > image.len() {
        return None;
    }
    let dw = |o: usize| u32::from_le_bytes([image[o], image[o + 1], image[o + 2], image[o + 3]]);
    let rel_target = |rel_at: usize, next: usize| -> Option<usize> {
        let rel = dw(at + rel_at) as i32 as i64;
        let t = (at + next) as i64 + rel;
        if t < 0 || t as usize + READY_LEN > image.len() {
            None
        } else {
            Some(t as usize)
        }
    };
    let ready = rel_target(SIG_READY_REL, SIG_READY_NEXT)?;
    let lookup = rel_target(SIG_LOOKUP_REL, SIG_LOOKUP_NEXT)?;
    let base_id = dw(at + SIG_BASE_ID);
    let mgr_ptr = dw(at + SIG_MGR);
    let data_off = dw(at + SIG_DATA);
    // the manager pointer lives inside the image; the data offset is small
    if mgr_ptr.wrapping_sub(base) as usize >= image.len() || data_off > 0x10_0000 {
        return None;
    }
    // the ready routine: mov al,[flag]; and al,mask; neg al; sbb eax,eax;
    // and eax,block; ret
    let r = &image[ready..ready + READY_LEN];
    if r[0] != READY_HEAD[0]
        || r[READY_AND] != 0x24
        || r[READY_MID_AT..READY_MID_AT + READY_MID.len()] != READY_MID
        || r[READY_RET] != 0xc3
    {
        return None;
    }
    let flag_addr = dw(ready + READY_FLAG);
    let block = dw(ready + READY_BLOCK);
    if flag_addr.wrapping_sub(base) as usize >= image.len()
        || block.wrapping_sub(base) as usize >= image.len()
    {
        return None;
    }
    Some(PoiAddrs {
        lookup_fn: base.wrapping_add(lookup as u32),
        mgr_ptr,
        base_id,
        data_off,
        flag_addr,
        flag_mask: r[READY_MASK],
        block,
    })
}

/// Find the loader in a copy of FFXiMain's image; None unless it matches
/// exactly once and decodes.
pub fn resolve(image: &[u8], base: u32) -> Option<PoiAddrs> {
    let pat = Pattern::parse(LOADER_SIG)?;
    let at = pat.find_unique(image)?;
    addrs_from_match(image, base, at)
}

/// The game-state block (with the unlocked bitmaps), or None before the
/// game state exists (what the ready routine returns).
pub fn ready_block(mem: &impl Mem, a: &PoiAddrs) -> Option<u32> {
    if mem.u8(a.flag_addr) & a.flag_mask != 0 {
        Some(a.block)
    } else {
        None
    }
}

/// The kinds the client names (its label table, `0x382190` in the
/// 2026-10-22 image, in kind order). Kinds beyond the table draw as
/// `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    HomePoint,
    Telepoint,
    SurvivalGuide,
    Waypoint,
    Beginner,
    ZoneChange,
    /// A cavernous maw (the client's "Atmos").
    Maw,
    Up,
    Down,
    /// A maw in a Shadowreign zone ("Atmos(S)").
    MawPast,
    EschanPortal,
    EtherealIngress,
    Other,
}

impl Kind {
    pub const COUNT: usize = 12;

    pub fn from_u16(k: u16) -> Kind {
        match k {
            0 => Kind::HomePoint,
            1 => Kind::Telepoint,
            2 => Kind::SurvivalGuide,
            3 => Kind::Waypoint,
            4 => Kind::Beginner,
            5 => Kind::ZoneChange,
            6 => Kind::Maw,
            7 => Kind::Up,
            8 => Kind::Down,
            9 => Kind::MawPast,
            10 => Kind::EschanPortal,
            11 => Kind::EtherealIngress,
            _ => Kind::Other,
        }
    }

    /// The client's own label for the kind.
    pub fn name(self) -> &'static str {
        match self {
            Kind::HomePoint => "Home Point",
            Kind::Telepoint => "Telepoint",
            Kind::SurvivalGuide => "Survival Guide",
            Kind::Waypoint => "Waypoint",
            Kind::Beginner => "Beginner",
            Kind::ZoneChange => "ZoneChange",
            Kind::Maw => "Atmos",
            Kind::Up => "Up",
            Kind::Down => "Down",
            Kind::MawPast => "Atmos(S)",
            Kind::EschanPortal => "Eschan Portal",
            Kind::EtherealIngress => "Ethereal Ingress",
            Kind::Other => "?",
        }
    }

    /// The map window's icon id for the kind (byte 0 of its label table
    /// entry; several kinds share an icon). None for unknown kinds.
    pub fn icon(self) -> Option<u8> {
        Some(match self {
            Kind::HomePoint | Kind::Telepoint => 0x0c,
            Kind::SurvivalGuide => 0x0d,
            Kind::ZoneChange => 0x0e,
            Kind::Maw | Kind::MawPast => 0x0f,
            Kind::Beginner => 0x10,
            Kind::Up => 0x11,
            Kind::Down => 0x12,
            Kind::Waypoint | Kind::EschanPortal | Kind::EtherealIngress => 0x13,
            Kind::Other => return None,
        })
    }

    /// Zone lines and floor changes: the exits, which a setting can hide.
    pub fn is_exit(self) -> bool {
        matches!(self, Kind::ZoneChange | Kind::Up | Kind::Down)
    }

    /// Offset of this kind's "unlocked" bitmap in the game-state block; None
    /// for kinds the game always shows as available (the map window's
    /// switch has cases 0, 1, 2, 3, 9 and 10).
    pub fn unlock_offset(self) -> Option<u32> {
        let i = match self {
            Kind::HomePoint => 0,
            Kind::Telepoint => 1,
            Kind::SurvivalGuide => 2,
            Kind::Waypoint => 3,
            Kind::MawPast => 4,
            Kind::EschanPortal => 5,
            _ => return None,
        };
        Some(UNLOCK_OFFSETS[i])
    }
}

/// The plugin's per-(zone, submap) map record: the scale and offsets of its
/// world -> map-pixel transform (docs/plugin-internals.md, `100225d0`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapRecord {
    pub scale: u8,
    pub off_x: i16,
    pub off_y: i16,
}

/// One table entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: u16,
    pub kind: u16,
    pub zone: u16,
    pub submap: u8,
    /// Bit index into the kind's unlocked bitmap.
    pub unlock: u8,
    /// World yalms * 1000, entity order (x, y).
    pub x: i32,
    pub y: i32,
}

impl Entry {
    pub fn decode(b: &[u8]) -> Option<Entry> {
        if b.len() < ENTRY_SIZE {
            return None;
        }
        let u16at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let i32at = |o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        Some(Entry {
            id: u16at(E_ID),
            kind: u16at(E_KIND),
            zone: u16at(E_ZONE),
            submap: b[E_SUBMAP],
            unlock: b[E_UNLOCK],
            x: i32at(E_X),
            y: i32at(E_Y),
        })
    }

    pub fn kind(&self) -> Kind {
        Kind::from_u16(self.kind)
    }

    /// The position in world yalms, entity order: (+4, +0xc). The window's
    /// own conversion scales x and negates y, as the plugin's transform does
    /// with those two entity fields, which is how the order was pinned.
    pub fn world(&self) -> (f32, f32) {
        (self.x as f32 * COORD_SCALE, self.y as f32 * COORD_SCALE)
    }

    /// Map pixels through the plugin's map record for the point's zone and
    /// submap: what the stock entity transform (`FUN_10022620`) computes,
    /// `x = scale * worldX / 5 - offX`, `y = -scale * worldY / 5 - offY`.
    pub fn map_px(&self, rec: &MapRecord) -> (f32, f32) {
        let (wx, wy) = self.world();
        let s = rec.scale as f32 / 5.0;
        (s * wx - rec.off_x as f32, -s * wy - rec.off_y as f32)
    }

    /// The game's availability test for the entry (`FUN_0beabc70..`): a bit
    /// in the kind's bitmap inside the game-state block. Kinds without a
    /// bitmap are always available.
    pub fn unlocked(&self, mem: &impl Mem, block: u32) -> bool {
        match self.kind().unlock_offset() {
            None => true,
            Some(off) => {
                let i = self.unlock as u32;
                let word = mem.u32(block + off + (i / 32) * 4);
                word & (1 << (i % 32)) != 0
            }
        }
    }
}

/// The entries of one page, in order, skipping empty slots (zone 0).
pub fn parse_page(bytes: &[u8]) -> Vec<Entry> {
    bytes
        .as_chunks::<ENTRY_SIZE>()
        .0
        .iter()
        .take(ENTRIES_PER_PAGE)
        .filter_map(|e| Entry::decode(e))
        .filter(|e| e.zone != 0)
        .collect()
}

/// The zone's table as fetched so far: pages arrive one at a time, as the
/// game loads the zone's resources, so a table may be incomplete for a few
/// frames (the map window polls the same way).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub zone: u16,
    /// Bit `i` set: page `i` has been copied.
    pub pages: u32,
    pub entries: Vec<Entry>,
}

impl Table {
    pub fn complete(&self) -> bool {
        self.pages == (1u32 << PAGES) - 1
    }

    /// Entries on the given submap of this zone (the game checks the zone
    /// of every entry too, so a stale page cannot leak).
    pub fn on(&self, zone: u16, submap: u32) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(move |e| e.zone == zone && e.submap as u32 == submap)
    }
}

/// Frames between fetch attempts while a zone's table is incomplete: the
/// lookup starts an asynchronous file load for a missing page and answers 0
/// until it lands (or forever, for an id the zone has no resource for), so
/// there is no point asking every frame.
pub const RETRY_FRAMES: u32 = 30;

/// Once-per-process resolution plus the current zone's table.
#[derive(Clone, Debug, Default)]
pub struct PoiState {
    pub checked: bool,
    pub addrs: Option<PoiAddrs>,
    pub table: Option<Table>,
    /// Frames to wait before the next fetch of missing pages.
    pub retry_in: u32,
}

impl PoiState {
    /// Resolve from `image` (FFXiMain's live bytes at `base`) the first
    /// time; later calls do nothing.
    pub fn init(&mut self, base: u32, image: impl FnOnce() -> Vec<u8>) {
        if self.checked {
            return;
        }
        self.checked = true;
        self.addrs = resolve(&image(), base);
    }

    /// Bring the table for `zone` up to date: start over on a zone change,
    /// then fetch every page not yet copied. `lookup(id)` is the game's
    /// resource lookup (0 = not available yet). Returns the table, or None
    /// when the feature is unresolved or the game state does not exist.
    pub fn refresh(
        &mut self,
        mem: &impl Mem,
        zone: u16,
        mut lookup: impl FnMut(u32) -> u32,
    ) -> Option<&Table> {
        let a = self.addrs?;
        ready_block(mem, &a)?;
        if self.table.as_ref().is_none_or(|t| t.zone != zone) {
            self.table = Some(Table {
                zone,
                ..Table::default()
            });
            self.retry_in = 0;
        }
        let t = self.table.as_mut()?;
        if !t.complete() && self.retry_in > 0 {
            self.retry_in -= 1;
        } else if !t.complete() {
            self.retry_in = RETRY_FRAMES;
            let mut page = [0u8; PAGE_SIZE];
            for i in 0..PAGES {
                if t.pages & (1 << i) != 0 {
                    continue;
                }
                let res = lookup(a.base_id + i);
                if res == 0 {
                    continue;
                }
                let data = mem.u32(res.wrapping_add(a.data_off));
                if data == 0 {
                    continue;
                }
                if !mem.read(data, &mut page) {
                    continue;
                }
                t.entries.extend(parse_page(&page));
                t.pages |= 1 << i;
            }
        }
        Some(t)
    }

    pub fn block(&self, mem: &impl Mem) -> Option<u32> {
        ready_block(mem, self.addrs.as_ref()?)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mem::FakeMem;

    /// The 2026-10-22 image, base 0x0bce0000: the loader bytes at RVA
    /// 0x1f9437 and the ready routine at RVA 0x99210.
    pub const BASE: u32 = 0x0bce_0000;
    pub const LOADER_RVA: usize = 0x1f9437;
    pub const READY_RVA: usize = 0x99210;
    pub const LOADER: [u8; 94] = [
        0x8b, 0x83, 0xbc, 0x06, 0x00, 0x00, 0x85, 0xc0, 0x0f, 0x84, 0xbc, 0x00, 0x00, 0x00, 0xe8,
        0xc6, 0xfd, 0xe9, 0xff, 0x85, 0xc0, 0x0f, 0x84, 0xaf, 0x00, 0x00, 0x00, 0x8b, 0x83, 0xb8,
        0x06, 0x00, 0x00, 0x33, 0xc9, 0x33, 0xf6, 0x89, 0x44, 0x24, 0x18, 0x89, 0x4c, 0x24, 0x10,
        0x89, 0x74, 0x24, 0x14, 0x8b, 0x83, 0xb8, 0x06, 0x00, 0x00, 0xbd, 0x01, 0x00, 0x00, 0x00,
        0xd3, 0xe5, 0x85, 0xc5, 0x75, 0x47, 0x81, 0xc1, 0x00, 0xf6, 0x00, 0x00, 0x51, 0x8b, 0x0d,
        0x08, 0x18, 0x30, 0x0c, 0xe8, 0x55, 0x25, 0xf6, 0xff, 0x85, 0xc0, 0x74, 0x72, 0x8b, 0x80,
        0x80, 0x15, 0x00, 0x00,
    ];
    pub const READY: [u8; 17] = [
        0xa0, 0x24, 0x58, 0x16, 0x0c, 0x24, 0x08, 0xf6, 0xd8, 0x1b, 0xc0, 0x25, 0xc4, 0x58, 0x16,
        0x0c, 0xc3,
    ];

    /// A fake image with both routines where the real ones are.
    pub fn image() -> Vec<u8> {
        let mut img = vec![0u8; 0x700000];
        img[LOADER_RVA..LOADER_RVA + LOADER.len()].copy_from_slice(&LOADER);
        img[READY_RVA..READY_RVA + READY.len()].copy_from_slice(&READY);
        img
    }

    pub fn real_addrs() -> PoiAddrs {
        PoiAddrs {
            lookup_fn: 0x0be3_b9e0,
            mgr_ptr: 0x0c30_1808,
            base_id: 0xf600,
            data_off: 0x1580,
            flag_addr: 0x0c16_5824,
            flag_mask: 8,
            block: 0x0c16_58c4,
        }
    }

    #[test]
    fn decodes_the_real_match() {
        let img = image();
        assert_eq!(resolve(&img, BASE), Some(real_addrs()));
        assert_eq!(LOADER.len(), SIG_LEN);
        assert_eq!(Pattern::parse(LOADER_SIG).unwrap().len(), SIG_LEN);
    }

    #[test]
    fn rejects_damaged_matches() {
        let mut img = image();
        img[READY_RVA + READY_RET] = 0x90; // not the ready routine we know
        assert_eq!(resolve(&img, BASE), None);
        let mut img = image();
        img[LOADER_RVA + SIG_DATA + 3] = 0x7f; // absurd data offset
        assert_eq!(resolve(&img, BASE), None);
        let mut img = image();
        img[LOADER_RVA + SIG_MGR + 3] = 0x7f; // manager pointer outside the image
        assert_eq!(resolve(&img, BASE), None);
        let mut img = image();
        img[0x300000..0x300000 + LOADER.len()].copy_from_slice(&LOADER); // ambiguous
        assert_eq!(resolve(&img, BASE), None);
        assert_eq!(resolve(&[], BASE), None);
    }

    fn entry_bytes(
        id: u16,
        kind: u16,
        zone: u16,
        submap: u8,
        unlock: u8,
        x: i32,
        y: i32,
    ) -> [u8; 20] {
        let mut b = [0u8; 20];
        b[0..2].copy_from_slice(&id.to_le_bytes());
        b[2..4].copy_from_slice(&kind.to_le_bytes());
        b[4..6].copy_from_slice(&zone.to_le_bytes());
        b[6] = submap;
        b[7] = unlock;
        b[8..12].copy_from_slice(&x.to_le_bytes());
        b[12..16].copy_from_slice(&y.to_le_bytes());
        b
    }

    #[test]
    fn entries_decode_and_scale() {
        let e = Entry::decode(&entry_bytes(7, 2, 230, 1, 5, 300_500, -12_000)).unwrap();
        assert_eq!(
            e,
            Entry {
                id: 7,
                kind: 2,
                zone: 230,
                submap: 1,
                unlock: 5,
                x: 300_500,
                y: -12_000
            }
        );
        assert_eq!(e.kind(), Kind::SurvivalGuide);
        let (x, y) = e.world();
        assert!((x - 300.5).abs() < 1e-3 && (y + 12.0).abs() < 1e-3);
        // scale 10 -> 2 px per yalm; offsets subtracted; y flipped
        let rec = MapRecord {
            scale: 10,
            off_x: -100,
            off_y: -200,
        };
        let (mx, my) = e.map_px(&rec);
        assert!((mx - 701.0).abs() < 1e-3 && (my - 224.0).abs() < 1e-3);
        assert_eq!(Entry::decode(&[0; 19]), None);
        assert_eq!(Kind::from_u16(99), Kind::Other);
        assert_eq!(Kind::from_u16(6).name(), "Atmos");
        assert!(Kind::Up.is_exit() && Kind::ZoneChange.is_exit() && !Kind::Maw.is_exit());
        assert_eq!(Kind::HomePoint.icon(), Some(0x0c));
        assert_eq!(Kind::EtherealIngress.icon(), Some(0x13));
        assert_eq!(Kind::Other.icon(), None);
    }

    #[test]
    fn pages_skip_empty_slots_and_stop_at_32() {
        let mut page = vec![0u8; PAGE_SIZE + ENTRY_SIZE];
        page[..20].copy_from_slice(&entry_bytes(1, 0, 100, 0, 0, 1000, 2000));
        page[40..60].copy_from_slice(&entry_bytes(2, 3, 100, 2, 0, 3000, 4000));
        page[PAGE_SIZE..].copy_from_slice(&entry_bytes(9, 0, 100, 0, 0, 0, 0)); // 33rd: ignored
        let v = parse_page(&page);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].id, v[1].id), (1, 2));
        assert!(parse_page(&[]).is_empty());
    }

    #[test]
    fn unlocked_reads_the_kinds_bitmap() {
        let mut m = FakeMem::new();
        let block = m.alloc(0x100);
        // home point 37 -> dword 1 of the +0 bitmap, bit 5
        m.put_u32(block + 4, 1 << 5);
        // survival guide 3 -> +0x10, bit 3
        m.put_u32(block + 0x10, 1 << 3);
        let hp = Entry::decode(&entry_bytes(0, 0, 1, 0, 37, 0, 0)).unwrap();
        let hp2 = Entry::decode(&entry_bytes(0, 0, 1, 0, 36, 0, 0)).unwrap();
        let sg = Entry::decode(&entry_bytes(0, 2, 1, 0, 3, 0, 0)).unwrap();
        let maw = Entry::decode(&entry_bytes(0, 6, 1, 0, 200, 0, 0)).unwrap();
        assert!(hp.unlocked(&m, block));
        assert!(!hp2.unlocked(&m, block));
        assert!(sg.unlocked(&m, block));
        assert!(maw.unlocked(&m, block), "no bitmap: always available");
        assert_eq!(Kind::Telepoint.unlock_offset(), Some(0x30));
        assert_eq!(Kind::Waypoint.unlock_offset(), Some(0x20));
        assert_eq!(Kind::MawPast.unlock_offset(), Some(0x34));
        assert_eq!(Kind::EschanPortal.unlock_offset(), Some(0x38));
        assert_eq!(Kind::Beginner.unlock_offset(), None);
        assert_eq!(Kind::ZoneChange.unlock_offset(), None);
    }

    /// A resource manager with pages for `zone` behind `lookup`.
    fn world(zone: u16) -> (FakeMem, PoiAddrs, Vec<u32>) {
        let mut m = FakeMem::new();
        let a = real_addrs();
        m.map(a.flag_addr, 1);
        m.map(a.block, 0x100);
        let mut resources = Vec::new();
        for i in 0..PAGES {
            let res = m.alloc(0x1600);
            let data = m.alloc(PAGE_SIZE);
            m.put_u32(res + a.data_off, data);
            let e = entry_bytes(
                i as u16,
                (i % 12) as u16,
                zone,
                (i % 2) as u8,
                0,
                1000 * i as i32,
                500,
            );
            m.write(data, &e);
            resources.push(res);
        }
        (m, a, resources)
    }

    #[test]
    fn refresh_waits_for_the_game_state_and_collects_pages() {
        let (mut m, a, res) = world(230);
        let mut st = PoiState {
            checked: true,
            addrs: Some(a),
            ..PoiState::default()
        };
        let mut calls = 0;
        assert!(
            st.refresh(&m, 230, |_| {
                calls += 1;
                0
            })
            .is_none(),
            "flag clear: no state"
        );
        assert_eq!(calls, 0);
        m.put_u8(a.flag_addr, 0x08);
        // pages 0..5 ready, the rest not yet
        let t = st
            .refresh(&m, 230, |id| {
                calls += 1;
                let i = (id - a.base_id) as usize;
                if i < 5 {
                    res[i]
                } else {
                    0
                }
            })
            .unwrap()
            .clone();
        assert_eq!(calls, 20);
        assert_eq!(t.pages, 0x1f);
        assert!(!t.complete());
        assert_eq!(t.entries.len(), 5);
        // the next frames do not ask again until the retry interval is up
        calls = 0;
        for _ in 0..RETRY_FRAMES {
            st.refresh(&m, 230, |_| {
                calls += 1;
                0
            })
            .unwrap();
        }
        assert_eq!(calls, 0);
        // the rest arrive; only the missing pages are asked for
        let t = st
            .refresh(&m, 230, |id| {
                calls += 1;
                res[(id - a.base_id) as usize]
            })
            .unwrap()
            .clone();
        assert_eq!(calls, 15);
        assert!(t.complete());
        assert_eq!(t.entries.len(), 20);
        // complete: no more lookups
        calls = 0;
        st.refresh(&m, 230, |_| {
            calls += 1;
            0
        })
        .unwrap();
        assert_eq!(calls, 0);
        // submap filter
        let on0: Vec<u16> = t.on(230, 0).map(|e| e.id).collect();
        assert_eq!(on0, (0..20).filter(|i| i % 2 == 0).collect::<Vec<_>>());
        assert_eq!(t.on(231, 0).count(), 0);
        // a zone change starts over, asking at once
        calls = 0;
        let t = st
            .refresh(&m, 231, |_| {
                calls += 1;
                0
            })
            .unwrap();
        assert_eq!(t.zone, 231);
        assert_eq!(t.pages, 0);
        assert!(t.entries.is_empty());
        assert_eq!(calls, 20);
    }

    #[test]
    fn unresolved_state_does_nothing() {
        let mut st = PoiState::default();
        st.init(BASE, Vec::new);
        assert!(st.checked && st.addrs.is_none());
        assert!(st.refresh(&FakeMem::new(), 1, |_| 0).is_none());
        let mut st = PoiState::default();
        let mut calls = 0;
        st.init(BASE, || {
            calls += 1;
            image()
        });
        st.init(BASE, || {
            calls += 1;
            Vec::new()
        });
        assert_eq!(calls, 1);
        assert_eq!(st.addrs, Some(real_addrs()));
    }
}
