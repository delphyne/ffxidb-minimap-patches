#!/usr/bin/env python3
"""Cut a byte signature for code at a load address in a PE (FFXIDB.dll,
Hook.dll), in the Windower style the patcher and ffxidb_rs use: hex pairs,
`??` for a byte that must not be pinned. Every rel32 of a call/jmp/jcc and
every imm32/disp32 that falls inside the image is wildcarded (they move
between builds and with relocation); the rest is kept. Reports how many
times the result matches in .text: a usable signature matches once.

usage: sigs.py <dll> <va> <nbytes> [<va> <nbytes> ...]
  e.g. sigs.py FFXIDB.dll 10071969 40        the ApplySettings hook site

Start every window on an instruction boundary (the disassembly drives the
wildcarding) and extend it until the match is unique; the patcher's
HOOK_SITES want the displaced instructions spelled out at the front.
Needs GNU objdump (binutils).
"""
import sys, re, struct, subprocess
dll = sys.argv[1]
d = open(dll, 'rb').read()
pe = struct.unpack_from('<I', d, 0x3c)[0]
nsec = struct.unpack_from('<H', d, pe+6)[0]; optsz = struct.unpack_from('<H', d, pe+20)[0]; opt = pe+24
base = struct.unpack_from('<I', d, opt+28)[0]; img_size = struct.unpack_from('<I', d, opt+56)[0]
secs = []
for i in range(nsec):
    nm, vs, va, rs, ro = struct.unpack_from('<8sIIII', d, opt+optsz+i*40)
    secs.append((nm.rstrip(b'\0').decode(), va, vs, rs, ro))
def va2off(va):
    for nm, sva, vs, rs, ro in secs:
        if base+sva <= va < base+sva+max(vs, rs): return ro + (va-base-sva)
text = [s for s in secs if s[0] == '.text'][0]
text_bytes = d[text[4]:text[4]+text[3]]
def is_addr(v): return base <= v < base+img_size
def sig_for(va, n):
    out = subprocess.run(['objdump', '-d', '-M', 'intel', '--insn-width=16', '--start-address=0x%x' % va,
                          '--stop-address=0x%x' % (va+n), dll], capture_output=True, text=True).stdout
    mask = bytearray(n)   # 1 = fixed
    for i in range(n): mask[i] = 1
    for line in out.splitlines():
        m = re.match(r'\s*([0-9a-f]+):\s+((?:[0-9a-f]{2} )+)\s*(.*)$', line)
        if not m: continue
        at = int(m.group(1), 16); bs = bytes.fromhex(m.group(2).replace(' ', '')); asm = m.group(3)
        # rel32 branches: e8/e9 rel32, 0f 8x rel32
        if bs[:1] in (b'\xe8', b'\xe9') and len(bs) >= 5:
            for k in range(1, 5): mask[at-va+k] = 0
        elif bs[:1] == b'\x0f' and len(bs) >= 6 and 0x80 <= bs[1] <= 0x8f:
            for k in range(2, 6): mask[at-va+k] = 0
        # any 4-byte little-endian value inside the instruction that is an image address
        for k in range(len(bs)-3):
            v = struct.unpack_from('<I', bs, k)[0]
            if is_addr(v):
                for j in range(k, k+4):
                    if at-va+j < n: mask[at-va+j] = 0
    o = va2off(va); bs = d[o:o+n]
    sig = ''.join(('%02X' % bs[i]) if mask[i] else '??' for i in range(n))
    # uniqueness in .text
    pat = re.compile(b''.join(re.escape(bytes([bs[i]])) if mask[i] else b'.' for i in range(n)), re.S)
    hits = [text[1]+base+m.start() for m in pat.finditer(text_bytes)]
    return sig, hits
args = sys.argv[2:]
for va, n in zip(args[::2], args[1::2]):
    va = int(va, 16); n = int(n, 0)
    sig, hits = sig_for(va, n)
    print('%08x +%d  hits=%d %s\n   %s' % (va, n, len(hits), ' '.join('%08x' % h for h in hits[:6]), sig))
