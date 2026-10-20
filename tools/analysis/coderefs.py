# usage: coderefs.py <dll> <functions.tsv> <va_hex>...  -> code locations whose bytes contain the VA as a little-endian immediate
import sys, struct, bisect
dll, tsv = sys.argv[1], sys.argv[2]
d=open(dll,'rb').read()
pe=struct.unpack_from('<I',d,0x3c)[0];n=struct.unpack_from('<H',d,pe+6)[0];o=pe+24+struct.unpack_from('<H',d,pe+20)[0]
base=struct.unpack_from('<I',d,pe+24+28)[0]
secs=[]
for i in range(n):
    nm,vs,va,rs,ro=struct.unpack_from('<8sIIII',d,o+i*40); secs.append((nm.rstrip(b'\0').decode(),va,ro,rs))
def off2va(x):
    for nm,va,ro,rs in secs:
        if ro<=x<ro+rs: return base+va+(x-ro), nm
    return None,None
funcs=[]
for line in open(tsv):
    p=line.rstrip('\n').split('\t')
    if p[0]=='address': continue
    funcs.append((int(p[0],16),int(p[1]),p[2]))
funcs.sort(); starts=[f[0] for f in funcs]
def fn(va):
    i=bisect.bisect_right(starts,va)-1
    if i>=0 and va < funcs[i][0]+funcs[i][1]: return funcs[i][2]
    return f'<no function; nearest {funcs[i][2] if i>=0 else "?"}>'
for a in sys.argv[3:]:
    va=int(a,16); pat=struct.pack('<I',va); hits=[]
    i=d.find(pat)
    while i!=-1:
        v,nm=off2va(i)
        if v: hits.append(f'{nm}:{v:08x} in {fn(v)}')
        i=d.find(pat,i+1)
    print(f'{a}: '+('; '.join(hits) if hits else 'NO REFS'))
