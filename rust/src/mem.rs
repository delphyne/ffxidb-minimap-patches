//! Raw memory access behind a trait, so every routine that walks game
//! structures (TinyXML nodes, MSVC strings, FFXiMain's menu list) can be run
//! against a fabricated image in a unit test. The real implementation on the
//! target reads the process directly, exactly as the assembly did.

pub trait Mem {
    /// Copy `out.len()` bytes from `addr`. Returns false (and leaves `out`
    /// zeroed) when the range is not readable in a fake image.
    fn read(&self, addr: u32, out: &mut [u8]) -> bool;
    /// Store `data` at `addr`. Returns false when the range is not writable.
    fn write(&mut self, addr: u32, data: &[u8]) -> bool;

    fn u8(&self, addr: u32) -> u8 {
        let mut b = [0u8; 1];
        self.read(addr, &mut b);
        b[0]
    }
    fn u16(&self, addr: u32) -> u16 {
        let mut b = [0u8; 2];
        self.read(addr, &mut b);
        u16::from_le_bytes(b)
    }
    fn u32(&self, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        self.read(addr, &mut b);
        u32::from_le_bytes(b)
    }
    fn i32(&self, addr: u32) -> i32 {
        self.u32(addr) as i32
    }
    fn f32(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32(addr))
    }
    fn put_u8(&mut self, addr: u32, v: u8) -> bool {
        self.write(addr, &[v])
    }
    fn put_u32(&mut self, addr: u32, v: u32) -> bool {
        self.write(addr, &v.to_le_bytes())
    }
    fn put_f32(&mut self, addr: u32, v: f32) -> bool {
        self.put_u32(addr, v.to_bits())
    }
}

/// A fabricated 32-bit address space for tests: a set of regions with a bump
/// allocator. Reads outside any region fail.
#[derive(Default)]
pub struct FakeMem {
    regions: Vec<(u32, Vec<u8>)>,
    next: u32,
}

impl FakeMem {
    pub fn new() -> Self {
        FakeMem {
            regions: Vec::new(),
            next: 0x1000_0000,
        }
    }

    /// Reserve `size` zeroed bytes at a fresh, 16-byte aligned address.
    pub fn alloc(&mut self, size: usize) -> u32 {
        let addr = self.next;
        self.regions.push((addr, vec![0u8; size]));
        self.next += ((size as u32) + 0x1f) & !0xf;
        addr
    }

    /// Place a region at a specific address (e.g. to fake a module image).
    pub fn map(&mut self, addr: u32, size: usize) {
        self.regions.push((addr, vec![0u8; size]));
    }

    /// Copy `data` to a fresh region and return its address.
    pub fn alloc_bytes(&mut self, data: &[u8]) -> u32 {
        let a = self.alloc(data.len().max(1));
        self.write(a, data);
        a
    }

    fn locate(&self, addr: u32, len: usize) -> Option<(usize, usize)> {
        for (i, (base, buf)) in self.regions.iter().enumerate() {
            if addr >= *base {
                let off = (addr - *base) as usize;
                if off + len <= buf.len() {
                    return Some((i, off));
                }
            }
        }
        None
    }
}

impl Mem for FakeMem {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        match self.locate(addr, out.len()) {
            Some((i, off)) => {
                out.copy_from_slice(&self.regions[i].1[off..off + out.len()]);
                true
            }
            None => {
                out.fill(0);
                false
            }
        }
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        match self.locate(addr, data.len()) {
            Some((i, off)) => {
                self.regions[i].1[off..off + data.len()].copy_from_slice(data);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_roundtrip_and_bounds() {
        let mut m = FakeMem::new();
        let a = m.alloc(8);
        assert!(m.put_u32(a + 4, 0xdeadbeef));
        assert_eq!(m.u32(a + 4), 0xdeadbeef);
        assert_eq!(m.u8(a + 7), 0xde);
        assert!(!m.put_u32(a + 8, 1), "write past the region must fail");
        assert_eq!(m.u32(a + 8), 0, "read past the region yields zero");
        let b = m.alloc(4);
        assert!(b > a + 8);
    }
}
