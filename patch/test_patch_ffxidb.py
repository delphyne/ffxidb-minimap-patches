#!/usr/bin/env python3
"""Unit tests for the parts of patch_ffxidb.py that can be wrong silently.

The patcher self-verifies every edit against the stock bytes when it runs, but
the relocation machinery (the missing-relocation crash of 2026-10-21), the
help-text length rule and the signature resolution only show up in game.
These tests pin them down without a DLL (one opt-in test uses a stock DLL
named by FFXIDB_DLL).  Run:  python3 -I -m unittest patch/test_patch_ffxidb.py
"""
import os, struct, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import patch_ffxidb as P


def dw(*vals):
    return b''.join(struct.pack('<I', v & 0xffffffff) for v in vals)


class RelocClassification(unittest.TestCase):
    """find_absolute_refs reads three assemblies of the same source and
    classifies every dword by how it moved."""

    CAVE, STOCK = 0x1000, 0x2000

    def probe(self, cave_abs, stock_abs, rel32, const):
        """Build (code, p_cave, p_stock) for one dword of each kind."""
        def image(dc, ds):
            return dw(cave_abs + dc,          # absolute cave address
                      stock_abs + ds,         # absolute stock address
                      rel32 - dc + ds,        # rel32 from cave into stock
                      const)                  # plain constant
        return image(0, 0), image(self.CAVE, 0), image(0, self.STOCK)

    def test_classifies_cave_and_stock_absolutes_only(self):
        code, pc, ps = self.probe(0x10d5100, 0x10014600, 0x1234, 7)
        offs = P.find_absolute_refs(code, pc, self.CAVE, ps, self.STOCK)
        self.assertEqual(offs, [0, 4])

    def test_dies_on_position_dependent_junk(self):
        code, pc, ps = self.probe(0x10d5100, 0x10014600, 0x1234, 7)
        # a byte that changed in a way no dword explains
        bad = bytearray(pc); bad[13] ^= 0x55
        with self.assertRaises(SystemExit):
            P.find_absolute_refs(code, bytes(bad), self.CAVE, ps, self.STOCK)

    def test_dies_when_nothing_is_absolute(self):
        code = dw(1, 2, 3)
        with self.assertRaises(SystemExit):
            P.find_absolute_refs(code, code, self.CAVE, code, self.STOCK)

    def test_unaligned_absolute_is_found(self):
        # an absolute dword at offset 1 (e.g. after a `push` opcode)
        def image(dc):
            return b'\x68' + dw(0x10d5200 + dc) + b'\xc3'
        offs = P.find_absolute_refs(image(0), image(self.CAVE), self.CAVE, image(0), self.STOCK)
        self.assertEqual(offs, [1])


class RelocTable(unittest.TestCase):
    def test_blocks_round_trip_and_pad_to_dword(self):
        rvas = [0xd5004, 0xd5010, 0xd5ffc, 0xd6000, 0xd7104]
        tab = P.reloc_blocks(rvas)
        self.assertEqual(P.walk_reloc_table(tab), set(rvas))
        # three pages, each block a multiple of 4 bytes
        p = 0; blocks = 0
        while p < len(tab):
            page, size = struct.unpack_from('<II', tab, p)
            self.assertEqual(size % 4, 0)
            self.assertEqual(page & 0xfff, 0)
            p += size; blocks += 1
        self.assertEqual(blocks, 3)

    def test_walk_rejects_truncated_tables(self):
        tab = P.reloc_blocks([0x1000])
        with self.assertRaises(SystemExit):
            P.walk_reloc_table(tab[:-2])

    def test_walk_rejects_unknown_types(self):
        tab = struct.pack('<II', 0x1000, 12) + struct.pack('<HH', 0xA004, 0)
        with self.assertRaises(SystemExit):
            P.walk_reloc_table(tab)


class HelpText(unittest.TestCase):
    """The stock copy is `rep movsd; movsw; movsb`, so the length must be
    3 mod 4 and every site gets the right constant."""
    SITES = {0x1006a3e6: 'len', 0x1006a40d: 'len4', 0x1006a41f: 'ptr', 0x1006a42d: 'len'}

    def test_values_per_site(self):
        syms = {'co_help': 0x10d5300, 'co_help_end': 0x10d5300 + 0x47b}  # 0x47b % 4 == 3
        vals = P.help_values(syms, self.SITES)
        self.assertEqual(set(vals), set(self.SITES))
        for va, kind in self.SITES.items():
            self.assertEqual(vals[va], {'len': 0x47b, 'len4': 0x47b // 4, 'ptr': 0x10d5300}[kind])

    def test_rejects_wrong_remainder(self):
        syms = {'co_help': 0x10d5300, 'co_help_end': 0x10d5300 + 0x47c}
        with self.assertRaises(SystemExit):
            P.help_values(syms, self.SITES)

    def test_stock_length_has_the_same_remainder(self):
        # the stock text is 0x43f bytes; the cave's must keep that property
        self.assertEqual(0x43f % 4, 3)


class HookTable(unittest.TestCase):
    def test_every_hook_fits_a_five_byte_branch(self):
        for label, kind, size, sig in P.HOOK_SITES:
            self.assertGreaterEqual(size, 5, label)
            self.assertIn(kind, ('call5', 'jmp5'), label)
            self.assertGreaterEqual(len(sig) // 2, size, label)

    def test_displaced_bytes_are_spelled_out(self):
        """The bytes a hook replaces are the ones the cave replays, so the
        signature must pin them, except a rel32 the cave recomputes: the dot
        clip window's closing call (the cave re-does the computation) and
        the loader's displaced jz (its target is a RETURNS entry)."""
        for label, kind, size, sig in P.HOOK_SITES:
            fixed = {'cave_dotclip': size - 5, 'co_load_hook': size - 4}.get(label, size)
            self.assertNotIn('??', sig[:2 * fixed], label)

    def test_signatures_parse_and_labels_are_unique(self):
        labels = [h[0] for h in P.HOOK_SITES] + [P.VTABLE_HOOK[0]]
        self.assertEqual(len(labels), len(set(labels)))
        for label, kind, size, sig in P.HOOK_SITES:
            P.sig_regex(sig)
        for name, how in P.RETURNS.items():
            if how[0] == 'sig':
                P.sig_regex(how[2])
            else:
                self.assertIn(how[1], labels, name)

    def test_shim_labels_and_defines_exist_in_cave_source(self):
        src = open(os.path.join(os.path.dirname(P.__file__), 'cave.asm')).read()
        for label in [h[0] for h in P.HOOK_SITES] + [P.VTABLE_HOOK[0]]:
            self.assertIn('\n%s:' % label, src, label)
        for name in list(P.RETURNS) + list(P.IMPORTS):
            self.assertIn('STOCK(RVA_%s)' % name, src, name)


def fake_pe(text, rdata, data):
    """A minimal PE32 image: .text at RVA 0x1000, .rdata at 0x80000, .data at
    0xc0000 (file offsets 0x400, 0x400 + len(text) rounded, ...), base
    0x10000000, with an import directory for kernel32!GetModuleHandleW and
    GetProcAddress appended to .rdata and the IAT at the start of .data."""
    base = 0x10000000
    # import directory in .rdata after the caller's bytes
    rd = bytearray(rdata)
    def pad(b):
        return b + b'\0' * ((-len(b)) % 16)
    rd = bytearray(pad(bytes(rd)))
    names_off = len(rd)
    hint_names = [b'\0\0GetModuleHandleW\0', b'\0\0GetProcAddress\0', b'kernel32.dll\0']
    offs = []
    for hn in hint_names:
        offs.append(0x80000 + len(rd)); rd += hn + (b'\0' if len(hn) % 2 else b'')
    ilt_off = len(rd)
    rd += dw(offs[0], offs[1], 0)
    desc_off = len(rd)
    iat_rva = 0xc0000
    rd += dw(ilt_off + 0x80000, 0, 0, offs[2], iat_rva) + b'\0' * 20
    rd = bytes(rd)
    dt = dw(0xdead0001, 0xdead0002, 0) + bytes(data)   # IAT first, then the caller's data
    secs = [(b'.text', 0x1000, text), (b'.rdata', 0x80000, rd), (b'.data', 0xc0000, dt)]
    falign = 0x200
    hdr_size = 0x400
    pe = 0x80
    img = bytearray(hdr_size)
    img[0:2] = b'MZ'; struct.pack_into('<I', img, 0x3c, pe)
    img[pe:pe+4] = b'PE\0\0'
    struct.pack_into('<H', img, pe + 6, len(secs)); struct.pack_into('<H', img, pe + 20, 0xe0)
    opt = pe + 24
    struct.pack_into('<H', img, opt, 0x10b)
    struct.pack_into('<I', img, opt + 28, base); struct.pack_into('<I', img, opt + 32, 0x1000)
    struct.pack_into('<I', img, opt + 36, falign); struct.pack_into('<I', img, opt + 60, hdr_size)
    struct.pack_into('<II', img, opt + 96 + 8, 0x80000 + desc_off, 40)   # import directory
    raw = hdr_size
    body = b''
    for i, (nm, rva, bs) in enumerate(secs):
        rs = (len(bs) + falign - 1) // falign * falign
        struct.pack_into('<8sIIII', img, opt + 0xe0 + i * 40, nm, len(bs), rva, rs, raw)
        body += bs + b'\0' * (rs - len(bs)); raw += rs
    struct.pack_into('<I', img, opt + 56, 0xc0000 + 0x1000)
    return bytearray(bytes(img) + body)


def fixed_bytes(sig):
    """A signature's bytes with wildcards as zero (what a match may hold)."""
    return bytes(0 if sig[i:i+2] == '??' else int(sig[i:i+2], 16) for i in range(0, len(sig), 2))


class Signatures(unittest.TestCase):
    def test_find_unique_wants_exactly_one_match(self):
        hay = b'\0' * 16 + b'\x8b\x45\xec\x83\xf8\x0f' + b'\0' * 16
        self.assertEqual(P.find_unique(hay, 0x1000, '8B45EC83F8??', 'x'), 0x1010)
        with self.assertRaises(SystemExit):
            P.find_unique(hay, 0x1000, 'DEADBEEF', 'x')
        with self.assertRaises(SystemExit):
            P.find_unique(hay + hay, 0x1000, '8B45EC', 'x')
        with self.assertRaises(SystemExit):
            P.sig_regex('????')

    def test_branch_target_decodes_rel32(self):
        text = b'\x90' * 8 + b'\x0f\x84' + struct.pack('<i', 0x127) + b'\x90' * 8
        img = P.Image(fake_pe(text, b'', b''))
        self.assertEqual(P.branch_target(img, 0x10001008, '0F84'), 0x10001008 + 6 + 0x127)
        with self.assertRaises(SystemExit):
            P.branch_target(img, 0x10001008, '0F82')

    def test_import_slots_follow_the_import_directory(self):
        img = P.Image(fake_pe(b'\x90' * 32, b'', b''))
        slots = P.import_slots(img, [b'GetModuleHandleW', b'GetProcAddress'])
        self.assertEqual(slots, {b'GetModuleHandleW': 0x100c0000, b'GetProcAddress': 0x100c0004})
        with self.assertRaises(SystemExit):
            P.import_slots(img, [b'LoadLibraryW'])

    @staticmethod
    def rtti(class_name, vft_slots, rd_rva=0x80000, dt_rva=0xc0000 + 12):
        """(.rdata bytes, .data bytes, vftable VA): a type descriptor in .data,
        its complete object locator and the vftable in .rdata."""
        base = 0x10000000
        td_va = base + dt_rva
        data = dw(0xdeadbeef, 0) + class_name + b'\0'
        col_va = base + rd_rva + 16
        rdata = b'\0' * 16 + dw(0, 0, 0, td_va, 0xdeadbeef) + b'\0' * 12   # COL at +16
        vft_va = base + rd_rva + len(rdata) + 4
        rdata += dw(col_va) + dw(*vft_slots)
        return rdata, data, vft_va

    def test_rtti_vftable_walks_descriptor_locator_vftable(self):
        rdata, data, vft = self.rtti(b'.?AVFfxiDB@@', [0x10001000] * 0x22)
        img = P.Image(fake_pe(b'\x90' * 32, rdata, data))
        self.assertEqual(P.rtti_vftable(img, b'.?AVFfxiDB@@'), vft)
        with self.assertRaises(SystemExit):
            P.rtti_vftable(img, b'.?AVNothing@@')

    def test_find_help_sites_locates_both_copies_and_their_constants(self):
        text_str = b'    ' + P.HELP_MARKER + b'\n' + b'x' * (0x43f - 4 - len(P.HELP_MARKER) - 1)
        self.assertEqual(len(text_str) % 4, 3)
        rdata = b'\0' * 8 + text_str + b'\0' * 8
        txt_va = 0x10080008
        def copy_site():
            # mov ecx,len/4 ... len, len, mov esi,text ... len (the stock shape, loosely)
            return (b'\x90' * 8 + dw(0x43f) + b'\x90' * 20 + b'\xb9' + dw(0x43f // 4) +
                    b'\x90' * 2 + dw(0x43f) + b'\x90' * 3 + b'\xbe' + dw(txt_va) +
                    b'\x90' * 10 + dw(0x43f) + b'\x90' * 8)
        text = b'\x90' * 16 + copy_site() + b'\xcc' * 32 + copy_site() + b'\x90' * 16
        img = P.Image(fake_pe(text, rdata, b''))
        sites, n = P.find_help_sites(img)
        self.assertEqual(n, 0x43f)
        self.assertEqual(sorted(sites.values()), ['len'] * 6 + ['len4'] * 2 + ['ptr'] * 2)
        # one copy only -> refused
        img1 = P.Image(fake_pe(b'\x90' * 16 + copy_site(), rdata, b''))
        with self.assertRaises(SystemExit):
            P.find_help_sites(img1)

    def test_resolve_on_a_synthetic_image(self):
        """Every hook site, return address, import and help site from an image
        that holds just the signatures' fixed bytes (wildcards zero)."""
        text = bytearray(b'\xcc' * 0x4000)
        pos, where = 0x40, {}
        for label, kind, size, sig in P.HOOK_SITES:
            if label == 'cave_hover':          # the jb the skip target is read from
                text[pos-6:pos] = b'\x0f\x82' + struct.pack('<i', 0x10a)
            where[label] = pos
            fb = fixed_bytes(sig); text[pos:pos+len(fb)] = fb; pos += len(fb) + 0x20
        done_sig = P.RETURNS['R_cmd_done'][2]
        fb = fixed_bytes(done_sig); text[pos:pos+len(fb)] = fb; done_at = pos; pos += len(fb) + 0x20
        # the vtable: slot +0x78 -> a `xor al,al; ret 0xc` default in .text
        onkey = pos; text[pos:pos+5] = bytes.fromhex(P.VTABLE_HOOK[3]); pos += 0x20
        # the help text and its two copies
        text_str = b'    ' + P.HELP_MARKER + b'\n' + b'x' * (0x43f - 4 - len(P.HELP_MARKER) - 1)
        rdata, data, vft = self.rtti(P.VTABLE_HOOK[1], [0x10001000] * 0x1e + [0x10001000 + onkey] + [0x10001000] * 3)
        rd_text_off = len(rdata) + 8
        rdata += b'\0' * 8 + text_str + b'\0' * 8
        txt_va = 0x10080000 + rd_text_off
        for _ in range(2):
            site = (b'\x90' * 8 + dw(0x43f) + b'\x90' * 20 + b'\xb9' + dw(0x43f // 4) + b'\x90' * 2 +
                    dw(0x43f) + b'\x90' * 3 + b'\xbe' + dw(txt_va) + b'\x90' * 10 + dw(0x43f))
            text[pos:pos+len(site)] = site; pos += len(site) + 0x20
        img = P.Image(fake_pe(bytes(text), rdata, data))
        hooks, help_sites, help_len, defs = P.resolve(img)
        T = 0x10001000
        self.assertEqual(help_len, 0x43f)
        self.assertEqual(len(help_sites), 10)
        self.assertEqual(len(hooks), len(P.HOOK_SITES) + 1)
        for label, kind, size, sig in P.HOOK_SITES:
            self.assertEqual(hooks[T + where[label]], (size, kind, label))
        self.assertEqual(hooks[vft + 0x78], (4, 'ptr', 'cave_key'))
        self.assertEqual(defs['R_cmd_done'], done_at + 5 + 0x1000)
        self.assertEqual(defs['R_cmd_orig'], where['cave_command'] + 6 + 0x1000)
        self.assertEqual(defs['R_dotclip'], where['cave_dotclip'] + 44 + 0x1000)
        self.assertEqual(defs['R_load_cont'], where['co_load_hook'] + 11 + 0x1000)
        self.assertEqual(defs['R_load_next'], where['co_load_hook'] + 11 + 0x1000)   # rel32 0 in the fixed bytes
        self.assertEqual(defs['R_hover_skip'], where['cave_hover'] + 0x10a + 0x1000)
        self.assertEqual(defs['IAT_GetModuleHandleW'], 0xc0000)
        self.assertEqual(defs['IAT_GetProcAddress'], 0xc0004)

    @unittest.skipUnless(os.environ.get('FFXIDB_DLL'), 'set FFXIDB_DLL=/path/to/stock/FFXIDB.dll')
    def test_resolve_against_the_real_dll(self):
        """With a stock DLL at hand: the 1.2.3.17 addresses (another build
        resolves to its own; this checks the signatures still select the
        right sites there by the bytes the cave replays)."""
        img = P.Image(bytearray(open(os.environ['FFXIDB_DLL'], 'rb').read()))
        hooks, help_sites, help_len, defs = P.resolve(img)
        self.assertEqual(help_len, 0x43f)
        self.assertEqual(len(hooks), 16)
        self.assertEqual(len(help_sites), 10)
        if P.KNOWN_BUILDS.get(__import__('hashlib').md5(img.d).hexdigest()) == '1.2.3.17':
            self.assertEqual(hooks[0x10071969], (6, 'call5', 'cave_apply'))
            self.assertEqual(hooks[0x1006e72c], (44, 'jmp5', 'cave_dotclip'))
            self.assertEqual(hooks[0x100b453c], (4, 'ptr', 'cave_key'))
            self.assertEqual(defs['R_cmd_done'], 0x070054)
            self.assertEqual(defs['R_hover_skip'], 0x06ec09)
            self.assertEqual(defs['R_load_next'], 0x03ad9d)
            self.assertEqual(defs['IAT_GetModuleHandleW'], 0x0830ac)
            self.assertIn(0x1006981f, help_sites)


if __name__ == '__main__':
    unittest.main()
