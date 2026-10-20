# Adds /* "abcd" */ comments after 32-bit/16-bit immediates that decode as printable ASCII (MSVC SSO string stores),
# and after CONCAT44/CONCAT22 of such immediates.
import sys, re
src = open(sys.argv[1], encoding='utf-8', errors='replace').read()
def dec(h):
    v = int(h,16); n = (len(h)+1)//2
    b = v.to_bytes(n,'little')
    if all(32 <= c < 127 for c in b) and n >= 2 and any(c!=0x20 for c in b):
        return b.decode()
    return None
count=0
def rep(m):
    global count
    h = m.group(1)
    s = dec(h)
    if s is None: return m.group(0)
    count+=1
    return m.group(0) + ' /*"' + s.replace('*/','* /') + '"*/'
out = re.sub(r'\b0x([0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})\b(?![0-9a-fx])', rep, src)
open(sys.argv[2],'w').write(out)
print(f"{sys.argv[2]}: annotated {count} immediates")
