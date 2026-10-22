//! Reverse-engineering aids behind `//ffxidb coords debug|mem|find|ptrs|dumpimg`.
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

fn ptrs(host: &mut RealHost, target: u32) {
    let img = module_base("FFXiMain.dll");
    let size = image_size(img);
    if img == 0 || size == 0 {
        host.print("co ptrs: FFXiMain.dll not found");
        return;
    }
    let end = img + size;
    let mut hits = 0usize;
    'scan: for r in regions().filter(|r| r.readable && r.end > img && r.base < end) {
        let mut a = r.base.max(img);
        let stop = r.end.min(end).saturating_sub(4);
        while a <= stop {
            let v = rd32(a);
            if v.wrapping_sub(target).wrapping_add(0x400) <= 0x800 {
                host.print(&format!("co ptrs img+{}{}", hx(a - img), hx(v)));
                hits += 1;
                if hits >= MAX_PTR_HITS {
                    break 'scan;
                }
            }
            a += 4;
        }
    }
    host.print(&format!("co ptrs: hits {}", hx(hits as u32)));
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
