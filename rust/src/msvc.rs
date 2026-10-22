//! MSVC STL layouts the plugin hands us: `std::string` (0x18 bytes with a
//! 16-byte small-string buffer) and `std::vector<std::string>` (the command
//! tokens).

use crate::mem::Mem;

/// sizeof(std::string) in the MSVC 2015+ ABI.
pub const STRING_SIZE: u32 = 0x18;
const OFF_SIZE: u32 = 0x10;
const OFF_CAP: u32 = 0x14;
const SSO_CAP: u32 = 0xf;
/// Anything longer than this is treated as corrupt and read as empty.
const MAX_LEN: u32 = 4096;

/// Read the bytes of the `std::string` at `addr` (SSO buffer or heap).
pub fn read_string(mem: &impl Mem, addr: u32) -> Vec<u8> {
    let len = mem.u32(addr + OFF_SIZE);
    let cap = mem.u32(addr + OFF_CAP);
    if len > MAX_LEN || cap < len {
        return Vec::new();
    }
    let data = if cap > SSO_CAP { mem.u32(addr) } else { addr };
    let mut out = vec![0u8; len as usize];
    if !mem.read(data, &mut out) {
        out.clear();
    }
    out
}

/// Read `count` consecutive `std::string`s starting at `begin` (a vector's
/// data pointer). Capped at 64 tokens.
pub fn read_tokens(mem: &impl Mem, begin: u32, count: u32) -> Vec<Vec<u8>> {
    (0..count.min(64))
        .map(|i| read_string(mem, begin + i * STRING_SIZE))
        .collect()
}

/// A `std::string` built in place for keys of at most 15 bytes (SSO), the
/// form the stock settings lookup takes by pointer.
#[repr(C)]
pub struct SsoString {
    pub buf: [u8; 16],
    pub len: u32,
    pub cap: u32,
}

impl SsoString {
    pub fn new(s: &str) -> Option<SsoString> {
        if s.len() > SSO_CAP as usize {
            return None;
        }
        let mut buf = [0u8; 16];
        buf[..s.len()].copy_from_slice(s.as_bytes());
        Some(SsoString {
            buf,
            len: s.len() as u32,
            cap: SSO_CAP,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::FakeMem;

    pub fn put_string(m: &mut FakeMem, at: u32, s: &[u8]) {
        if s.len() <= 15 {
            m.write(at, s);
            m.put_u32(at + OFF_SIZE, s.len() as u32);
            m.put_u32(at + OFF_CAP, SSO_CAP);
        } else {
            let heap = m.alloc_bytes(s);
            m.put_u32(at, heap);
            m.put_u32(at + OFF_SIZE, s.len() as u32);
            m.put_u32(at + OFF_CAP, (s.len() as u32) | 0x10);
        }
    }

    #[test]
    fn sso_and_heap_strings() {
        let mut m = FakeMem::new();
        let a = m.alloc(0x18);
        put_string(&mut m, a, b"coords");
        assert_eq!(read_string(&m, a), b"coords");
        let b = m.alloc(0x18);
        put_string(&mut m, b, b"a font name longer than fifteen");
        assert_eq!(read_string(&m, b), b"a font name longer than fifteen");
    }

    #[test]
    fn corrupt_string_reads_empty() {
        let mut m = FakeMem::new();
        let a = m.alloc(0x18);
        m.put_u32(a + OFF_SIZE, 10_000);
        m.put_u32(a + OFF_CAP, 20_000);
        assert!(read_string(&m, a).is_empty());
    }

    #[test]
    fn tokens_are_0x18_apart() {
        let mut m = FakeMem::new();
        let v = m.alloc(0x18 * 3);
        put_string(&mut m, v, b"coords");
        put_string(&mut m, v + 0x18, b"fontsize");
        put_string(&mut m, v + 0x30, b"14");
        let t = read_tokens(&m, v, 3);
        assert_eq!(
            t,
            vec![b"coords".to_vec(), b"fontsize".to_vec(), b"14".to_vec()]
        );
        assert_eq!(read_tokens(&m, v, 0).len(), 0);
    }

    #[test]
    fn sso_key_layout() {
        assert_eq!(std::mem::size_of::<SsoString>(), STRING_SIZE as usize);
        let k = SsoString::new("Square").unwrap();
        assert_eq!(&k.buf[..6], b"Square");
        assert_eq!(k.buf[6], 0);
        assert_eq!((k.len, k.cap), (6, 0xf));
        assert!(SsoString::new("sixteen chars!!!").is_none());
    }
}
