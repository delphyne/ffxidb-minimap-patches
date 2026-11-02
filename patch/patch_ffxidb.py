#!/usr/bin/env python3
"""Patch FFXIDB.dll 1.2.3.14 to load ffxidb_rs.dll and hand its hooks to it.

Pipeline:
  1. verify the input DLL
  2. append a new RWX section holding the shim (assembled from cave.asm +
     rs_api.inc with NASM at the section's load address)
  3. emit base relocations for every absolute address in the shim, so the
     patch survives the DLL being loaded away from its preferred base (it
     always is: polhook and every Windower plugin prefer 0x10000000)
  4. rewrite the call/jump sites in .text to reach the shim
  5. verify every edit against the exact bytes it is expected to replace

Nothing in the stock .rsrc, the object size, or existing code paths changes:
the square flag lives in unused object padding (this+0x383), and every feature
lives in ffxidb_rs.dll (built from rust/), which the shim loads from the
plugin's own directory. Without that DLL the patched plugin behaves as stock.

usage: patch_ffxidb.py <in FFXIDB.dll> <out.dll>
"""
import sys, os, struct, hashlib, subprocess, shutil, tempfile, re

ORIG_MD5 = '9f2b05108d6ceed113fae1f1f2755498'
# probe shifts used to find the cave's absolute references: the cave is
# assembled once more with its own address moved by CAVE_PROBE, and once more
# with the stock image base (IMAGE_BASE / STOCK() in cave.asm) moved by
# STOCK_PROBE. Dwords that follow one of the shifts are classified from that.
CAVE_PROBE  = 0x00345000
STOCK_PROBE = 0x00230000
HERE = os.path.dirname(os.path.abspath(__file__))

# in-place hooks: va -> (expected original bytes, patch-kind, cave-label)
#   'call5' : 5-byte call rel32 + NOPs to fill the original slot
#   'jmp5'  : 5-byte jmp  rel32 + NOPs to fill the original slot
#   'ptr'   : a 4-byte absolute pointer (a vtable slot) repointed at the cave;
#             the slot must already carry a stock base relocation
HOOKS = {
    0x10072479: (bytes.fromhex('8b45ec83f80f'),             'call5', 'cave_apply'),    # ApplySettings
    0x10070a54: (bytes.fromhex('8b7dcc8d75c0'),             'jmp5',  'cave_command'),  # dispatcher fallthrough
    0x10073ced: (bytes.fromhex('c6863802000001'),           'call5', 'cave_loadtex'),  # LoadMapForZone tail (unconditional store)
    0x100710b9: (bytes.fromhex('ffb6dc000000'),             'call5', 'tramp_mask'),    # stage1 mask bind
    0x1007133b: (bytes.fromhex('ffb608010000'),             'call5', 'tramp_frame'),   # ring frame bind
    0x1006f23c: (None,                                      'jmp5',  'cave_dotclip'),  # dot clip (window)
    0x10071667: (bytes.fromhex('8b86d8000000'),             'call5', 'co_render'),     # coord overlay (RenderImpl tail)
    0x1006a476: (bytes.fromhex('66c781800300000000'),       'call5', 'cave_unload'),   # OnUnload (delete overlay element)
    0x1003b3eb: (bytes.fromhex('8b4f1885c90f8427010000'),   'jmp5',  'co_load_hook'),  # settings section loader (<Coords> block)
    0x100239e2: (bytes.fromhex('8985bcfdffff'),             'call5', 'cave_save'),     # full settings rewrite (<global> created)
    0x10070bbc: (bytes.fromhex('80be3802000000'),           'call5', 'cave_mapgate'),  # RenderImpl 'map loaded' check: skip the draw while the game map is open
    0x10072540: (bytes.fromhex('538bdc83ec08'),             'jmp5',  'cave_mouse'),    # MouseImpl entry: the full-screen map owns the mouse
    0x10070c76: (bytes.fromhex('8b00ff90c8000000'),         'jmp5',  'cave_pan'),      # RenderImpl, after the view centre is stored: apply the pan
    0x100b553c: (bytes.fromhex('c0770710'),                 'ptr',   'cave_key'),      # FfxiDB vtable slot OnKey (+0x78): WindowerPlugin::OnKey default -> the cave
    0x1006f60f: (bytes.fromhex('8b8794000000'),             'jmp5',  'cave_hover'),    # dot drawer, the pointer on a dot: the full map names it in its own label
    0x1006f5fd: (bytes.fromhex('f30f594f08'),               'jmp5',  'cave_radius'),   # dot drawer, the hover radius: grown
}
# help text: the stock copies 0x43f bytes from .rdata 0x100ad5f8 with
# `mov ecx,0x10f; rep movsd; movsw; movsb` at two sites (OnLoad 0x1006a3d8..,
# help getter 0x10070180..).  Each site is re-pointed at co_help (the imm32
# already carries a stock base relocation, which now relocates the cave
# address instead) and its length constants rewritten.
#   va of the imm32 -> (expected bytes, kind)   kind: 'len' = text length,
#   'len4' = length/4 (rep count), 'ptr' = address of co_help
HELP_SITES = {
    0x1006a3e6: ('3f040000', 'len'),  0x1006a40d: ('0f010000', 'len4'),
    0x1006a414: ('3f040000', 'len'),  0x1006a41f: ('f8d50a10', 'ptr'),
    0x1006a42d: ('3f040000', 'len'),
    0x10070195: ('3f040000', 'len'),  0x100701bf: ('0f010000', 'len4'),
    0x100701c6: ('3f040000', 'len'),  0x100701d1: ('f8d50a10', 'ptr'),
    0x100701de: ('3f040000', 'len'),
}
# the dot-clip hook overwrites a whole straight-line window up to this address
DOTCLIP_END = 0x1006f268
DOTCLIP_START_SIG = bytes.fromhex('f30f59c9')   # mulss xmm1,xmm1

def die(msg):
    sys.stderr.write('error: ' + msg + '\n'); sys.exit(1)

def main():
    if len(sys.argv) != 3:
        die(__doc__)
    inp, outp = sys.argv[1:3]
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
    sect_tab    = opt + optsz
    reloc_dir   = opt + 96 + 5 * 8          # IMAGE_DIRECTORY_ENTRY_BASERELOC
    if struct.unpack_from('<H', d, pe + 22)[0] & 0x0001:
        die('DLL has relocations stripped; cannot add cave relocations')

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
    for va, (orig, kind) in HELP_SITES.items():
        if bytes(d[va_off(va):va_off(va)+4]) != bytes.fromhex(orig):
            die('help site %08x does not match expected bytes' % va)

    cave_va = base + align(max(s['va'] + s['vs'] for s in secs), sect_align)

    # assemble the cave at its load address, then twice more with the cave
    # address and the stock image base shifted: the dwords that follow a
    # shift are absolute references (into the cave or into the stock image)
    # and need base relocations.
    code, syms = assemble(cave_va, base)
    p_cave, _  = assemble(cave_va + CAVE_PROBE, base)
    p_stock, _ = assemble(cave_va, base + STOCK_PROBE)
    abs_offs = find_absolute_refs(code, p_cave, CAVE_PROBE, p_stock, STOCK_PROBE)

    # new relocation table = the stock table followed by blocks for the cave,
    # placed after the code in .sqmod; the directory is repointed to it.
    old_rva, old_size = struct.unpack_from('<II', d, reloc_dir)
    old_tab = bytes(d[va_off(base + old_rva) : va_off(base + old_rva) + old_size])
    stock_relocs = walk_reloc_table(old_tab)   # sanity: it must parse exactly to its size
    for va, (orig, kind, label) in HOOKS.items():
        if kind == 'ptr' and va - base not in stock_relocs:
            die('pointer hook %08x has no stock base relocation' % va)
    cave_rva = cave_va - base
    tab_off = align(len(code), 4)
    table = old_tab + reloc_blocks([cave_rva + o for o in abs_offs])
    bin_ = code + b'\0' * (tab_off - len(code)) + table
    struct.pack_into('<II', d, reloc_dir, cave_rva + tab_off, len(table))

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
        if kind == 'ptr':              # a vtable slot: the loader relocates it
            struct.pack_into('<I', d, o, target)
        elif orig is None:             # dot-clip window
            n = DOTCLIP_END - va
            rel = target - (va + 5)
            d[o:o+n] = b'\xe9' + struct.pack('<i', rel) + b'\x90' * (n - 5)
        else:
            n = len(orig)
            op = b'\xe8' if kind == 'call5' else b'\xe9'
            rel = target - (va + 5)
            d[o:o+n] = op + struct.pack('<i', rel) + b'\x90' * (n - 5)

    # help text sites
    for va, value in help_values(syms).items():
        struct.pack_into('<I', d, va_off(va), value)

    open(outp, 'wb').write(d)
    verify(outp, cave_va, syms, {cave_rva + o for o in abs_offs}, old_tab)
    print('patched -> %s  (+%d-byte .sqmod at %08x, %d cave relocations)'
          % (outp, len(bin_), cave_va, len(abs_offs)))

def align(v, a):
    return (v + a - 1) // a * a

def help_values(syms):
    """va -> dword for every HELP_SITES entry, from the assembled co_help."""
    n = syms['co_help_end'] - syms['co_help']
    if n % 4 != 3:
        die('co_help length %d is not 3 mod 4 (the stock copy tail is movsw+movsb)' % n)
    if n > 0xffff:
        die('co_help too long')
    out = {}
    for va, (orig, kind) in HELP_SITES.items():
        out[va] = {'len': n, 'len4': n // 4, 'ptr': syms['co_help']}[kind]
    return out

def assemble(cave_va, image_base):
    nasm = shutil.which('nasm') or '/opt/homebrew/bin/nasm'
    with tempfile.TemporaryDirectory() as td:
        shutil.copy(os.path.join(HERE, 'cave.asm'), os.path.join(td, 'cave.asm'))
        shutil.copy(os.path.join(HERE, 'rs_api.inc'), os.path.join(td, 'rs_api.inc'))
        wrapper = ('%%define CAVE_VA 0x%08x\n'
                   '%%define IMAGE_BASE 0x%08x\n'
                   '[map all cave.map]\n'
                   '%%include "cave.asm"\n') % (cave_va, image_base)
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
                     'tramp_frame', 'cave_dotclip', 'co_render', 'cave_unload',
                     'co_load_hook', 'cave_save', 'cave_mapgate', 'rs_ensure',
                     'co_help', 'co_help_end'):
            if need not in syms:
                die('symbol %s missing from map' % need)
        return bindata, syms

def find_absolute_refs(code, p_cave, d_cave, p_stock, d_stock):
    """Offsets of every dword in `code` that is an absolute address.

    `p_cave` is the same source assembled with the cave moved by d_cave;
    `p_stock` with the stock image base (IMAGE_BASE) moved by d_stock. For
    each dword, how it reacted to the two shifts says what it is:
      +d_cave / unchanged  absolute cave address      -> relocate
      unchanged / +d_stock absolute stock address     -> relocate
      -d_cave / +d_stock   rel32 from cave into stock -> nothing (they move
                           together at load time)
    Any other change is something position-dependent we do not understand."""
    n = len(code)
    if len(p_cave) != n or len(p_stock) != n:
        die('probe assembly differs in size')
    mask = 0xffffffff
    absolute, covered = [], set()
    i = 0
    while i + 4 <= n:
        a = struct.unpack_from('<I', code, i)[0]
        b = struct.unpack_from('<I', p_cave, i)[0]
        c = struct.unpack_from('<I', p_stock, i)[0]
        if a == b and a == c:
            i += 1; continue
        k1, k2 = (b - a) & mask, (c - a) & mask
        if (k1, k2) == (d_cave, 0) or (k1, k2) == (0, d_stock):
            absolute.append(i)
        elif (k1, k2) == ((-d_cave) & mask, d_stock):
            pass                                    # rel32 into stock code
        else:
            i += 1; continue                        # not a dword boundary
        covered.update(range(i, i + 4)); i += 4
    stray = [i for i in range(n)
             if (code[i] != p_cave[i] or code[i] != p_stock[i]) and i not in covered]
    if stray:
        die('cave has position-dependent bytes that are not plain absolute '
            'dwords at offsets %s' % ', '.join('0x%x' % o for o in stray[:8]))
    if not absolute:
        die('no absolute references found in the cave (probe failed?)')
    return absolute

def reloc_blocks(rvas):
    """IMAGE_BASE_RELOCATION blocks (type 3 HIGHLOW) for the given RVAs."""
    pages = {}
    for r in rvas:
        pages.setdefault(r & ~0xfff, []).append(r & 0xfff)
    out = b''
    for page in sorted(pages):
        ents = [0x3000 | o for o in sorted(pages[page])]
        if len(ents) % 2:
            ents.append(0)                      # IMAGE_REL_BASED_ABSOLUTE pad
        out += struct.pack('<II', page, 8 + 2 * len(ents))
        out += b''.join(struct.pack('<H', e) for e in ents)
    return out

def walk_reloc_table(tab):
    """-> set of HIGHLOW RVAs in a relocation table; dies if it is malformed."""
    rvas, p = set(), 0
    while p < len(tab):
        if p + 8 > len(tab):
            die('relocation table truncated')
        page, size = struct.unpack_from('<II', tab, p)
        if size < 8 or size % 4 or p + size > len(tab):
            die('relocation block at %#x malformed' % p)
        for q in range(p + 8, p + size, 2):
            e = struct.unpack_from('<H', tab, q)[0]
            kind, off = e >> 12, e & 0xfff
            if kind == 3:
                rvas.add(page + off)
            elif kind != 0:
                die('unexpected relocation type %d' % kind)
        p += size
    return rvas

def verify(path, cave_va, syms, cave_reloc_rvas, old_tab):
    """Self-check the written file: every hook site must now hold a 5-byte
    rel32 branch whose target is exactly its cave label (or, for a pointer
    hook, the label's address), the cave's new
    section must be present and mapped, and the relocation directory must
    carry the stock table plus exactly the cave's absolute references."""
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
        if kind == 'ptr':
            if struct.unpack_from('<I', d, o)[0] != syms[label]:
                die('verify: pointer hook %08x does not hold %s' % (va, label))
            continue
        op = d[o]
        if op not in (0xE8, 0xE9):
            die('verify: hook %08x not a branch' % va)
        rel = struct.unpack_from('<i', d, o + 1)[0]
        if va + 5 + rel != syms[label]:
            die('verify: hook %08x does not reach %s' % (va, label))
    for va, value in help_values(syms).items():
        if struct.unpack_from('<I', d, off(va))[0] != value:
            die('verify: help site %08x not patched' % va)
    # relocations: stock table intact, cave entries exactly as computed
    rva, size = struct.unpack_from('<II', d, pe + 24 + 96 + 5 * 8)
    tab = d[off(base + rva) : off(base + rva) + size]
    if tab[:len(old_tab)] != old_tab:
        die('verify: stock relocation table not preserved')
    sq = next(s for s in secs if s[0] == b'.sqmod')
    in_cave = {r for r in walk_reloc_table(tab) if sq[1] <= r < sq[1] + sq[2]}
    if in_cave != cave_reloc_rvas:
        die('verify: cave relocations mismatch (%d in table, %d expected)'
            % (len(in_cave), len(cave_reloc_rvas)))
    print('verify: %d/%d hooks reach their cave labels; %d help sites patched; '
          '.sqmod present; %d cave relocations'
          % (len(HOOKS), len(HOOKS), len(HELP_SITES), len(in_cave)))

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
