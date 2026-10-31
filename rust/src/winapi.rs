//! The handful of kernel32 routines the glue uses, declared by hand (no
//! external crates). Pointers and handles are `u32`: this file only compiles
//! for the 32-bit target.
#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: u32,
    pub AllocationBase: u32,
    pub AllocationProtect: u32,
    pub RegionSize: u32,
    pub State: u32,
    pub Protect: u32,
    pub Type: u32,
}

pub const MEM_COMMIT: u32 = 0x1000;
pub const PAGE_GUARD: u32 = 0x100;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_ALWAYS: u32 = 4;
pub const FILE_APPEND_DATA: u32 = 0x4;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const INVALID_HANDLE_VALUE: u32 = 0xffff_ffff;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> u32;
    pub fn VirtualQuery(addr: u32, buf: *mut MEMORY_BASIC_INFORMATION, len: u32) -> u32;
    pub fn CreateFileA(
        name: *const u8,
        access: u32,
        share: u32,
        security: u32,
        disposition: u32,
        flags: u32,
        template: u32,
    ) -> u32;
    pub fn WriteFile(h: u32, buf: *const u8, len: u32, written: *mut u32, overlapped: u32) -> i32;
    pub fn CloseHandle(h: u32) -> i32;
    pub fn GetTickCount() -> u32;
}

/// Load address of a module already in the process, or 0.
pub fn module_base(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { GetModuleHandleW(w.as_ptr()) }
}

/// A committed region of the address space as VirtualQuery describes it.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub base: u32,
    pub end: u32,
    pub readable: bool,
}

/// Describe the region containing `addr`. None at the end of user space or
/// on failure.
pub fn query(addr: u32) -> Option<Region> {
    if addr >= 0x7fff_0000 {
        return None;
    }
    let mut mbi = MEMORY_BASIC_INFORMATION::default();
    let n = unsafe {
        VirtualQuery(
            addr,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>() as u32,
        )
    };
    if n == 0 {
        return None;
    }
    let end = mbi.BaseAddress.checked_add(mbi.RegionSize)?;
    let readable = mbi.State == MEM_COMMIT
        && mbi.Protect & PAGE_GUARD == 0
        && matches!(mbi.Protect & 0xff, 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80);
    Some(Region {
        base: mbi.BaseAddress,
        end,
        readable,
    })
}

/// Is every byte of `[addr, addr + len)` in committed readable memory?
pub fn readable(addr: u32, len: u32) -> bool {
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    let mut a = addr;
    while a < end {
        match query(a) {
            Some(r) if r.readable && r.end > a => a = r.end,
            _ => return false,
        }
    }
    true
}

/// Size of a loaded PE image (from its optional header), or 0.
pub fn image_size(base: u32) -> u32 {
    if base == 0 || !readable(base, 0x400) {
        return 0;
    }
    unsafe {
        let pe = base + std::ptr::read_unaligned((base + 0x3c) as *const u32);
        std::ptr::read_unaligned((pe + 0x50) as *const u32)
    }
}
