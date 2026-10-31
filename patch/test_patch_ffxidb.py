#!/usr/bin/env python3
"""Unit tests for the parts of patch_ffxidb.py that can be wrong silently.

The patcher self-verifies every edit against the stock bytes when it runs, but
the relocation machinery (the missing-relocation crash of 2026-10-21) and the
help-text length rule only show up in game. These tests pin them down without
a DLL.  Run:  python3 -I -m unittest patch/test_patch_ffxidb.py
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

    def test_values_per_site(self):
        syms = {'co_help': 0x10d5300, 'co_help_end': 0x10d5300 + 0x47b}  # 0x47b % 4 == 3
        vals = P.help_values(syms)
        self.assertEqual(set(vals), set(P.HELP_SITES))
        for va, (orig, kind) in P.HELP_SITES.items():
            self.assertEqual(vals[va], {'len': 0x47b, 'len4': 0x47b // 4, 'ptr': 0x10d5300}[kind])

    def test_rejects_wrong_remainder(self):
        syms = {'co_help': 0x10d5300, 'co_help_end': 0x10d5300 + 0x47c}
        with self.assertRaises(SystemExit):
            P.help_values(syms)

    def test_stock_length_has_the_same_remainder(self):
        # the stock text is 0x43f bytes; the cave's must keep that property
        self.assertEqual(0x43f % 4, 3)


class HookTable(unittest.TestCase):
    def test_every_hook_fits_a_five_byte_branch(self):
        for va, (orig, kind, label) in P.HOOKS.items():
            if kind == 'ptr':
                # a vtable slot: exactly one absolute dword is repointed
                self.assertEqual(len(orig), 4, hex(va))
                continue
            if orig is not None:
                self.assertGreaterEqual(len(orig), 5, hex(va))
            self.assertIn(kind, ('call5', 'jmp5'))

    def test_hook_sites_do_not_overlap(self):
        spans = sorted((va, va + (len(orig) if orig else P.DOTCLIP_END - va))
                       for va, (orig, kind, label) in P.HOOKS.items())
        for (a0, a1), (b0, b1) in zip(spans, spans[1:]):
            self.assertLessEqual(a1, b0, '%x overlaps %x' % (a0, b0))

    def test_shim_labels_exist_in_cave_source(self):
        src = open(os.path.join(os.path.dirname(P.__file__), 'cave.asm')).read()
        for va, (orig, kind, label) in P.HOOKS.items():
            self.assertIn('\n%s:' % label, src, label)


if __name__ == '__main__':
    unittest.main()
