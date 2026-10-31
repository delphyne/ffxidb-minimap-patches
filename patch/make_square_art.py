#!/usr/bin/env python3
"""Generate the square minimap artwork for the FFXIDB square-mode patch.

Produces two PNGs that mirror the plugin's existing round art (resources 101 and 102),
plus a text file the Rust build embeds alongside them:
  square_frame.png   (248x248, RGBA)  - square border + "N" compass tab, from the round frame
  square_mask.png    (200x200, RGBA)  - filled square alpha mask (replaces the circular mask)
  square_insets.txt  four floats: the visible frame line's margins as fractions of the
                     texture (top, top+bottom, left, left+right), see frame_insets()

Pure standard library (zlib only). usage:
  make_square_art.py <round_frame_101.png> <out_dir>
"""
import sys, struct, zlib, os

def load_rgba(p):
    d = open(p, 'rb').read(); i = 8; idat = b''; w = h = 0
    while i < len(d):
        n, = struct.unpack('>I', d[i:i+4]); t = d[i+4:i+8]; c = d[i+8:i+8+n]
        if t == b'IHDR':
            w, h = struct.unpack('>II', c[:8]); assert c[8] == 8 and c[9] == 6
        elif t == b'IDAT': idat += c
        i += 12 + n
    raw = zlib.decompress(idat); bpp = 4; st = w * bpp
    px = bytearray(); prev = bytearray(st)
    for y in range(h):
        f = raw[y*(st+1)]; line = bytearray(raw[y*(st+1)+1:(y+1)*(st+1)])
        for x in range(st):
            a = line[x-bpp] if x >= bpp else 0; b = prev[x]; c = prev[x-bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x]+a) & 255
            elif f == 2: line[x] = (line[x]+b) & 255
            elif f == 3: line[x] = (line[x]+(a+b)//2) & 255
            elif f == 4:
                pr = a+b-c; pa, pb, pc = abs(pr-a), abs(pr-b), abs(pr-c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        px += line; prev = line
    return w, h, px

def save_rgba(p, w, h, px):
    raw = b''.join(b'\0' + bytes(px[y*w*4:(y+1)*w*4]) for y in range(h))
    def ch(t, c): return struct.pack('>I', len(c)) + t + c + struct.pack('>I', zlib.crc32(t+c) & 0xffffffff)
    open(p, 'wb').write(b'\x89PNG\r\n\x1a\n'
        + ch(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0))
        + ch(b'IDAT', zlib.compress(raw, 9)) + ch(b'IEND', b''))

def frame_insets(w, h, px):
    """Visible extent of the frame art inside its texture, as fractions of the
    texture size: (top, top+bottom, left, left+right).  The engine stretches the
    whole texture over the frame quad, so the overlay anchors to quad +/- these
    times the quad size rather than to the quad edge.  Only solid pixels
    (alpha >= 200) count: the art has a faint 5 px glow (alpha 46) outside the
    navy line and a white fade inside it, and the line is what reads as the
    frame edge."""
    a = lambda x, y: px[(y*w+x)*4+3]
    rows = [y for y in range(h) if any(a(x, y) >= 200 for x in range(w))]
    cols = [x for x in range(w) if any(a(x, y) >= 200 for y in range(h))]
    t, b = rows[0], h - 1 - rows[-1]
    l, r = cols[0], w - 1 - cols[-1]
    return t / h, (t + b) / h, l / w, (l + r) / w

if __name__ == '__main__':
    round_frame, outdir = sys.argv[1], sys.argv[2]
    os.makedirs(outdir, exist_ok=True)
    w, h, px = load_rgba(round_frame)
    assert (w, h) == (248, 248)
    P = lambda x, y: tuple(px[(y*w+x)*4:(y*w+x)*4+4])
    C = 124

    # ---- square frame: remap the ring's radial profile onto Chebyshev distance ----
    # The ring is centred between pixels, at (123.5, 123.5): its solid line is
    # cols 19..23 and 224..228.  Distances are measured from there (half-integers)
    # so the square line lands on the same columns and rows on all four sides.
    profile = {C - 0.5 - x: P(x, C) for x in range(0, C)}   # distance-from-centre -> RGBA along the ring
    fr = bytearray(w*h*4)
    for y in range(h):
        for x in range(w):
            d = max(abs(x - C + 0.5), abs(y - C + 0.5))
            fr[(y*w+x)*4:(y*w+x)*4+4] = bytes(profile.get(d, (0, 0, 0, 0)))
    # copy the original "N" compass tab (dark blob + white glyph) onto the top edge.
    # Columns 103..144 hold the trapezoid; outside that the ring's arms curve down
    # into the map area, so they are left out.
    for y in range(14, 38):
        for x in range(103, 145):
            r, g, b, a = P(x, y)
            if a == 0: continue
            if (r < 90 and g < 110) or (113 <= x <= 135 and 22 <= y <= 33 and r > 90):
                fr[(y*w+x)*4:(y*w+x)*4+4] = bytes((r, g, b, a))
    save_rgba(os.path.join(outdir, 'square_frame.png'), w, h, fr)
    with open(os.path.join(outdir, 'square_insets.txt'), 'w') as f:
        f.write(' '.join('%.6f' % v for v in frame_insets(w, h, fr)) + '\n')

    # ---- square mask: 200x200 opaque white with a 3px soft edge (matches the vignette) ----
    MW = MH = 200
    mk = bytearray(MW*MH*4)
    for y in range(MH):
        for x in range(MW):
            edge = min(x, y, MW-1-x, MH-1-y)
            a = 255 if edge >= 3 else int(255 * (edge + 1) / 4)
            mk[(y*MW+x)*4:(y*MW+x)*4+4] = bytes((255, 255, 255, a))
    save_rgba(os.path.join(outdir, 'square_mask.png'), MW, MH, mk)
    print("wrote square_frame.png (248x248), square_mask.png (200x200) and square_insets.txt to", outdir)
