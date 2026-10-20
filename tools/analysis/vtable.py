import sys, struct
dll, funcs_tsv = sys.argv[1], sys.argv[2]
addrs = [int(a,16) for a in sys.argv[3:]]
d = open(dll,'rb').read()
pe = struct.unpack_from('<I', d, 0x3c)[0]
nsec = struct.unpack_from('<H', d, pe+6)[0]
optsz = struct.unpack_from('<H', d, pe+20)[0]
base = struct.unpack_from('<I', d, pe+24+28)[0]
secs=[]
off = pe+24+optsz
for i in range(nsec):
    name,vs,va,rs,ro = struct.unpack_from('<8sIIII', d, off+i*40)
    secs.append((va,vs,ro,rs))
def va2off(va):
    rva=va-base
    for sva,vs,ro,rs in secs:
        if sva<=rva<sva+rs: return ro+(rva-sva)
    return None
names={}
for line in open(funcs_tsv):
    p=line.rstrip('\n').split('\t')
    if p[0]=='address': continue
    names[int(p[0],16)]=(p[2],p[1])
for va in addrs:
    print(f"=== vtable @ {va:08x} ===")
    o=va2off(va); i=0
    while True:
        p=struct.unpack_from('<I', d, o+i*4)[0]
        if p not in names: break
        print(f"  [{i:2}] +0x{i*4:02x}  {p:08x}  {names[p][0]}  (size {names[p][1]})")
        i+=1
