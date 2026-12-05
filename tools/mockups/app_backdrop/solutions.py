import sys; sys.path.insert(0,sys.argv[1]); d=sys.argv[1]
import numpy as np, field as m, look as th
from PIL import Image, ImageDraw, ImageFont, ImageFilter
W,H=480,640
rng=np.random.default_rng(7)
x,y=np.meshgrid(np.arange(W,dtype=float),np.arange(H,dtype=float))
def tintv(t): 
    a=np.array([(t>>16)&255,(t>>8)&255,t&255],float); g=a.mean(); return np.clip(a+(a-g)*.75,0,255)
def font(sz,bold=False):
    try: return ImageFont.truetype('segoeuib.ttf' if bold else 'segoeui.ttf',sz)
    except: return ImageFont.load_default()
def stage(t):
    tv=tintv(t); c=np.zeros((H,W,3))+np.array([4,5,8.])
    glow=m.bell((x-W/2)*0.55,260)*m.bell(y-H*0.96,95)/256/256
    c+= (tv*0.9-c)*np.minimum(glow*0.62,1)[...,None]
    top=m.bell((x-W/2)*0.5,300)*m.bell(y+40,150)/256/256
    c+=(tv*0.5+40-c)*np.minimum(top*0.35,1)[...,None]
    hz=np.exp(-((y-H*0.905)/1.2)**2)*m.bell((x-W/2),230)/256   # the floor's edge line
    c+=(np.minimum(tv+70,255)-c)*np.minimum(hz*0.55,1)[...,None]
    return c
def metal(t):
    tv=tintv(t)
    base=38+ (1-y/H)*34 + m.bell((x+40)*.75,260)*m.bell(y+60,250)/256/256*40
    grain=rng.normal(0,1,(H,W)); k=np.ones(41)/41
    grain=np.apply_along_axis(lambda v:np.convolve(v,k,mode='same'),1,grain)*26   # brushed along x
    band=np.sin((x*0.9+y*0.55)/70.0)*6+np.sin((x-0.3*y)/23.0)*2.5                # anisotropic sheen
    g=base+grain+band
    c=np.stack([g*0.96,g*0.98,g*1.04],axis=2)
    return c+(tv-c)*0.13
def emblem(t,glyph):
    tv=tintv(t)
    c=np.zeros((H,W,3)); f=(y/H)[...,None]
    c+= (tv*0.42+6)*(1-f)+ (tv*0.10+3)*f
    c+= (255-c)*(m.bell((x+40)*.75,260)*m.bell(y+60,250)/256/256*0.12)[...,None]
    im=Image.new('L',(W,H),0); dr=ImageDraw.Draw(im); glyph(dr)
    hi=np.asarray(im.filter(ImageFilter.GaussianBlur(1.2)),float)/255
    sh=np.roll(np.roll(hi,3,0),3,1)
    c+= (255-c)*(hi*0.085)[...,None]; c-= c*(np.clip(sh-hi,0,1)*0.30)[...,None]
    return c
def cal_glyph(dr):
    dr.rounded_rectangle((150,250,560,700),46,outline=255,width=26)
    dr.line((150,370,560,370),fill=255,width=26)
    for i in range(3):
        for j in range(2): dr.rounded_rectangle((215+i*100,430+j*105,275+i*100,490+j*105),10,fill=255)
    dr.line((250,215,250,290),fill=255,width=26); dr.line((440,215,440,290),fill=255,width=26)
def bokeh(t):
    tv=tintv(t); f=(y/H)[...,None]
    c=(tv*0.30+8)*(1-f)+(tv*0.06+3)*f
    for i in range(16):
        cx,cy=rng.uniform(-20,W+20),rng.uniform(40,H-40); r=rng.uniform(26,78); a=rng.uniform(0.05,0.16)
        dd=np.sqrt((x-cx)**2+(y-cy)**2)
        disc=np.clip((r-dd)/2.2,0,1)*(0.78+0.22*np.clip((dd-r*0.82)/(r*0.18),0,1))  # a soft disc, a brighter rim
        col=np.clip(tv*rng.uniform(0.8,1.15)+rng.uniform(0,50),0,255)
        c+=(col-c)*(disc*a)[...,None]
    return c
def weave(t):
    tv=tintv(t); f=(y/H)[...,None]
    c=(tv*0.16+16)*(1-f)+(tv*0.05+6)*f
    c+= (255-c)*(m.bell((x+40)*.75,260)*m.bell(y+60,250)/256/256*0.14)[...,None]
    p=6
    u=((x+y)%p<1.0).astype(float); v=((x-y)%p<1.0).astype(float)
    c+= (255-c)*(u*0.055)[...,None]; c-= c*(v*0.20)[...,None]
    return c
def dither(c):
    return m.show(m.fs565(np.clip(c,0,255)))
def frame(bg,title,sub):
    im=bg.convert('RGBA'); ov=Image.new('RGBA',(W,H),(0,0,0,0)); dr=ImageDraw.Draw(ov)
    dr.rectangle((0,0,W,26),fill=(0,0,0,150)); dr.text((8,3),'RetroPane',fill=(235,238,242,255),font=font(15)); dr.text((W-52,3),'9:41',fill=(235,238,242,255),font=font(15))
    dr.text((20,40),title,fill=(244,246,248,255),font=font(34,True)); dr.text((22,84),sub,fill=(205,211,218,255),font=font(16))
    for (y0,h) in ((122,150),(286,112),(412,150)):
        dr.rounded_rectangle((14,y0,W-14,y0+h),14,fill=(20,24,30,150),outline=(255,255,255,70),width=1)
        dr.line((28,y0+1,W-28,y0+1),fill=(255,255,255,120),width=1)
    dr.text((30,134),'Today',fill=(205,211,218,255),font=font(15)); dr.text((30,158),'Team lunch',fill=(244,246,248,255),font=font(22)); dr.text((30,190),'12:30 PM to 1:30 PM',fill=(205,211,218,255),font=font(16)); dr.text((30,226),'Dentist',fill=(244,246,248,255),font=font(22))
    dr.text((30,298),'This week',fill=(205,211,218,255),font=font(15)); dr.text((30,324),'3 events, 2 tasks due',fill=(244,246,248,255),font=font(22))
    dr.text((30,424),'December',fill=(205,211,218,255),font=font(15))
    for i in range(7):
        for j in range(3): dr.text((36+i*60,452+j*34),str(1+i+j*7),fill=(244,246,248,255),font=font(18))
    dr.rectangle((0,H-44,W,H),fill=(0,0,0,165)); 
    for i,s in enumerate(('Day','Week','Month','Agenda')): dr.text((34+i*118,H-33),s,fill=(235,238,242,255) if i else (127,208,255,255),font=font(17))
    return Image.alpha_composite(im,ov).convert('RGB')
cal=th.theme(0xFFD9907E)
sols=[('1 Light ribbons (today\'s, fixed)',m.exact(cal,False,'aurora')),
      ('2 The stage (the carousel\'s floor)',stage(cal)),
      ('3 Brushed metal',metal(cal)),
      ('4 The app\'s emblem, embossed',emblem(cal,cal_glyph)),
      ('5 Soft lights (bokeh)',bokeh(cal)),
      ('6 Fine weave',weave(cal))]
pad=12; lab=30
sheet=Image.new('RGB',(len(sols)*(W+pad)+pad,2*(H+lab+pad)+pad),(16,16,18)); dr=ImageDraw.Draw(sheet)
for i,(n,c) in enumerate(sols):
    bg=dither(c); bg.save(d+'/sol-%d.png'%(i+1))
    xx=pad+i*(W+pad)
    dr.text((xx,pad),n,fill=(232,232,236),font=font(20)); sheet.paste(bg,(xx,pad+lab))
    dr.text((xx,pad+lab+H+pad),n.split(' ',1)[0]+' under the app\'s glass',fill=(232,232,236),font=font(20)); sheet.paste(frame(bg,'Calendar','Friday, December 5'),(xx,2*pad+2*lab+H))
sheet.save(d+'/app-backdrop-solutions.png'); print(sheet.size)
sheet.resize((sheet.width//2,sheet.height//2),Image.LANCZOS).save(d+'/app-backdrop-solutions-half.png')
