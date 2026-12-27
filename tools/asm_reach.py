"""Finds pc-relative literal loads out of ARM's reach in an emitted .s.

Use when an ARM build fails with "out of range pc-relative fixup value"
(no location given): build the same image with `-- --emit=asm` into a
spare target dir, then `python -I tools/asm_reach.py <the .s>`. Prints each
load whose literal lies past 4095 bytes (255 for halfword and doubleword
loads) with its function. 2026-12-15: it found an inline asm block's
`.p2align 5` padding, which LLVM's pool placement doesn't count, put a
load in the shell's start-up 4096 bytes from its literal.
"""
import sys,re
f=sys.argv[1]
secs={}; cur=None; pos=0; labels={}; refs=[]; fn=None
def sec(name):
    global cur,pos
    cur=name; pos=secs.get(name,0)
for raw in open(f,encoding='utf-8',errors='replace'):
    l=raw.rstrip('\n')
    s=l.split('@')[0].rstrip() if not l.lstrip().startswith('.ascii') else l
    st=s.strip()
    if not st: continue
    if st.startswith('.section'):
        secs[cur]=pos; sec(st.split()[1].rstrip(',')); continue
    if st in ('.text',): secs[cur]=pos; sec('.text'); continue
    m=re.match(r'^([^\s:]+):',s)
    if m and not s.startswith('\t'):
        labels[(cur,m.group(1))]=pos
        if not m.group(1).startswith('.L'): fn=m.group(1)
        continue
    if st.startswith('.p2align'):
        a=1<<int(st.split()[1].split(',')[0]); pos=(pos+a-1)//a*a; continue
    if st.startswith(('.long','.inst','.word')): pos+=4*len(st.split(None,1)[1].split(',')); continue
    if st.startswith('.short'): pos+=2*len(st.split(None,1)[1].split(',')); continue
    if st.startswith('.byte'): pos+=len(st.split(None,1)[1].split(',')); continue
    if st.startswith(('.zero','.space')): pos+=int(st.split()[1].split(',')[0]); continue
    if st.startswith('.ascii') or st.startswith('.asciz'):
        continue
    if st.startswith('.'): continue
    # instruction
    m=re.search(r"(\.L[\w$.]+)",st)
    op=st.split()[0]
    if m and (op.startswith('ldr') or op.startswith('adr') or op.startswith('vldr') or (op.startswith('add') and 'pc' in st)):
        refs.append((cur,pos,m.group(1),op,fn,st))
    pos+=4
bad=0
for cur,p,lab,op,fn,st in refs:
    t=labels.get((cur,lab))
    if t is None: continue
    d=t-(p+8)
    conds=('eq','ne','hs','cs','lo','cc','mi','pl','vs','vc','hi','ls','ge','lt','gt','le','al')
    base=op[:-2] if len(op)>4 and op[-2:] in conds else op
    lim=255 if base in ('ldrh','ldrsh','ldrsb','ldrd') else 4095
    if op.startswith('adr'):
        ok=any(((abs(d)>>r | abs(d)<<(32-r))&0xFFFFFFFF)<256 for r in range(0,32,2))
    else: ok=abs(d)<=lim
    if not ok:
        bad+=1; print(d,op,lab,st[:60],fn[:120])
print('refs',len(refs),'bad',bad)
