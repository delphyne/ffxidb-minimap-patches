#!/usr/bin/env python3
"""Apply the square-minimap toggle to FFXIDB.dll 1.2.3.14.

Pipeline:
  1. verify the input DLL and its no-ASLR assumption
  2. append a new RWX section holding the code cave + square PNG art
     (assembled from cave.asm with NASM at the section's load address)
  3. rewrite six call/jump sites in .text to reach the cave
  4. verify every edit against the exact bytes it is expected to replace

Nothing in the stock .rsrc, the object size, or existing code paths changes:
the flag lives in unused object padding (this+0x383) and the square sprites live
in the new section, so a stock FFXIDB behaves identically with the flag clear.

usage: patch_ffxidb.py <in FFXIDB.dll> <square_frame.png> <square_mask.png> <out.dll>
"""
import sys, os, struct, hashlib, subprocess, shutil, tempfile, re

ORIG_MD5 = '9f2b05108d6ceed113fae1f1f2755498'
HERE = os.path.dirname(os.path.abspath(__file__))

# in-place hooks: va -> (expected original bytes, patch-kind, cave-label)
#   'call5' : 5-byte call rel32 + NOPs to fill the original slot
#   'jmp5'  : 5-byte jmp  rel32 + NOPs to fill the original slot
HOOKS = {
    0x10072479: (bytes.fromhex('8b45ec83f80f'),             'call5', 'cave_apply'),    # ApplySettings
    0x10070a54: (bytes.fromhex('8b7dcc8d75c0'),             'jmp5',  'cave_command'),  # dispatcher fallthrough
    0x10073d20: (bytes.fromhex('c6863902000001'),           'call5', 'cave_loadtex'),  # LoadMapForZone tail
    0x100710b9: (bytes.fromhex('ffb6dc000000'),             'call5', 'tramp_mask'),    # stage1 mask bind
    0x1007133b: (bytes.fromhex('ffb608010000'),             'call5', 'tramp_frame'),   # ring frame bind
    0x1006f23c: (None,                                      'jmp5',  'cave_dotclip'),  # dot clip (window)
    0x10071667: (bytes.fromhex('8b86d8000000'),             'call5', 'co_render'),     # coord overlay (RenderImpl tail)
}
# the dot-clip hook overwrites a whole straight-line window up to this address
DOTCLIP_END = 0x1006f268
DOTCLIP_START_SIG = bytes.fromhex('f30f59c9')   # mulss xmm1,xmm1

def die(msg):
    sys.stderr.write('error: ' + msg + '\n'); sys.exit(1)

def main():
    if len(sys.argv) != 5:
        die(__doc__)
    inp, png_frame, png_mask, outp = sys.argv[1:5]
    d = bytearray(open(inp, 'rb').read())
    if hashlib.md5(d).hexdigest() != ORIG_MD5:
        die('input is not FFXIDB.dll 1.2.3.14 (md5 mismatch)')

    pe = struct.unpack_from('<I', d, 0x3c)[0]
    if d[pe:pe+4] != b'PE\0\0':
        die('not a PE file')
    nsec  = struct.unpack_from('<H', d, pe + 6)[0]
    optsz = struct.unpack_from('<H', d, pe + 20)[0]
    opt   = pe + 24
    base        = struct.unpack_from('<I', d, opt + 28)[0]
    sect_align  = struct.unpack_from('<I', d, opt + 32)[0]
    file_align  = struct.unpack_from('<I', d, opt + 36)[0]
    size_hdrs   = struct.unpack_from('<I', d, opt + 60)[0]
    dll_chars   = struct.unpack_from('<H', d, opt + 70)[0]
    sect_tab    = opt + optsz
    if dll_chars & 0x0040:
        die('DLL has DYNAMIC_BASE set; this patch assumes a fixed base')

    secs = []
    for i in range(nsec):
        off = sect_tab + i * 40
        nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, off)
        secs.append(dict(name=nm.rstrip(b'\0').decode(), vs=vs, va=va, rs=rs, ro=ro))
    if sect_tab + (nsec + 1) * 40 > size_hdrs:
        die('no room in headers for another section entry')

    def va_off(va):
        for s in secs:
            if s['va'] <= va - base < s['va'] + max(s['vs'], s['rs']):
                return s['ro'] + (va - base - s['va'])
        die('va %08x not mapped' % va)

    # pre-flight: every hook site must match its expected original bytes
    for va, (orig, kind, label) in HOOKS.items():
        o = va_off(va)
        if orig is None:
            if bytes(d[o:o+4]) != DOTCLIP_START_SIG:
                die('dot-clip site %08x unexpected' % va)
        elif bytes(d[o:o+len(orig)]) != orig:
            die('hook site %08x does not match expected bytes' % va)

    cave_va = base + align(max(s['va'] + s['vs'] for s in secs), sect_align)

    # assemble the cave at its load address
    bin_, syms = assemble(cave_va, png_frame, png_mask)

    # append the new section's raw data
    raw_off = align(len(d), file_align)
    d.extend(b'\0' * (raw_off - len(d)))
    raw = bin_ + b'\0' * (align(len(bin_), file_align) - len(bin_))
    d.extend(raw)

    # section header
    hdr = struct.pack('<8sIIIIIIHHI', b'.sqmod', len(bin_), cave_va - base,
                      len(raw), raw_off, 0, 0, 0, 0, 0xE0000060)
    d[sect_tab + nsec * 40 : sect_tab + nsec * 40 + 40] = hdr
    struct.pack_into('<H', d, pe + 6, nsec + 1)
    struct.pack_into('<I', d, opt + 56, align(cave_va - base + len(bin_), sect_align))  # SizeOfImage
    struct.pack_into('<I', d, opt + 64, 0)  # CheckSum (was 0; leave unverified)

    # apply the hooks
    for va, (orig, kind, label) in HOOKS.items():
        o = va_off(va)
        target = syms[label]
        if orig is None:               # dot-clip window
            n = DOTCLIP_END - va
            rel = target - (va + 5)
            d[o:o+n] = b'\xe9' + struct.pack('<i', rel) + b'\x90' * (n - 5)
        else:
            n = len(orig)
            op = b'\xe8' if kind == 'call5' else b'\xe9'
            rel = target - (va + 5)
            d[o:o+n] = op + struct.pack('<i', rel) + b'\x90' * (n - 5)

    open(outp, 'wb').write(d)
    verify(outp, cave_va, syms)
    print('patched -> %s  (+%d-byte .sqmod at %08x)' % (outp, len(bin_), cave_va))

def align(v, a):
    return (v + a - 1) // a * a

def assemble(cave_va, png_frame, png_mask):
    nasm = shutil.which('nasm') or '/opt/homebrew/bin/nasm'
    with tempfile.TemporaryDirectory() as td:
        shutil.copy(os.path.join(HERE, 'cave.asm'), os.path.join(td, 'cave.asm'))
        shutil.copy(png_frame, os.path.join(td, 'frame.png'))
        shutil.copy(png_mask,  os.path.join(td, 'mask.png'))
        wrapper = ('%%define CAVE_VA 0x%08x\n'
                   '%%define PNG_FRAME "frame.png"\n'
                   '%%define PNG_MASK "mask.png"\n'
                   '[map all cave.map]\n'
                   '%%include "cave.asm"\n') % cave_va
        open(os.path.join(td, 'build.asm'), 'w').write(wrapper)
        r = subprocess.run([nasm, '-f', 'bin', 'build.asm', '-o', 'cave.bin'],
                           cwd=td, capture_output=True, text=True)
        if r.returncode != 0:
            die('nasm failed:\n' + r.stderr)
        bindata = open(os.path.join(td, 'cave.bin'), 'rb').read()
        syms = {}
        for line in open(os.path.join(td, 'cave.map')):
            m = re.match(r'\s*([0-9A-Fa-f]{8})\s+[0-9A-Fa-f]{8}\s+(\S+)\s*$', line)
            if m:
                syms[m.group(2)] = int(m.group(1), 16)
        for need in ('cave_apply', 'cave_command', 'cave_loadtex', 'tramp_mask',
                     'tramp_frame', 'cave_dotclip', 'co_render', 'co_create'):
            if need not in syms:
                die('symbol %s missing from map' % need)
        return bindata, syms

def verify(path, cave_va, syms):
    """Self-check the written file: every hook site must now hold a 5-byte
    rel32 branch whose target is exactly its cave label, and the cave's new
    section must be present and mapped."""
    d = open(path, 'rb').read()
    pe = struct.unpack_from('<I', d, 0x3c)[0]
    optsz = struct.unpack_from('<H', d, pe + 20)[0]
    base = struct.unpack_from('<I', d, pe + 24 + 28)[0]
    nsec = struct.unpack_from('<H', d, pe + 6)[0]
    secs = []
    for i in range(nsec):
        nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, pe + 24 + optsz + i * 40)
        secs.append((nm.rstrip(b'\0'), va, rs, ro))
    if not any(nm == b'.sqmod' for nm, *_ in secs):
        die('verify: .sqmod section missing')

    def off(va):
        for nm, sva, rs, ro in secs:
            if sva <= va - base < sva + rs:
                return ro + (va - base - sva)
        die('verify: va unmapped')

    for va, (orig, kind, label) in HOOKS.items():
        o = off(va)
        op = d[o]
        if op not in (0xE8, 0xE9):
            die('verify: hook %08x not a branch' % va)
        rel = struct.unpack_from('<i', d, o + 1)[0]
        if va + 5 + rel != syms[label]:
            die('verify: hook %08x does not reach %s' % (va, label))
    print('verify: %d/%d hooks reach their cave labels; .sqmod present' % (len(HOOKS), len(HOOKS)))

def cave_bytes(d, cave_va):
    pe = struct.unpack_from('<I', d, 0x3c)[0]
    nsec = struct.unpack_from('<H', d, pe + 6)[0]
    optsz = struct.unpack_from('<H', d, pe + 20)[0]
    base = struct.unpack_from('<I', d, pe + 24 + 28)[0]
    for i in range(nsec):
        off = pe + 24 + optsz + i * 40
        nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, off)
        if nm.rstrip(b'\0') == b'.sqmod':
            return d[ro:ro+rs]
    die('.sqmod section not found in output')

if __name__ == '__main__':
    main()
