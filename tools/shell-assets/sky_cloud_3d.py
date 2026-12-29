"""Real clouds for Today's moving sky (R1274), worked out in 3D on the PC.

Each cloud is a solid of water mist: large billows with smaller ones on them, torn by noise whose axes turn
each octave (so nothing lines up with the pixels), light falling through it from above and lost on the way.
A pixel gets two numbers: how much it covers, and how bright it is. The X51v draws them as two masks,
the shade's color and then the light's, so it computes nothing.

`bake` (a few minutes) writes the large ones Today's sky draws, shell/core/src/sky-large.alpha: each cloud's
cover and then its light, trimmed, the sizes `rp_shell::sky::LARGE` has. `sky_cloud.py` makes the small ones.

Run (needs numpy; the folder's way also Pillow): python tools/shell-assets/sky_cloud_3d.py bake
or, about 5 minutes: python tools/shell-assets/sky_cloud_3d.py <out folder>
which writes clouds.npz (all three sets shown for the pick: A small, B large, C thin) and clouds.png to look at.
"""
import sys
from pathlib import Path

import numpy as np


def noise3(rng,shape,cell):
    # Read along turned axes, a new turn each octave, so nothing lines up with the picture.
    q,_=np.linalg.qr(rng.normal(size=(3,3))); q=q.astype(np.float32); n=32
    L=rng.random((n,n,n)).astype(np.float32); off=rng.random(3)*n
    g=np.meshgrid(*[np.arange(s,dtype=np.float32)/cell for s in shape],indexing='ij',sparse=True)
    I=[];F=[]
    for k in range(3):
        c=q[k,0]*g[0]+q[k,1]*g[1]+q[k,2]*g[2]+off[k]; i=np.floor(c); f=c-i
        I.append(i.astype(np.int32)&31); F.append(f*f*(3-2*f))
    J=[(i+1)&31 for i in I]; out=0
    for zi,wz in ((I[0],1-F[0]),(J[0],F[0])):
        for yi,wy in ((I[1],1-F[1]),(J[1],F[1])):
            w=wz*wy; out=out+w*((1-F[2])*L[zi,yi,I[2]]+F[2]*L[zi,yi,J[2]])
    return out
def fbm(rng,shape,cell,octv,gain=.5,billow=False):
    t=0;a=1;n=0
    for o in range(octv):
        v=noise3(rng,shape,max(cell/2**o,1.01))
        if billow: v=1-np.abs(2*v-1)
        t=t+a*v;n+=a;a*=gain
    return t/n
def cloud(w,h,seed,puffs,ss=3,flat=.70,dens=.16,edge=.55,wisp=0.):
    W,H=w*ss,h*ss; D=int(H*1.0); rng=np.random.default_rng(seed)
    z,y,x=np.meshgrid(np.arange(D),np.arange(H),np.arange(W),indexing='ij',sparse=True)
    base=H*flat; field=np.full((D,H,W),-9,np.float32); balls=[]
    for k in range(puffs):
        t=(k+.5)/puffs; u=2*t-1+rng.normal(0,.10)
        r=H*(.11+.15*max(0,1-u*u)**.8*rng.uniform(.7,1.2))
        balls.append((W*(.5+.34*u),base-r*rng.uniform(.5,1.05),D*(.5+rng.uniform(-.18,.18)),r))
    for (cx,cy,cz,r) in list(balls):
        for _ in range(9):
            v=rng.normal(size=3); v/=np.linalg.norm(v); v[1]=-abs(v[1])*1.0; v[2]=-abs(v[2])
            q=r*rng.uniform(.28,.5); balls.append((cx+v[0]*r*1.1,min(cy+v[1]*r*.85,base-q*.6),cz+v[2]*r*.9,q))
    for (cx,cy,cz,r) in balls:
        d=np.sqrt((x-cx)**2/1.25+(y-cy)**2+(z-cz)**2)
        field=np.maximum(field,(r-d)/(H*.24))
    big=fbm(rng,(D,H,W),H*.34,6,.62); fine=fbm(rng,(D,H,W),H*.13,4,.62,True)
    big=(big-big.mean())/big.std(); fine=(fine-fine.mean())/fine.std()
    f=field+.12+big*edge*.56+fine*.20
    # a flat, fraying base
    f-=np.clip((y-base)/(H*.10),0,None)*.55
    if wisp: 
        s=fbm(rng,(D,H,max(W//7,2)),H*.22,3)
        f+=(np.repeat(s,8,axis=2)[:,:,:W]-.5)*wisp
    m=min(12,h//4)*ss
    ex=np.minimum(np.arange(W),W-1-np.arange(W))/m; ey=np.minimum(np.arange(H),H-1-np.arange(H))/(m*.45)
    f-=.8*(1-np.clip(ex,0,1))[None,None,:]+.8*(1-np.clip(ey,0,1))[None,:,None]
    g=np.clip(f*1.1,0,1); rho=g*g*(3-2*g)*dens*3/ss
    # light from above, a little right and front: depth to the sun by a sheared sum
    tau=np.zeros_like(rho); prev=np.zeros((D,W),np.float32)
    for j in range(H):
        sh=np.roll(np.roll(prev,-1,axis=1),1,axis=0) if j%2 else prev
        prev=sh+rho[:,j]; tau[:,j]=prev
    amb=np.exp(-.05*np.cumsum(rho[:,::-1],axis=1)[:,::-1])  # sky light from under and round
    powder=1-.35*np.exp(-6*rho/dens/3*ss)
    L=(.90*(.62*np.exp(-.50*tau)+.38*np.exp(-.09*tau))*powder+.24*amb*(1-.55*(y/H)))
    T=np.exp(-np.cumsum(rho,axis=0)); Tp=np.concatenate([np.ones((1,H,W),np.float32),T[:-1]])
    wgt=Tp-T; A=wgt.sum(0); C=(wgt*L).sum(0)
    box=lambda v:v.reshape(h,ss,w,ss).mean((1,3))
    A,C=box(A),box(C); return A,np.where(A>1e-3,C/np.maximum(A,1e-3),0)
SETS={'A':[(128,40,3,5,{}),(128,40,8,7,{}),(128,40,21,6,{}),(80,32,5,3,{}),(80,32,14,4,{})],
 'B':[(200,72,4,8,{}),(200,72,11,7,{}),(180,60,17,9,{})],
 'C':[(220,40,6,9,dict(edge=.9,wisp=1.6,dens=.045,flat=.62)),(220,40,9,9,dict(edge=.9,wisp=1.8,dens=.04,flat=.62)),(180,34,31,8,dict(edge=.9,wisp=1.6,dens=.045,flat=.62))]}
# The large ones Today draws (R1274, B), all within 145 px: a mask reaches 128 px left of its pen, and the card
# is 17 px in, so a wider one would jump in at the left edge.
LARGE=[(170,66,4,8),(170,66,11,7),(172,58,17,9),(150,60,23,6),(168,52,29,10),(140,58,37,5),(156,54,51,7)]
# How much light the bottom third keeps, on average: the underside is what gives a cloud its depth, and the light
# alone left some at .70.
UNDER=.38
def undershade(A,q):
    """The light `q` deepened from the middle down, by a power, so its billows stay, until the bottom third has
    UNDER of it; the top as it was."""
    h=A.shape[0]; v=np.clip((np.arange(h)/h-.30)/.70,0,1)[:,None]; v=v*v*(3-2*v); low=slice(int(.66*h),h); w=A[low]*(A[low]>.5)
    a,b=0.,12.
    for _ in range(30):
        g=(a+b)/2; m=((q**(1+g*v))[low]*w).sum()/w.sum()
        a,b=(g,b) if m>UNDER else (a,g)
    return q**(1+g*v)
def one(c): return cloud(*c,ss=3)
def bake():
    from concurrent.futures import ProcessPoolExecutor
    with ProcessPoolExecutor(3) as p: made=list(p.map(one,LARGE))
    out=b''; sizes=[]
    for A,L in made:
        ys,xs=np.where(A>1/24); cut=(slice(ys.min(),ys.max()+1),slice(xs.min(),xs.max()+1)); A,L=A[cut],L[cut]
        light=undershade(A,np.clip((L-.18)/.72,0,1))*A
        # (to steps of 8: the engine draws 16 levels, and the build packs these better)
        for m in (A,light): out+=np.minimum(np.round(m*255/8)*8,255).astype(np.uint8).tobytes()
        sizes.append((A.shape[1],A.shape[0]))
    to=Path(__file__).parents[2]/'shell/core/src/sky-large.alpha'; to.write_bytes(out)
    print('LARGE',sizes,len(out),'bytes')
if __name__=='__main__' and sys.argv[1]=='bake': bake()
elif __name__=='__main__':
    from PIL import Image
    to=Path(sys.argv[1])
    out=Image.new('RGB',(1100,640),(110,120,150)); d={}
    for r,(n,l) in enumerate(SETS.items()):
        X=8
        for k,(w,h,s,p,kw) in enumerate(l):
            A,L=cloud(w,h,s,p,**kw); d[f'{n}{k}A'],d[f'{n}{k}L']=A,L
            v=np.clip(70+185*L,0,255); im=Image.fromarray(np.dstack([v*.97,v*.985,v,A*255]).clip(0,255).astype(np.uint8),'RGBA')
            im=im.resize((int(w*1.6),int(h*1.6)),3); out.paste(im,(X,20+r*160),im); X+=int(w*1.6)+10
    np.savez(to/'clouds.npz',**d); out.save(to/'clouds.png')
