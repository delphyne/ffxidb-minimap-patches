#!/usr/bin/env python3
"""Patch FFXIDB.dll to load ffxidb_rs.dll and hand its hooks to it.

Pipeline:
  1. read the input DLL; find every site the patch touches by byte signature
     (hook sites, the dispatcher epilogue, the help-text copies, the import
     slots, the OnKey vtable slot), each of which must match exactly once
  2. append a new RWX section holding the shim (assembled from cave.asm +
     rs_api.inc with NASM at the section's load address, with the stock
     addresses found in step 1 passed in as defines)
  3. emit base relocations for every absolute address in the shim, so the
     patch survives the DLL being loaded away from its preferred base (it
     always is: polhook and every Windower plugin prefer 0x10000000)
  4. rewrite the call/jump sites in .text to reach the shim
  5. verify every edit

Nothing in the stock .rsrc, the object size, or existing code paths changes:
the square flag lives in unused object padding (this+0x383), and every feature
lives in ffxidb_rs.dll (built from rust/), which the shim loads from the
plugin's own directory. Without that DLL the patched plugin behaves as stock.

No address is hard-coded: a plugin build that only moved code (1.2.3.14 ->
1.2.3.17 was one) patches unchanged, and a build that changed a hooked
routine is refused with the name of the signature that no longer matches.
The signatures were cut from 1.2.3.17 (docs/plugin-internals.md,
"Signatures"); the addresses in comments are that build's.

usage: patch_ffxidb.py <in FFXIDB.dll> <out.dll>
"""
import sys, os, struct, hashlib, subprocess, shutil, tempfile, re

# Builds the patch has been applied to, for the report; an unknown md5 is
# not refused, the signatures decide.
KNOWN_BUILDS = {
    '9f2b05108d6ceed113fae1f1f2755498': '1.2.3.14',
    '06ac62fec291e6a4c3b6939731287363': '1.2.3.17',
}
# probe shifts used to find the cave's absolute references: the cave is
# assembled once more with its own address moved by CAVE_PROBE, and once more
# with the stock image base (IMAGE_BASE / STOCK() in cave.asm) moved by
# STOCK_PROBE. Dwords that follow one of the shifts are classified from that.
CAVE_PROBE  = 0x00345000
STOCK_PROBE = 0x00230000
HERE = os.path.dirname(os.path.abspath(__file__))

# Hook sites: (cave label, patch kind, bytes replaced, signature).
#   The signature (hex pairs, '??' = any byte) must match exactly once in
#   .text; the site is the start of the match, and `size` bytes there (the
#   instructions the cave replays, or for the dot clip the whole straight-
#   line window) are overwritten with:
#   'call5' : 5-byte call rel32 + NOPs to fill the slot
#   'jmp5'  : 5-byte jmp  rel32 + NOPs to fill the slot
#   The leading bytes of each signature are the displaced instructions, so a
#   match is also the check that the site still holds what the cave replays.
HOOK_SITES = [
    # ApplySettings: `mov eax,[ebp-0x14]; cmp eax,0xf` (1.2.3.17: 10071969)
    ('cave_apply',   'call5', 6,  '8B45EC83F80F761050FF75D88D45D850E8????????83C40CA1????????0F57C08B8E300200000F11'),
    # dispatcher fallthrough into the unknown-subcommand body (1006ff44)
    ('cave_command', 'jmp5',  6,  '8B7DCC8D75C0C745C0????????8B3F8B168D4A018A024284C075F92BD1837F140F8BCF76028B0F52'),
    # LoadMapForZone tail, the unconditional `mov byte [esi+0x238],1` (100731dd)
    ('cave_loadtex', 'call5', 7,  'C68638020000018B422C8B7A248B480485FF74268D41FF3DFE080000771C833C8F0074168B424080'),
    # RenderImpl, stage1 mask bind `push [esi+0xdc]` (100705a9)
    ('tramp_mask',   'call5', 6,  'FFB6DC0000008B86D80000006A01508B00FF90F40000008B86D80000006844030000508B00FF9030'),
    # RenderImpl, ring frame bind `push [esi+0x108]` (1007082b)
    ('tramp_frame',  'call5', 6,  'FFB6080100008B86D80000006A00508B00FF90F40000008B86D80000006804010000508B00FF9030'),
    # dot drawer, the clip window from `mulss xmm1,xmm1` up to the compare
    # with the radius: the whole 44-byte window is replaced (1006e72c..1006e758)
    ('cave_dotclip', 'jmp5',  44, 'F30F59C9F30F59D20F5AC0F30F58CAF20F114424500F5AC10F57C9660F2EC87706F20F51C0EB05E8????????'),
    # RenderImpl tail, `mov eax,[esi+0xd8]` before the final SetTexture(0,0) (10070b57)
    ('co_render',    'call5', 6,  '8B86D80000006A006A00508B00FF90F40000005F5E8B8C247C01000033CCE8????????8BE55DC3C6'),
    # OnUnload, `mov word [ecx+0x380],0` (10069876)
    ('cave_unload',  'call5', 9,  '66C781800300000000C68182030000008B4004508B00FF501068????????508B00FF5010C3CCCCCC'),
    # settings section loader, per child: `mov ecx,[edi+0x18]; test ecx,ecx; jz next` (1003ac6b)
    ('co_load_hook', 'jmp5',  11, '8B4F1885C90F84????????8B018B4030FFD085C00F84????????8378340F8D482076028B0985C90F'),
    # full settings rewrite, right after <global> is created: `mov [ebp-0x244],eax` (10023982)
    ('cave_save',    'call5', 6,  '8985BCFDFFFFC78558FEFFFF????????E8????????8D8D98FEFFFFE8????????8D8D58FEFFFFE8??'),
    # RenderImpl start, the 'map loaded' test `cmp byte [esi+0x238],0` (100700ac)
    ('cave_mapgate', 'call5', 7,  '80BE38020000000F84????????80BE39020000000F84????????80BE3A020000000F84????????8B'),
    # MouseImpl entry `push ebx; mov ebx,esp; sub esp,8` (10071a30)
    ('cave_mouse',   'jmp5',  6,  '538BDC83EC0883E4F883C404558B6B04896C24048BEC6AFF68????????64A100000000505383EC24'),
    # RenderImpl after the view centre store: `mov eax,[eax]; call [eax+0xc8]` (10070166)
    ('cave_pan',     'jmp5',  8,  '8B00FF90C80000008B86D80000006A056A13508B00FF90C80000008B86D80000006A066A14508B00'),
    # dot drawer, hover branch start `mov eax,[edi+0x94]` (1006eaff)
    ('cave_hover',   'jmp5',  6,  '8B87940000006A01C744245400000000C744245000000000508B00FF50048B8F940000008B018B10'),
    # dot drawer, hover radius `mulss xmm1,[edi+8]` (1006eaed)
    ('cave_radius',  'jmp5',  5,  'F30F594F080F5AC9660F2FC80F82????????8B87940000006A01C744245400000000C74424500000'),
]
# The OnKey virtual: FfxiDB's thiscall vtable (found through its RTTI type
# descriptor) has WindowerPlugin::OnKey's default `xor al,al; ret 0xc` in
# slot +0x78, since the stock plugin never overrides it; the slot (which
# already carries a stock base relocation) is repointed at the cave.
VTABLE_HOOK = ('cave_key', b'.?AVFfxiDB@@', 0x78, '32C0C20C00')

# Where the cave resumes the stock code, as cave.asm names them (it gets each
# as `RVA_<name>`):
#   ('after', label)              right after the bytes replaced at that hook
#   ('branch', label, off, opc)   the target of the rel32 branch `opc` at
#                                 hook+off (the displaced jz / the jb before)
#   ('sig', at, signature)        `at` bytes into a unique match of its own
RETURNS = {
    'R_dotclip':     ('after',  'cave_dotclip'),   # the compare with the radius
    'R_cmd_orig':    ('after',  'cave_command'),   # unknown-subcommand handler body
    'R_cmd_done':    ('sig', 5, 'E8????????B0018B4DF464890D00000000595F5E8B4DF033'),  # dispatcher success epilogue: `mov al,1` after the save call
    'R_load_next':   ('branch', 'co_load_hook', 5, '0F84'),  # loader: next sibling (the displaced jz's target)
    'R_load_cont':   ('after',  'co_load_hook'),   # loader: first child in ecx
    'R_mouse_cont':  ('after',  'cave_mouse'),
    'R_pan_cont':    ('after',  'cave_pan'),
    'R_hover_cont':  ('after',  'cave_hover'),
    'R_hover_skip':  ('branch', 'cave_hover', -6, '0F82'),  # past the stock hover label (the jb before the branch)
    'R_radius_cont': ('after',  'cave_radius'),
}
# kernel32 import slots the loader stub calls through (cave.asm IAT_*).
IMPORTS = {'IAT_GetModuleHandleW': b'GetModuleHandleW', 'IAT_GetProcAddress': b'GetProcAddress'}
# The stock help text: the string in .rdata that holds this line. The stock
# copies it into a std::string with `mov esi,text; mov ecx,len/4; rep movsd;
# movsw; movsb` at two sites (OnLoad and the help getter), each carrying the
# length three times and the rep count once; every site is re-pointed at the
# cave's co_help and its constants rewritten.
HELP_MARKER = b'\\cs(255,255,255)p|pos|position <x> <y>\\cr - Sets the minimap x and y positions.'
HELP_WINDOW = (-0x40, 0x14)   # bytes around the text pointer that hold its constants

def die(msg):
    sys.stderr.write('error: ' + msg + '\n'); sys.exit(1)

# ---------------------------------------------------------------------------
# finding things in the image

class Image:
    """A PE file's bytes with its section map."""
    def __init__(self, d):
        self.d = d
        pe = struct.unpack_from('<I', d, 0x3c)[0]
        if d[pe:pe+4] != b'PE\0\0':
            die('not a PE file')
        self.pe = pe
        self.nsec  = struct.unpack_from('<H', d, pe + 6)[0]
        self.optsz = struct.unpack_from('<H', d, pe + 20)[0]
        self.opt   = pe + 24
        self.base        = struct.unpack_from('<I', d, self.opt + 28)[0]
        self.sect_align  = struct.unpack_from('<I', d, self.opt + 32)[0]
        self.file_align  = struct.unpack_from('<I', d, self.opt + 36)[0]
        self.size_hdrs   = struct.unpack_from('<I', d, self.opt + 60)[0]
        self.sect_tab    = self.opt + self.optsz
        self.secs = []
        for i in range(self.nsec):
            off = self.sect_tab + i * 40
            nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, off)
            self.secs.append(dict(name=nm.rstrip(b'\0').decode(), vs=vs, va=va, rs=rs, ro=ro))

    def va_off(self, va):
        for s in self.secs:
            if s['va'] <= va - self.base < s['va'] + max(s['vs'], s['rs']):
                return s['ro'] + (va - self.base - s['va'])
        die('va %08x not mapped' % va)

    def section(self, name):
        """(load address, raw bytes) of a section."""
        for s in self.secs:
            if s['name'] == name:
                return self.base + s['va'], bytes(self.d[s['ro']:s['ro'] + s['rs']])
        die('no %s section' % name)

    def dir_entry(self, index):
        return struct.unpack_from('<II', self.d, self.opt + 96 + index * 8)

def sig_regex(sig):
    """A Windower-style signature ('A1????????85C0') as a bytes regex."""
    if len(sig) % 2 or not re.fullmatch(r'([0-9A-Fa-f]{2}|\?\?)+', sig):
        die('bad signature %r' % sig)
    parts = [sig[i:i+2] for i in range(0, len(sig), 2)]
    if all(p == '??' for p in parts):
        die('signature %r has no fixed byte' % sig)
    return re.compile(b''.join(b'.' if p == '??' else re.escape(bytes.fromhex(p)) for p in parts), re.S)

def find_unique(hay, hay_va, sig, what):
    """The load address of the only match of `sig` in `hay`, or die."""
    hits = [m.start() for m in sig_regex(sig).finditer(hay)]
    if len(hits) != 1:
        die('%s: signature matched %d times (want 1); this FFXIDB.dll build differs where the patch hooks it'
            % (what, len(hits)))
    return hay_va + hits[0]

def find_dwords(hay, hay_va, value):
    """Load addresses of every (unaligned) dword equal to `value` in `hay`."""
    needle = re.escape(struct.pack('<I', value))
    return [hay_va + m.start() for m in re.finditer(needle, hay)]

def branch_target(img, at, opcode):
    """Target of the rel32 branch whose opcode bytes `opcode` sit at `at`."""
    o = img.va_off(at)
    opc = bytes.fromhex(opcode)
    if bytes(img.d[o:o + len(opc)]) != opc:
        die('no %s branch at %08x' % (opcode, at))
    rel = struct.unpack_from('<i', img.d, o + len(opc))[0]
    return at + len(opc) + 4 + rel

def rtti_vftable(img, class_name):
    """The vftable of an MSVC class, through its RTTI: the type descriptor
    (`vftable ptr, spare, name`) is referenced by the complete object
    locator (`sig 0, offset 0, cdOffset, pTypeDescriptor, pClassDescriptor`),
    whose address sits right before the vftable."""
    rd_va, rd = img.section('.rdata')
    d = img.d
    names = [m.start() for m in re.finditer(re.escape(class_name + b'\0'), d)]
    if len(names) != 1:
        die('RTTI name %r found %d times' % (class_name, len(names)))
    # the descriptor is in .data; its VA from the file offset
    td_off = names[0] - 8
    td_va = None
    for s in img.secs:
        if s['ro'] <= td_off < s['ro'] + s['rs']:
            td_va = img.base + s['va'] + (td_off - s['ro'])
    if td_va is None:
        die('RTTI descriptor for %r unmapped' % class_name)
    found = []
    for ref in find_dwords(rd, rd_va, td_va):
        col = ref - 12
        o = img.va_off(col)
        sig, offs, cd = struct.unpack_from('<III', d, o)
        if sig != 0 or offs != 0:
            continue
        for p in find_dwords(rd, rd_va, col):
            found.append(p + 4)
    if len(found) != 1:
        die('vftable of %r: %d candidates' % (class_name, len(found)))
    return found[0]

def import_slots(img, names):
    """{name: IAT slot VA} for by-name imports (any module)."""
    rva, size = img.dir_entry(1)              # IMAGE_DIRECTORY_ENTRY_IMPORT
    out = {}
    p = img.va_off(img.base + rva)
    while True:
        ilt, _, _, name_rva, iat = struct.unpack_from('<IIIII', img.d, p)
        if ilt == 0 and iat == 0:
            break
        i = 0
        while True:
            ent = struct.unpack_from('<I', img.d, img.va_off(img.base + ilt) + 4 * i)[0]
            if ent == 0:
                break
            if not ent & 0x80000000:
                no = img.va_off(img.base + ent) + 2
                nm = bytes(img.d[no:img.d.index(b'\0', no)])
                if nm in names:
                    out[nm] = img.base + iat + 4 * i
            i += 1
        p += 20
    missing = [n for n in names if n not in out]
    if missing:
        die('imports not found: %s' % b', '.join(missing).decode())
    return out

def find_help_sites(img):
    """{va: kind} for the help-text constants, plus the text's length."""
    rd_va, rd = img.section('.rdata')
    tx_va, tx = img.section('.text')
    i = rd.find(HELP_MARKER)
    if i < 0 or rd.find(HELP_MARKER, i + 1) >= 0:
        die('help text not found once in .rdata')
    s = rd.rfind(b'\0', 0, i) + 1
    e = rd.index(b'\0', i)
    n = e - s
    if n % 4 != 3:
        die('stock help text length %#x is not 3 mod 4' % n)
    ptrs = find_dwords(tx, tx_va, rd_va + s)
    if len(ptrs) != 2:
        die('help text referenced %d times in .text (want 2)' % len(ptrs))
    sites = {}
    for p in ptrs:
        lo, hi = max(p + HELP_WINDOW[0], tx_va), min(p + HELP_WINDOW[1], tx_va + len(tx))
        win = tx[lo - tx_va:hi - tx_va]
        lens = find_dwords(win, lo, n)
        reps = [a for a in find_dwords(win, lo, n // 4) if tx[a - tx_va - 1] == 0xb9]  # mov ecx, imm32
        if len(lens) != 3 or len(reps) != 1:
            die('help copy at %08x: %d length and %d count constants (want 3 and 1)' % (p, len(lens), len(reps)))
        sites[p] = 'ptr'
        for a in lens:
            sites[a] = 'len'
        sites[reps[0]] = 'len4'
    return sites, n

def resolve(img):
    """Every stock address the patch needs: the hook sites
    {va: (size, kind, label)}, the help sites {va: kind}, and the cave's
    defines {name: rva}."""
    tx_va, tx = img.section('.text')
    hooks, site_of = {}, {}
    for label, kind, size, sig in HOOK_SITES:
        va = find_unique(tx, tx_va, sig, label)
        hooks[va] = (size, kind, label)
        site_of[label] = (va, size)
    vt = rtti_vftable(img, VTABLE_HOOK[1])
    slot = vt + VTABLE_HOOK[2]
    target = struct.unpack_from('<I', img.d, img.va_off(slot))[0]
    expect = bytes.fromhex(VTABLE_HOOK[3])
    o = img.va_off(target)
    if bytes(img.d[o:o + len(expect)]) != expect:
        die('vtable slot +%#x does not hold the base-class default (the plugin overrides OnKey?)' % VTABLE_HOOK[2])
    hooks[slot] = (4, 'ptr', VTABLE_HOOK[0])
    defs = {}
    for name, how in RETURNS.items():
        if how[0] == 'after':
            va, size = site_of[how[1]]
            defs[name] = va + size
        elif how[0] == 'branch':
            va, _ = site_of[how[1]]
            defs[name] = branch_target(img, va + how[2], how[3])
        else:
            defs[name] = find_unique(tx, tx_va, how[2], name) + how[1]
    for name, imp in import_slots(img, list(IMPORTS.values())).items():
        defs[[k for k, v in IMPORTS.items() if v == name][0]] = imp
    help_sites, help_len = find_help_sites(img)
    return hooks, help_sites, help_len, {k: v - img.base for k, v in defs.items()}

# ---------------------------------------------------------------------------

def main():
    if len(sys.argv) != 3:
        die(__doc__)
    inp, outp = sys.argv[1:3]
    d = bytearray(open(inp, 'rb').read())
    md5 = hashlib.md5(d).hexdigest()
    build = KNOWN_BUILDS.get(md5)
    print('input md5 %s: %s' % (md5, 'known build %s' % build if build else 'unknown build, relying on the signatures'))
    img = Image(d)
    base, sect_align, file_align = img.base, img.sect_align, img.file_align
    pe, opt, nsec, sect_tab, secs = img.pe, img.opt, img.nsec, img.sect_tab, img.secs
    reloc_dir = opt + 96 + 5 * 8          # IMAGE_DIRECTORY_ENTRY_BASERELOC
    if struct.unpack_from('<H', d, pe + 22)[0] & 0x0001:
        die('DLL has relocations stripped; cannot add cave relocations')
    if sect_tab + (nsec + 1) * 40 > img.size_hdrs:
        die('no room in headers for another section entry')
    va_off = img.va_off

    hooks, help_sites, help_len, defs = resolve(img)
    for name in sorted(defs):
        print('  %-22s %08x' % (name, base + defs[name]))
    for va in sorted(hooks):
        print('  %-22s %08x (%s)' % (hooks[va][2], va, hooks[va][1]))

    cave_va = base + align(max(s['va'] + s['vs'] for s in secs), sect_align)

    # assemble the cave at its load address, then twice more with the cave
    # address and the stock image base shifted: the dwords that follow a
    # shift are absolute references (into the cave or into the stock image)
    # and need base relocations.
    code, syms = assemble(cave_va, base, defs)
    p_cave, _  = assemble(cave_va + CAVE_PROBE, base, defs)
    p_stock, _ = assemble(cave_va, base + STOCK_PROBE, defs)
    abs_offs = find_absolute_refs(code, p_cave, CAVE_PROBE, p_stock, STOCK_PROBE)
    if syms['co_help_end'] - syms['co_help'] < help_len:
        die('co_help is shorter than the stock help text')

    # new relocation table = the stock table followed by blocks for the cave,
    # placed after the code in .sqmod; the directory is repointed to it.
    old_rva, old_size = struct.unpack_from('<II', d, reloc_dir)
    old_tab = bytes(d[va_off(base + old_rva) : va_off(base + old_rva) + old_size])
    stock_relocs = walk_reloc_table(old_tab)   # sanity: it must parse exactly to its size
    for va, (size, kind, label) in hooks.items():
        if kind == 'ptr' and va - base not in stock_relocs:
            die('pointer hook %08x has no stock base relocation' % va)
    for va, kind in help_sites.items():
        if kind == 'ptr' and va - base not in stock_relocs:
            die('help text pointer %08x has no stock base relocation' % va)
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
    for va, (size, kind, label) in hooks.items():
        o = va_off(va)
        target = syms[label]
        if kind == 'ptr':              # a vtable slot: the loader relocates it
            struct.pack_into('<I', d, o, target)
        else:
            op = b'\xe8' if kind == 'call5' else b'\xe9'
            rel = target - (va + 5)
            d[o:o+size] = op + struct.pack('<i', rel) + b'\x90' * (size - 5)

    # help text sites
    for va, value in help_values(syms, help_sites).items():
        struct.pack_into('<I', d, va_off(va), value)

    open(outp, 'wb').write(d)
    verify(outp, cave_va, syms, {cave_rva + o for o in abs_offs}, old_tab, hooks, help_sites)
    print('patched -> %s  (+%d-byte .sqmod at %08x, %d cave relocations)'
          % (outp, len(bin_), cave_va, len(abs_offs)))

def align(v, a):
    return (v + a - 1) // a * a

def help_values(syms, help_sites):
    """va -> dword for every help site, from the assembled co_help."""
    n = syms['co_help_end'] - syms['co_help']
    if n % 4 != 3:
        die('co_help length %d is not 3 mod 4 (the stock copy tail is movsw+movsb)' % n)
    if n > 0xffff:
        die('co_help too long')
    out = {}
    for va, kind in help_sites.items():
        out[va] = {'len': n, 'len4': n // 4, 'ptr': syms['co_help']}[kind]
    return out

def assemble(cave_va, image_base, defs):
    nasm = shutil.which('nasm') or '/opt/homebrew/bin/nasm'
    with tempfile.TemporaryDirectory() as td:
        shutil.copy(os.path.join(HERE, 'cave.asm'), os.path.join(td, 'cave.asm'))
        shutil.copy(os.path.join(HERE, 'rs_api.inc'), os.path.join(td, 'rs_api.inc'))
        wrapper = ('%%define CAVE_VA 0x%08x\n'
                   '%%define IMAGE_BASE 0x%08x\n') % (cave_va, image_base)
        for name in sorted(defs):
            wrapper += '%%define RVA_%s 0x%06x\n' % (name, defs[name])
        wrapper += ('[map all cave.map]\n'
                    '%include "cave.asm"\n')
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
        for need in [h[0] for h in HOOK_SITES] + [VTABLE_HOOK[0], 'rs_ensure', 'co_help', 'co_help_end']:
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

def verify(path, cave_va, syms, cave_reloc_rvas, old_tab, hooks, help_sites):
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

    for va, (size, kind, label) in hooks.items():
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
        if d[o+5:o+size] != b'\x90' * (size - 5):
            die('verify: hook %08x slot not NOP-filled' % va)
    for va, value in help_values(syms, help_sites).items():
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
          % (len(hooks), len(hooks), len(help_sites), len(in_cave)))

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
