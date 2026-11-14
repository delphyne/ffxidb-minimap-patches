//! Reverse-engineering aids behind `//ffxidb coords debug|mem|find|ptrs|dumpimg`,
//! `//ffxidb track debug` and `//ffxidb stock`.
//! Nothing here is needed for the features; it is kept because finding the
//! game's map view state (HANDOFF-coords.md) still needs it. Output format
//! follows the assembly version: hex dwords, floats as raw IEEE bits.

use crate::engine::{rd32, rd8, RealHost, RealMem};
use crate::host::{Diag, Host};
use crate::menu::find_map_menu;
use crate::offsets::ffx;
use crate::offsets::this as fld;
use crate::offsets::LUACORE_CTX_RVA;
use crate::overlay::Overlay;
use crate::winapi::*;

const MAX_FIND_HITS: usize = 12;
const MAX_PTR_HITS: usize = 16;
const DUMP_PATH: &str = "C:\\ffximain_dump.bin";

pub fn run(host: &mut RealHost, what: Diag, ov: &Overlay) {
    match what {
        Diag::Debug => debug(host, ov),
        Diag::MemNow => mem_now(host),
        Diag::MemAt(a) => dump_at(host, a),
        Diag::Find => find(host),
        Diag::Ptrs(a) => ptrs(host, a),
        Diag::DumpImg => dumpimg(host),
        Diag::WatchStart => watch::start(host),
        Diag::WatchTick => watch::tick(host),
        Diag::WatchStop => watch::stop(host),
        Diag::Track => track(host, ov),
        Diag::Icons => icons(host, ov),
        Diag::Full => full(host, ov),
        Diag::Stock => stock(host),
    }
}

/// `stock`: the plugin's load address and every stock routine the patch
/// resolved by signature (as RVAs, comparable across loads), then Hook.dll's.
fn stock(host: &mut RealHost) {
    let base = host.base;
    host.print(&format!(
        "FFXIDB stock routines (FFXIDB.dll at {}, RVAs):",
        hx(base)
    ));
    let entries = host.glue.stock.map(|r| r.entries()).unwrap_or_default();
    let mut line = String::new();
    for (i, (name, va)) in entries.iter().enumerate() {
        line.push_str(&format!("{name}={:06x} ", va.wrapping_sub(base)));
        if i % 4 == 3 || i + 1 == entries.len() {
            host.print(&format!("  {}", line.trim_end()));
            line.clear();
        }
    }
    let hook = module_base("Hook.dll");
    match host.glue.hk {
        Some(hk) => host.print(&format!(
            "  Hook.dll at {}: element update={:06x} draw={:06x}",
            hx(hook),
            hk.update.wrapping_sub(hook),
            hk.draw.wrapping_sub(hook)
        )),
        None => host.print(&format!(
            "  Hook.dll at {}: element routines not resolved (the overlay is drawn by the engine)",
            hx(hook)
        )),
    }
}

/// `track debug`: where the wide-scan state was found, what it holds, and
/// what the marker made of it last frame.
fn track(host: &mut RealHost, ov: &Overlay) {
    let img = module_base("FFXiMain.dll");
    let ws = host.glue.ws;
    let (ptr, off) = ws.addrs.map_or((0, 0), |a| (a.state_ptr, a.offset));
    let state = if ptr != 0 && readable(ptr, 4) {
        rd32(ptr)
    } else {
        0
    };
    host.print(&format!(
        "tr dbg: ffximain checked stateptr off state: {}",
        line(&[img, ws.checked as u32, ptr, off, state])
    ));
    if state != 0 && readable(state + off, crate::offsets::widescan::SIZE) {
        let t = state + off;
        let v: Vec<u32> = (0..6).map(|i| rd32(t + i * 4)).collect();
        host.print(&format!(
            "tr dbg: struct status x z y idx/lvl +14: {}",
            line(&v)
        ));
    }
    let m = &ov.marker;
    let (mx, my) = m.map.unwrap_or((f32::NAN, f32::NAN));
    host.print(&format!(
        "tr dbg: on active map sx sy pinned drawn: {}",
        line(&[
            ov.track.enabled as u32,
            m.tracking.map_or(0, |t| t.active() as u32),
            mx.to_bits(),
            my.to_bits(),
            m.screen.0.to_bits(),
            m.screen.1.to_bits(),
            m.pinned as u32,
            m.drawn as u32,
        ])
    ));
    let mm = host.minimap();
    host.print(&format!(
        "tr dbg: cx cy u/px u/spx pu pv radius ppu: {}",
        line(&[
            mm.center.0.to_bits(),
            mm.center.1.to_bits(),
            mm.u_per_map_px.to_bits(),
            mm.u_per_screen_px.to_bits(),
            mm.player_uv.0.to_bits(),
            mm.player_uv.1.to_bits(),
            mm.radius_px.to_bits(),
            rd32(host.this + fld::PPU),
        ])
    ));
}

/// `icons debug`: where the point-of-interest loader was found, the table
/// for the current zone, and the first entries on the current submap.
fn icons(host: &mut RealHost, ov: &Overlay) {
    let img = module_base("FFXiMain.dll");
    let st = host.glue.poi.clone();
    let a = st.addrs.unwrap_or_default();
    host.print(&format!(
        "ic dbg: ffximain checked lookup mgr baseid dataoff flag mask block: {}",
        line(&[
            img,
            st.checked as u32,
            a.lookup_fn,
            a.mgr_ptr,
            a.base_id,
            a.data_off,
            a.flag_addr,
            a.flag_mask as u32,
            a.block,
        ])
    ));
    let (zone, submap) = host.current_map().unwrap_or((0, 0xffff_ffff));
    let rec = host.map_record(zone, submap);
    host.print(&format!(
        "ic dbg: record scale offx offy: {}",
        line(&[
            rec.is_some() as u32,
            rec.map_or(0, |r| r.scale as u32),
            rec.map_or(0, |r| r.off_x as i32 as u32),
            rec.map_or(0, |r| r.off_y as i32 as u32),
        ])
    ));
    let (tz, pages, n) = st.table.as_ref().map_or((0, 0, 0), |t| {
        (t.zone as u32, t.pages, t.entries.len() as u32)
    });
    let l = ov.icons_last;
    host.print(&format!(
        "ic dbg: on zone submap tzone pages entries avail cand drawn: {}",
        line(&[
            ov.icons.enabled as u32,
            zone as u32,
            submap,
            tz,
            pages,
            n,
            l.available as u32,
            l.candidates,
            l.drawn,
        ])
    ));
    host.print(&format!(
        "ic dbg: hover: {}",
        match l.hover {
            None => "none".to_string(),
            Some((k, unlocked)) => format!(
                "{} {}",
                k.name(),
                if unlocked { "unlocked" } else { "locked" }
            ),
        }
    ));
    let sp = host.glue.art.clone();
    let sa = sp.addrs.unwrap_or_default();
    host.print(&format!(
        "ic dbg: art checked groups group idxtable n texmgr: {}",
        line(&[
            sp.checked as u32,
            sa.groups_table,
            sa.group,
            sa.index_table,
            sa.index_count,
            sa.tex_mgr_ptr,
        ])
    ));
    for icon in 0x0cu8..=0x13 {
        match host.icon_art(icon) {
            Some(a) => {
                let q = &a.quads[0];
                host.print(&format!(
                    "ic dbg: icon {:02x} {} box quads tex c3 uv0: {}",
                    icon,
                    String::from_utf8_lossy(&q.name).trim_end_matches('\0'),
                    line(&[
                        a.x0 as i32 as u32,
                        a.y0 as i32 as u32,
                        a.x1 as i32 as u32,
                        a.y1 as i32 as u32,
                        a.quads.len() as u32,
                        q.texture,
                        q.corners[3].0 as i32 as u32,
                        q.corners[3].1 as i32 as u32,
                        q.uv[0].0.to_bits(),
                        q.uv[0].1.to_bits(),
                    ])
                ));
            }
            None => host.print(&format!("ic dbg: icon {icon:02x}: no art")),
        }
    }
    if let Some(t) = &st.table {
        let block = st.block(&RealMem).unwrap_or(0);
        for e in t.on(zone, submap).take(10) {
            let unlocked = block != 0 && e.unlocked(&RealMem, block);
            let (mx, my) = rec.map_or((f32::NAN, f32::NAN), |r| e.map_px(&r));
            host.print(&format!(
                "ic dbg: {} id unlock ok x y -> map {} {}: {}",
                e.kind().name(),
                mx as i32,
                my as i32,
                line(&[
                    e.id as u32,
                    e.unlock as u32,
                    unlocked as u32,
                    e.x as u32,
                    e.y as u32
                ])
            ));
        }
    }
}

/// `full debug`: the screen, this frame's view, pan and zoom.
fn full(host: &mut RealHost, ov: &Overlay) {
    let info = crate::engine::gfx_info(host.this);
    let raw: Vec<u32> = if info != 0 {
        (0..6).map(|i| rd32(info + 0x3160 + i * 4)).collect()
    } else {
        vec![0; 6]
    };
    host.print(&format!(
        "fu dbg: loaded zoneready mapready (RenderImpl draws when all three): {}",
        line(&[
            rd8(host.this + fld::MAP_LOADED) as u32,
            rd8(host.this + fld::ZONE_READY) as u32,
            rd8(host.this + fld::MAP_READY) as u32,
        ])
    ));
    host.print(&format!(
        "fu dbg: on zoom cx cy panx pany info+3160..3174: {}",
        line(&[
            ov.full.on as u32,
            ov.full.zoom.to_bits(),
            ov.full.center.0.to_bits(),
            ov.full.center.1.to_bits(),
            ov.full.pan.0.to_bits(),
            ov.full.pan.1.to_bits(),
            raw[0],
            raw[1],
            raw[2],
            raw[3],
            raw[4],
            raw[5],
        ])
    ));
    host.print(&format!(
        "fu dbg: moving fade.byte still movingopacity: {}",
        line(&[
            ov.motion.moving() as u32,
            ov.fade_written.unwrap_or(0) as u32,
            ov.full_cfg.opacity.unwrap_or(0),
            ov.full_cfg.moving_opacity,
        ])
    ));
    let pad = &host.glue.pad;
    let xslot = pad.xinput_slot.unwrap_or(0);
    let ptr = pad.addrs.map_or(0, |a| a.state_ptr);
    let obj = if ptr != 0 && readable(ptr, 4) {
        rd32(ptr)
    } else {
        0
    };
    let held = if obj != 0 && readable(obj + crate::offsets::pad::HELD, 8) {
        (
            rd32(obj + crate::offsets::pad::HELD),
            rd32(obj + crate::offsets::pad::HELD + 4),
        )
    } else {
        (0, 0)
    };
    host.print(&format!(
        "fu dbg: pad checked stateptr obj held.lo held.hi closekey cancelbutton: {}",
        line(&[
            pad.checked as u32,
            ptr,
            obj,
            held.0,
            held.1,
            ov.full_cfg.close_key,
            ov.full_cfg.cancel_button as u32,
        ])
    ));
    let v = host.read_view();
    host.print(&format!(
        "fu dbg: view left top ppu u/spx cx cy diameter maph framew: {}",
        line(&[
            v.left.to_bits(),
            v.top.to_bits(),
            v.ppu.to_bits(),
            v.u_per_screen_px.to_bits(),
            v.center.0.to_bits(),
            v.center.1.to_bits(),
            v.diameter.to_bits(),
            v.map_h.to_bits(),
            v.frame.0.to_bits(),
        ])
    ));
    let t = crate::xhook::thumbs().unwrap_or([0; 4]);
    host.print(&format!(
        "fu dbg: xinput slot installed capturing hold buttons seen lx ly rx ry: {}",
        line(&[
            xslot,
            crate::xhook::installed() as u32,
            crate::xhook::capturing() as u32,
            crate::xhook::hold() as u32,
            crate::xhook::buttons().unwrap_or(0) as u32,
            crate::xhook::thumbs().is_some() as u32,
            t[0] as i32 as u32,
            t[1] as i32 as u32,
            t[2] as i32 as u32,
            t[3] as i32 as u32,
        ])
    ));
    if let Some((s, sq)) = ov.full.saved {
        host.print(&format!(
            "fu dbg: saved left top ppu u/spx cx cy square: {}",
            line(&[
                s.left.to_bits(),
                s.top.to_bits(),
                s.ppu.to_bits(),
                s.u_per_screen_px.to_bits(),
                s.center.0.to_bits(),
                s.center.1.to_bits(),
                sq as u32,
            ])
        ));
    }
}

fn hx(v: u32) -> String {
    format!("#{v:08X} ")
}

fn line(parts: &[u32]) -> String {
    parts.iter().map(|&v| hx(v)).collect()
}

fn debug(host: &mut RealHost, ov: &Overlay) {
    let this = host.this;
    let el = host.glue.label;
    let vt = if el != 0 { rd32(el) } else { 0 };
    let (upd, drw) = host.glue.hk.map_or((0, 0), |h| (h.update, h.draw));
    host.print(&format!(
        "co dbg: el vt upd drw hook: {}",
        line(&[el, vt, upd, drw, ov.hook_on as u32])
    ));
    if el != 0 {
        host.print(&format!(
            "co dbg: alive vis e0-e3 tw th lx ly dev tex: {}",
            line(&[
                rd8(el + 0x1c) as u32,
                rd8(el + 0x30) as u32,
                rd32(el + 0xe0),
                rd32(el + 0xe4),
                rd32(el + 0xe8),
                rd32(el + 0x50),
                rd32(el + 0x54),
                rd32(el + 0x20),
                rd32(el + 0x24),
            ])
        ));
    }
    let l = &ov.last;
    host.print(&format!(
        "co dbg: px py w h ew eh: {}",
        line(&[
            l.px.to_bits(),
            l.py.to_bits(),
            l.text_w.to_bits(),
            l.text_h.to_bits(),
            l.box_w.to_bits(),
            l.box_h.to_bits()
        ])
    ));
    host.print(&format!(
        "co dbg: fx fy ppu fw fh dev va cy on: {}",
        line(&[
            rd32(this + fld::FRAME_LEFT),
            rd32(this + fld::FRAME_TOP),
            rd32(this + fld::PPU),
            rd32(this + fld::FRAME_W),
            rd32(this + fld::FRAME_H),
            rd32(this + 0xd8),
            ov.coords.valign as u32,
            ov.coords.y as u32,
            ov.coords.enabled as u32,
        ])
    ));
    host.glue.ffx.init(&RealMem, module_base("FFXiMain.dll"));
    let base = host.glue.ffx.base;
    let mut v = vec![base];
    let menu = if base != 0 {
        find_map_menu(&RealMem, base)
    } else {
        None
    };
    v.push(menu.unwrap_or(0));
    if let Some(m) = menu {
        v.extend([
            rd32(m + ffx::MENU_STATE),
            rd32(m + ffx::MENU_FLAGS),
            rd8(m + ffx::MENU_VIS) as u32,
            rd8(m + 0x70) as u32,
            rd8(m + 0x75) as u32,
        ]);
    }
    if base != 0 {
        v.push(rd32(base + ffx::MGR_RVA + ffx::MGR_FOCUS));
    }
    v.extend([
        ov.coords.hide_on_map as u32,
        ov.map_open as u32,
        ov.coords.follow_on_map as u32,
        ov.pointer_mode as u32,
        rd32(this + fld::MOUSE_X),
        rd32(this + fld::MOUSE_Y),
    ]);
    host.print(&format!(
        "co dbg: ffx map 10 34 6e 70 75 focus hide open follow ptr mx my: {}",
        line(&v)
    ));
    let r = ov.coords.map_rect;
    host.print(&format!(
        "co dbg: map rect x y w h cal_n gx gy: {}",
        line(&[
            r.x as u32,
            r.y as u32,
            r.w as u32,
            r.h as u32,
            ov.cal.samples_taken(),
            l.x as u32,
            l.y as u32
        ])
    ));
}

fn mem_now(host: &mut RealHost) {
    let luacore = module_base("LuaCore.dll");
    let ffximain = module_base("FFXiMain.dll");
    let ctx = if luacore != 0 && readable(luacore + LUACORE_CTX_RVA, 4) {
        rd32(luacore + LUACORE_CTX_RVA)
    } else {
        0
    };
    let menu = if ctx != 0 && readable(ctx + 0x38, 4) {
        rd32(ctx + 0x38)
    } else {
        0
    };
    host.print(&format!(
        "co mem: luacore ffximain ctx menu: {}",
        line(&[luacore, ffximain, ctx, menu])
    ));
    if menu != 0 {
        dump_at(host, menu);
    }
}

/// 0x100 bytes at `addr` as 8 lines of 8 dwords.
fn dump_at(host: &mut RealHost, addr: u32) {
    if !readable(addr, 0x100) {
        host.print(&format!("co mem: {}is not readable", hx(addr)));
        return;
    }
    for off in (0..0x100u32).step_by(32) {
        let mut v = vec![off];
        v.extend((0..8).map(|i| rd32(addr + off + i * 4)));
        host.print(&format!("co mem {}", line(&v)));
    }
}

/// Every committed readable region, in address order.
fn regions() -> impl Iterator<Item = Region> {
    let mut addr = 0u32;
    std::iter::from_fn(move || {
        let r = query(addr)?;
        addr = r.end;
        Some(r)
    })
}

fn find(host: &mut RealHost) {
    let img = module_base("FFXiMain.dll");
    let img_size = image_size(img);
    let mut hits = 0usize;
    'scan: for r in regions().filter(|r| r.readable) {
        let mut a = r.base;
        while a + 32 <= r.end {
            if rd32(a) == 0x756e_656d && rd32(a + 4) == 0x2020_2020 {
                // "menu" + "    "
                let text: String = (0..32)
                    .map(|i| rd8(a + i))
                    .map(|c| {
                        if (0x20..=0x7e).contains(&c) {
                            c as char
                        } else {
                            '.'
                        }
                    })
                    .collect();
                let rva = a.wrapping_sub(img);
                let where_ = if img != 0 && rva < img_size {
                    format!("img+{}", hx(rva))
                } else {
                    "heap: ".into()
                };
                host.print(&format!("co find {}{}{}", hx(a), where_, text));
                hits += 1;
                if hits >= MAX_FIND_HITS {
                    break 'scan;
                }
            }
            a += 1;
        }
    }
    host.print(&format!("co find: hits {}", hx(hits as u32)));
}

/// Image locations in FFXiMain holding a value within ±0x400 of `target`,
/// as (image RVA, value) pairs.
fn image_ptrs(target: u32) -> Option<Vec<(u32, u32)>> {
    let img = module_base("FFXiMain.dll");
    let size = image_size(img);
    if img == 0 || size == 0 {
        return None;
    }
    let end = img + size;
    let mut hits = Vec::new();
    'scan: for r in regions().filter(|r| r.readable && r.end > img && r.base < end) {
        let mut a = r.base.max(img);
        let stop = r.end.min(end).saturating_sub(4);
        while a <= stop {
            let v = rd32(a);
            if v.wrapping_sub(target).wrapping_add(0x400) <= 0x800 {
                hits.push((a - img, v));
                if hits.len() >= MAX_PTR_HITS {
                    break 'scan;
                }
            }
            a += 4;
        }
    }
    Some(hits)
}

fn ptrs(host: &mut RealHost, target: u32) {
    let Some(hits) = image_ptrs(target) else {
        host.print("co ptrs: FFXiMain.dll not found");
        return;
    };
    for (rva, v) in &hits {
        host.print(&format!("co ptrs img+{}{}", hx(*rva), hx(*v)));
    }
    host.print(&format!("co ptrs: hits {}", hx(hits.len() as u32)));
}

/// Write FFXiMain's live (unpacked) image, RVA-indexed, zeros for unreadable
/// pages, to `C:\ffximain_dump.bin`. The on-disk DLL is packed, so this is
/// the only way to disassemble the menu code.
fn dumpimg(host: &mut RealHost) {
    let img = module_base("FFXiMain.dll");
    let size = image_size(img);
    if img == 0 || size == 0 {
        host.print("FFXIDB: dumpimg failed (FFXiMain.dll not found).");
        return;
    }
    let path = format!("{DUMP_PATH}\0");
    let h = unsafe {
        CreateFileA(
            path.as_ptr(),
            GENERIC_WRITE,
            0,
            0,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            0,
        )
    };
    if h == INVALID_HANDLE_VALUE || h == 0 {
        host.print("FFXIDB: dumpimg failed (CreateFile).");
        return;
    }
    let end = img + size;
    let zeros = [0u8; 4096];
    let mut a = img;
    while a < end {
        let Some(r) = query(a) else { break };
        let stop = r.end.min(end);
        let mut written = 0u32;
        if r.readable {
            unsafe { WriteFile(h, a as *const u8, stop - a, &mut written, 0) };
            a = stop;
        } else {
            while a < stop {
                let n = (stop - a).min(zeros.len() as u32);
                unsafe { WriteFile(h, zeros.as_ptr(), n, &mut written, 0) };
                a += n;
            }
        }
    }
    unsafe { CloseHandle(h) };
    host.print(&format!(
        "co dumpimg: wrote {DUMP_PATH}, base end: {}",
        line(&[img, end])
    ));
}

// ---------------------------------------------------------------------------
// `coords watch`: find the map view state by diffing the mapframe object
//
// The object is created when the map opens and freed when it closes, and the
// chat input is unavailable while it is open, so a typed command never sees
// it. Instead this runs every frame from `map_gate`: on open it logs the
// object, its menu-definition header, every heap/image pointer in it (with
// the first 0x80 bytes behind each) and the image locations that point at
// the object; then every DIFF_EVERY frames it logs each dword that changed
// (in the object and behind the pointers) with the mouse position; on close
// it logs how often each offset changed. Everything goes to WATCH_PATH
// (read it from the Wine prefix); chat only gets open/close one-liners.
mod watch {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    pub const WATCH_PATH: &str = "C:\\ffxidb_watch.txt";
    const OBJ_LEN: u32 = 0x100;
    const TARGET_LEN: u32 = 0x80;
    const MAX_TARGETS: usize = 16;
    const DIFF_EVERY: u32 = 5;
    /// Frames the pointer must stay still before a `dwell` line is logged.
    const DWELL_FRAMES: u32 = 60;
    /// The view-state struct hangs off the map object here (found 2026-10-22
    /// by diffing: pan at +0x24/+0x28, zoom at +0x58, limits at +0x60/+0x64).
    const VIEW_PTR_OFF: u32 = 0x0c;
    const VIEW_FLOATS: std::ops::Range<u32> = 0x24..0x6c;
    const MAX_LINES: usize = 6000;

    struct Target {
        off: u32,
        addr: u32,
        snap: Vec<u8>,
    }

    #[derive(Default)]
    struct State {
        file: u32,
        lines: usize,
        obj: u32,
        snap: Vec<u8>,
        targets: Vec<Target>,
        frame: u32,
        /// key: offset in the object (< OBJ_LEN) or (target index + 1) << 16 | offset
        changed: BTreeMap<u32, u32>,
        last_mouse: (f32, f32),
        still: u32,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    fn read(addr: u32, len: u32) -> Vec<u8> {
        (0..len).map(|i| rd8(addr + i)).collect()
    }

    fn dword(buf: &[u8], off: usize) -> u32 {
        u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
    }

    impl State {
        fn open_file(&mut self) {
            if self.file != 0 {
                return;
            }
            let path = format!("{WATCH_PATH}\0");
            let h = unsafe {
                CreateFileA(
                    path.as_ptr(),
                    FILE_APPEND_DATA,
                    1, // FILE_SHARE_READ
                    0,
                    OPEN_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL,
                    0,
                )
            };
            if h != INVALID_HANDLE_VALUE && h != 0 {
                self.file = h;
            }
        }

        fn close_file(&mut self) {
            if self.file != 0 {
                unsafe { CloseHandle(self.file) };
                self.file = 0;
            }
        }

        fn w(&mut self, s: &str) {
            if self.file == 0 || self.lines >= MAX_LINES {
                return;
            }
            self.lines += 1;
            let mut data = s.to_string();
            data.push_str("\r\n");
            let mut written = 0u32;
            unsafe { WriteFile(self.file, data.as_ptr(), data.len() as u32, &mut written, 0) };
        }

        fn dump(&mut self, label: &str, addr: u32, len: u32) {
            if !readable(addr, len) {
                self.w(&format!("{label} {}not readable", hx(addr)));
                return;
            }
            for off in (0..len).step_by(32) {
                let mut v = vec![off];
                v.extend((0..8).map(|i| rd32(addr + off + i * 4)));
                self.w(&format!("{label} {}", line(&v)));
            }
        }

        fn open(&mut self, obj: u32, base: u32, mouse: (f32, f32)) {
            self.open_file();
            self.obj = obj;
            self.frame = 0;
            self.changed.clear();
            self.last_mouse = mouse;
            self.still = 0;
            let hdr = rd32(obj + ffx::MENU_HDR);
            self.w("");
            self.w(&format!(
                "open obj hdr base mouse: {}{}{}{} {}",
                hx(obj),
                hx(hdr),
                hx(base),
                mouse.0,
                mouse.1
            ));
            self.dump("obj", obj, OBJ_LEN);
            if hdr != 0 {
                self.dump("hdr", hdr, 0x80);
            }
            self.snap = read(obj, OBJ_LEN);
            self.targets.clear();
            for off in (0..OBJ_LEN).step_by(4) {
                let v = dword(&self.snap, off as usize);
                if v < 0x1_0000 || v == hdr || v == obj || !readable(v, TARGET_LEN) {
                    continue;
                }
                if self.targets.len() >= MAX_TARGETS {
                    self.w(&format!("ptr +{} {}(not followed, cap)", hx(off), hx(v)));
                    continue;
                }
                let idx = self.targets.len();
                self.w(&format!("ptr[{idx}] +{} -> {}", hx(off), hx(v)));
                self.dump(&format!("ptr[{idx}]"), v, TARGET_LEN);
                self.targets.push(Target {
                    off,
                    addr: v,
                    snap: read(v, TARGET_LEN),
                });
            }
            match image_ptrs(obj) {
                Some(hits) => {
                    for (rva, v) in hits {
                        self.w(&format!("imgptr img+{} {}", hx(rva), hx(v)));
                    }
                }
                None => self.w("imgptr: FFXiMain.dll not found"),
            }
        }

        fn diff(&mut self, mouse: (f32, f32)) {
            let obj = self.obj;
            if !readable(obj, OBJ_LEN) {
                self.w("obj became unreadable");
                return;
            }
            let now = read(obj, OBJ_LEN);
            let mut parts = Vec::new();
            for off in (0..OBJ_LEN as usize).step_by(4) {
                let (a, b) = (dword(&self.snap, off), dword(&now, off));
                if a != b {
                    parts.push(format!("+{:02X} {:08X}->{:08X}", off, a, b));
                    *self.changed.entry(off as u32).or_insert(0) += 1;
                }
            }
            self.snap = now;
            for i in 0..self.targets.len() {
                let (addr, off) = (self.targets[i].addr, self.targets[i].off);
                if !readable(addr, TARGET_LEN) {
                    continue;
                }
                let now = read(addr, TARGET_LEN);
                for o in (0..TARGET_LEN as usize).step_by(4) {
                    let (a, b) = (dword(&self.targets[i].snap, o), dword(&now, o));
                    if a != b {
                        parts.push(format!("[{i}]+{:02X} {:08X}->{:08X}", o, a, b));
                        *self
                            .changed
                            .entry(((i as u32 + 1) << 16) | o as u32)
                            .or_insert(0) += 1;
                        let _ = off;
                    }
                }
                self.targets[i].snap = now;
            }
            if parts.is_empty() {
                return;
            }
            let head = format!("f{} m {} {}:", self.frame, mouse.0, mouse.1);
            for chunk in parts.chunks(6) {
                self.w(&format!("{head} {}", chunk.join(" ")));
            }
        }

        /// The pointer has rested for DWELL_FRAMES: log where it is, where the
        /// player is on the map image, and the view-state floats as decimals,
        /// so (mouse, map px, view) triples can be fitted offline.
        fn dwell(&mut self, mouse: (f32, f32), player: Option<(f32, f32)>) {
            let view = rd32(self.obj + VIEW_PTR_OFF);
            let floats: Vec<String> = if readable(view, VIEW_FLOATS.end) {
                VIEW_FLOATS
                    .step_by(4)
                    .map(|o| format!("+{:02X}={}", o, f32::from_bits(rd32(view + o))))
                    .collect()
            } else {
                vec!["view unreadable".into()]
            };
            let player = match player {
                Some((x, y)) => format!("{x} {y}"),
                None => "none".into(),
            };
            self.w(&format!(
                "dwell f{} m {} {} player {} view {}",
                self.frame,
                mouse.0,
                mouse.1,
                player,
                floats.join(" ")
            ));
        }

        fn close(&mut self) -> usize {
            let n = self.changed.len();
            let mut summary = Vec::new();
            for (k, c) in &self.changed {
                if *k < OBJ_LEN {
                    summary.push(format!("+{:02X}x{}", k, c));
                } else {
                    let i = (k >> 16) - 1;
                    summary.push(format!("[{i}]+{:02X}x{}", k & 0xffff, c));
                }
            }
            self.w(&format!(
                "close after f{}: {} offsets changed",
                self.frame, n
            ));
            for chunk in summary.chunks(10) {
                self.w(&format!("changed: {}", chunk.join(" ")));
            }
            self.obj = 0;
            self.snap.clear();
            self.targets.clear();
            self.changed.clear();
            n
        }
    }

    pub fn start(host: &mut RealHost) {
        let mut g = STATE.lock().unwrap();
        let st = g.get_or_insert_with(State::default);
        st.open_file();
        st.lines = 0;
        st.w("=== watch start ===");
        if st.file == 0 {
            host.print(&format!("FFXIDB: coords watch: cannot open {WATCH_PATH}"));
        }
    }

    pub fn stop(host: &mut RealHost) {
        let mut g = STATE.lock().unwrap();
        if let Some(st) = g.as_mut() {
            if st.file == 0 {
                return; // not watching (also reached from unload)
            }
            if st.obj != 0 {
                st.close();
            }
            st.w("=== watch stop ===");
            st.close_file();
            host.print(&format!(
                "FFXIDB: coords watch: {} lines in {WATCH_PATH}",
                st.lines
            ));
        }
    }

    pub fn tick(host: &mut RealHost) {
        host.glue.ffx.init(&RealMem, module_base("FFXiMain.dll"));
        let base = host.glue.ffx.base;
        let menu = if base != 0 {
            find_map_menu(&RealMem, base)
        } else {
            None
        };
        let mouse = host.mouse();
        let player = host.player_map_pos();
        let mut g = STATE.lock().unwrap();
        let st = g.get_or_insert_with(State::default);
        match (menu, st.obj) {
            (Some(m), 0) => {
                st.open(m, base, mouse);
                host.print(&format!(
                    "FFXIDB: coords watch: map open, object {}logging.",
                    hx(m)
                ));
            }
            (Some(m), o) if m != o => {
                st.close();
                st.open(m, base, mouse);
                host.print(&format!(
                    "FFXIDB: coords watch: new map object {}logging.",
                    hx(m)
                ));
            }
            (Some(_), _) => {
                st.frame += 1;
                if st.frame.is_multiple_of(DIFF_EVERY) {
                    st.diff(mouse);
                }
                if mouse == st.last_mouse {
                    st.still += 1;
                    if st.still == DWELL_FRAMES {
                        st.dwell(mouse, player);
                    }
                } else {
                    st.last_mouse = mouse;
                    st.still = 0;
                }
            }
            (None, 0) => {}
            (None, _) => {
                let n = st.close();
                host.print(&format!(
                    "FFXIDB: coords watch: map closed, {n} offsets changed; see {WATCH_PATH}"
                ));
            }
        }
    }
}
