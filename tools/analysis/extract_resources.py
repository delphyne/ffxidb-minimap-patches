#!/usr/bin/env python3
"""Extract the RT_RCDATA PNG resources embedded in FFXIDB.dll.

The minimap's frame, mask, and dot sprites ship as PNGs in the DLL's resource
section. The square-mode art generator needs resource 101 (the round frame) as
`round_frame_101.png`.

usage: extract_resources.py <FFXIDB.dll> <out_dir>
writes <out_dir>/res_<id>.png for each resource, and prints a summary.
"""
import sys, os, struct

def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    dll, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    d = open(dll, 'rb').read()
    pe = struct.unpack_from('<I', d, 0x3c)[0]
    nsec = struct.unpack_from('<H', d, pe + 6)[0]
    optsz = struct.unpack_from('<H', d, pe + 20)[0]
    tab = pe + 24 + optsz
    secs = []
    for i in range(nsec):
        nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, tab + i * 40)
        secs.append((va, ro, rs))

    def rva2off(r):
        for va, ro, rs in secs:
            if va <= r < va + rs:
                return ro + r - va
        return None

    # the resource directory is the 3rd data directory entry
    rsrc_rva = struct.unpack_from('<I', d, pe + 24 + 96 + 2 * 8)[0]
    RO = rva2off(rsrc_rva)

    found = []

    def walk(off, path):
        nnamed, nid = struct.unpack_from('<HH', d, RO + off + 12)
        for i in range(nnamed + nid):
            name, data = struct.unpack_from('<II', d, RO + off + 16 + i * 8)
            label = str(name & 0x7fffffff)
            if data & 0x80000000:
                walk(data & 0x7fffffff, path + [label])
            else:
                drva, size, _ = struct.unpack_from('<III', d, RO + (data & 0x7fffffff))
                o = rva2off(drva)
                blob = d[o:o + size]
                if path and path[0] == '10' and blob[:8] == b'\x89PNG\r\n\x1a\n':
                    rid = path[1]
                    w, h = struct.unpack('>II', blob[16:24])
                    open(os.path.join(out, 'res_%s.png' % rid), 'wb').write(blob)
                    found.append((rid, w, h, size))

    walk(0, [])
    for rid, w, h, size in sorted(found, key=lambda t: int(t[0])):
        print('res_%s.png  %dx%d  %d bytes' % (rid, w, h, size))
    if any(rid == '101' for rid, *_ in found):
        print('\nresource 101 is the round frame; copy res_101.png to round_frame_101.png')
        print('for patch/make_square_art.py')

if __name__ == '__main__':
    main()
