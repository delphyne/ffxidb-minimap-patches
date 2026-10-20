# usage: strref.py <dll> <decompiled.c> <string>...  -> VA of each string and functions referencing it
import sys, struct, re
dll, cfile = sys.argv[1], sys.argv[2]
d = open(dll,'rb').read()
pe = struct.unpack_from('<I', d, 0x3c)[0]
nsec = struct.unpack_from('<H', d, pe+6)[0]; optsz = struct.unpack_from('<H', d, pe+20)[0]
base = struct.unpack_from('<I', d, pe+24+28)[0]
secs=[]; off = pe+24+optsz
for i in range(nsec):
    name,vs,va,rs,ro = struct.unpack_from('<8sIIII', d, off+i*40); secs.append((va,vs,ro,rs))
def off2va(o):
    for sva,vs,ro,rs in secs:
        if ro<=o<ro+rs: return base+sva+(o-ro)
src = open(cfile, encoding='utf-8', errors='replace').read()
# map function header positions
hdrs = [(m.start(), m.group(1), m.group(2)) for m in re.finditer(r'^// (\S+) @ ([0-9a-f]+) ', src, re.M)]
starts=[h[0] for h in hdrs]
import bisect
def func_at(pos):
    i = bisect.bisect_right(starts,pos)-1
    return hdrs[i][1]+'@'+hdrs[i][2] if i>=0 else '?'
for s in sys.argv[3:]:
    for enc,label in ((s.encode(),'A'),(s.encode('utf-16le'),'W')):
        for m in re.finditer(re.escape(enc), d):
            va = off2va(m.start())
            if va is None: continue
            refs = sorted({func_at(x.start()) for x in re.finditer(r'(?:DAT|s|u|PTR)_[A-Za-z0-9_.]*?%08x' % va, src)})
            # also look for the literal text
            refs2 = sorted({func_at(x.start()) for x in re.finditer(re.escape(s[:40]), src)}) if label=='A' else []
            print(f"{s!r:36} {label} VA={va:08x} refs_by_addr={refs} refs_by_text={refs2[:8]}")
