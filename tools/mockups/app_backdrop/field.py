import sys, numpy as np
from PIL import Image, ImageDraw
d=sys.argv[1]
W,H=480,640
def bell(dv,w):
    dv=np.clip(dv,-2047,2047); return (w*w/(w*w+dv*dv))**2*256
def lerp(a,b,k): return a+(b-a)*k/256
def field(tint,light,x,y,style='aurora'):
    m=np.array([(tint>>16)&255,(tint>>8)&255,tint&255],float); grey=m.mean()
    t=np.clip(m+(m-grey)*.75,0,255)
    seed=(tint^(tint>>7)^(tint>>13))&0xffffffff
    if seed>=2**31: seed-=2**32
    s=lambda k,mm:(seed>>k)%mm
    if light:
        top=np.array([150,153,158.]); mid=lerp(np.array([136,141,149.]),t,30); bot=lerp(np.array([114,121,133.]),t,64)
    else:
        top=lerp(np.array([20,26,38.]),t,104); mid=lerp(np.array([10,13,20.]),t,44); bot=np.array([3,4,7.])
    ky=y*256/H
    c=np.where((ky<110)[...,None], top+(mid-top)*(ky*256/110/256)[...,None], mid+(bot-mid)*((ky-110)*256/146/256)[...,None])
    u=x*256/W
    def ribbons(c,core=True,gain=1.0,widen=1.0):
        for (y0,slope,bow,wide,st) in [(230+s(0,50),-150-s(3,40),70,58,120),(410+s(5,40),-170-s(9,30),110,44,150),(590+s(2,30),-150-s(11,40),150,34,110)]:
            line=y0+slope*u/256+bow*u/256*(256-u)/256
            rise=96+u*160/256
            b=bell(y-line,wide*widen)*st/256
            if core: b=b+bell(y-line,wide/6+2)*st/300
            b=b*rise/256*gain
            to=lerp(t,255,30 if light else 70)
            amt=np.minimum(b*(96 if light else 124)/256,256)
            c=c+(to-c)*(amt/256)[...,None]
        return c
    if style=='aurora': c=ribbons(c)
    elif style=='soft': c=ribbons(c,core=False,gain=1.25,widen=1.5)
    elif style=='bloom':
        # one low horizon bloom in the tint, rising from the foot's right (Windows 7's sign-in light)
        bx=bell((x-W*0.72)*0.55,300)*bell(y-H*0.80,170)/256
        to=lerp(t,255,40)
        c=c+(to-c)*(np.minimum(bx*(120 if light else 170)/256,256)/256)[...,None]
        arc=bell(y-(H*0.86-((x-W*0.5)/W)**2*-220),40)*0.45
        c=c+(to-c)*(np.minimum(arc*(60 if light else 90)/256,256)/256)[...,None]
    elif style=='streaks':
        # smoked glass: the frost's three diagonal light streaks, wide and faint
        for off,wd,st in ((120,90,70),(420,140,95),(760,70,55)):
            dd=(x+y*0.62)-off
            b=bell(dd,wd)*st/256
            to=lerp(t,255,90)
            c=c+(to-c)*(np.minimum(b*(70 if light else 110)/256,256)/256)[...,None]
    glow=bell((x+40)*.75,260)*bell(y+60,250)/256
    c=c+(255-c)*(glow*(36 if light else 34)/256/256)[...,None]
    if not light:
        fall=(256-bell(x-W/2,300))*y/H
        c=c+(c*.5-c)*(fall/256)[...,None]
    return c
def grid8(tint,light,style):
    gx,gy=np.meshgrid(np.arange(0,W+1,8.),np.arange(0,H+1,8.))
    n=field(tint,light,gx,gy,style)
    im=Image.fromarray(np.zeros((1,1)))
    out=np.zeros((H,W,3))
    for k in range(3):
        g=n[:,:,k]
        yy=np.arange(H)/8; xx=np.arange(W)/8
        y0=yy.astype(int); x0=xx.astype(int); fy=(yy-y0)[:,None]; fx=(xx-x0)[None,:]
        out[:,:,k]=(g[y0][:,x0]*(1-fy)*(1-fx)+g[y0+1][:,x0]*fy*(1-fx)+g[y0][:,x0+1]*(1-fy)*fx+g[y0+1][:,x0+1]*fy*fx)
    return out
def exact(tint,light,style):
    x,y=np.meshgrid(np.arange(W,dtype=float),np.arange(H,dtype=float)); return field(tint,light,x,y,style)
BAYER=np.array([[0,8,2,10],[12,4,14,6],[3,11,1,9],[15,7,13,5]])
def bayer565(c):
    dth=np.tile(BAYER,(H//4,W//4))
    o=np.zeros_like(c)
    for k,lost in ((0,3),(1,2),(2,3)):
        q=np.clip(np.floor(c[:,:,k]+dth*(1<<lost)/16),0,255).astype(int)>>lost
        o[:,:,k]=q<<lost
    return o
def fs565(c):
    c=c.copy(); o=np.zeros_like(c)
    for k,lost in ((0,3),(1,2),(2,3)):
        st=1<<lost; mx=(255>>lost)
        a=c[:,:,k].copy()
        for yy in range(H):
            rng=range(W) if yy%2==0 else range(W-1,-1,-1); dr=1 if yy%2==0 else -1
            row=a[yy]
            for xx in rng:
                v=row[xx]; q=min(max(int(v/st+0.5),0),mx); e=v-q*st; o[yy,xx,k]=q*st
                if 0<=xx+dr<W: row[xx+dr]+=e*7/16
                if yy+1<H:
                    if 0<=xx-dr<W: a[yy+1,xx-dr]+=e*3/16
                    a[yy+1,xx]+=e*5/16
                    if 0<=xx+dr<W: a[yy+1,xx+dr]+=e*1/16
    return o
def show(o):  # 565 expanded as the panel shows it (bit replication)
    r=o.astype(int); r[:,:,0]|=r[:,:,0]>>5; r[:,:,1]|=r[:,:,1]>>6; r[:,:,2]|=r[:,:,2]>>5
    return Image.fromarray(np.clip(r,0,255).astype(np.uint8))
CAL=0xFFD9907E; WX=0xFF749DD3
if __name__=='__main__':
    import pickle
    res={}
    for nm,tint,light in (('cal-dark',CAL,False),('wx-dark',WX,False),('cal-light',CAL,True)):
        res[nm,'now']=show(bayer565(grid8(tint,light,'aurora')))
        res[nm,'fixed']=show(fs565(exact(tint,light,'aurora')))
        if nm!='cal-light':
            for st in ('soft','bloom','streaks'):
                res[nm,st]=show(fs565(exact(tint,light,st)))
    for (nm,k),im in res.items(): im.save(d+'/mk-%s-%s.png'%(nm,k))
    # check the port against the device code's dump
    a=np.asarray(Image.open(d+'/aurora/aurora-calendar-dark.ppm')).astype(int); b=np.asarray(res['cal-dark','now']).astype(int)&np.array([0xF8,0xFC,0xF8])
    print('port vs device dump: mean abs diff',np.abs(a-b).mean().round(3),'max',np.abs(a-b).max())
