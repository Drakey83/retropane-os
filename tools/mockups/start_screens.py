"""R860's startup screens, moving, over the OS's own rendered pages.

    python tools/mockups/start_screens.py PAGES_DIR MARK_PY ON_WAV OFF_WAV OUT_DIR

PAGES_DIR holds the previews r127-{modern,classic}{,-dark}.png (rp-shell's own
drawing, 480 x 640), MARK_PY is start_art.py (the Start mark, R127's D), ON_WAV and OFF_WAV
the picked sounds. The name is set in the OS's own glyphs
(shell/today/src/fonts.rs). Every move here is one the X51v's display and 3D core
do without the processor touching a pixel: a whole picture faded, one picture
moved and scaled.
"""
import base64
import importlib.util
import io
import json
import re
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image

W, H = 480, 640


def words(text, font):
    """`text` in one of the OS's own fonts, white, its coverage as alpha."""
    src = Path("shell/today/src/fonts.rs").read_text(encoding="utf-8")
    head = src[src.index(f"pub static {font}: Font"):][:300]
    line, ascent, first = (int(re.search(rf"\b{k}: (\d+)", head)[1]) for k in ("line", "ascent", "first"))
    body = src[src.index(f"static {font}_GLYPHS"):]
    body = body[:body.index("\n];")]
    glyphs = re.findall(r"g\(\s*(\d+),\s*(\d+),\s*(-?\d+),\s*(-?\d+),\s*(\d+),\s*&\[([\d,\s]*)\],?\s*\)", body)
    x, out = 2, np.zeros((line, 40 * len(text)), np.uint8)
    for c in text:
        *n, cov = glyphs[ord(c) - first]
        w, h, left, top, adv = map(int, n)
        if w and h:
            m = np.array([int(v) for v in cov.split(",") if v.strip()], np.uint8)
            assert len(m) == w * h, (c, len(m), w, h)
            spot = out[ascent - top:ascent - top + h, x + left:x + left + w]
            np.maximum(spot, m.reshape(h, w), out=spot)
        x += adv
    im = Image.new("RGBA", (x + 2, line), (236, 241, 246, 0))
    im.putalpha(Image.fromarray(out[:, :x + 2]))
    return im


def mark(path, size):
    spec = importlib.util.spec_from_file_location("start_art", path)
    art = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(art)
    n, k = 3, 24 / size
    a = np.zeros((size, size, 4))
    for y in range(size):
        for x in range(size):
            for j in range(n):
                for i in range(n):
                    r, g, b, o = art.horizon((x + (i + .5) / n) * k, (y + (j + .5) / n) * k)
                    a[y, x] += (r * o, g * o, b * o, o)
    o = a[..., 3:]
    a[..., :3] = np.where(o > 0, a[..., :3] / np.maximum(o, 1e-9), 0)
    a[..., 3] = a[..., 3] / (n * n) * 255
    return Image.fromarray(np.clip(np.round(a), 0, 255).astype(np.uint8), "RGBA")


def dither(rgb):
    """A little noise under one step of the panel's 16 bits, so a dark
    gradient doesn't band."""
    r = np.random.default_rng(1).random(rgb.shape[:2])[..., None] - .5
    return Image.fromarray(np.clip(rgb + r * 6, 0, 255).astype(np.uint8), "RGB")


def horizon():
    """First light: a wide dark world, its air lit along the edge."""
    y, x = np.mgrid[0:H, 0:W].astype(float)
    limb = np.hypot(x - W / 2, y - (400 + 900)) - 900
    side = np.exp(-((x - W / 2) / 230) ** 2)
    c = np.zeros((H, W, 3)) + (3, 4, 7)
    up = np.where(limb > 0, np.exp(-np.maximum(limb, 0) / 62), 0)[..., None]
    c += up * side[..., None] * np.array([26, 84, 140])
    near = np.where(limb > 0, np.exp(-np.maximum(limb, 0) / 9), np.exp(np.minimum(limb, 0) / 1.6))[..., None]
    c += near * (side ** .7)[..., None] * np.array([110, 180, 225])
    sun = np.exp(-(((x - W / 2) / 70) ** 2 + (limb / 7) ** 2))[..., None]
    c += sun * np.array([255, 235, 205])
    c = np.where((limb < 0)[..., None], np.minimum(c, near * side[..., None] * 230 + 3), c)
    return dither(c)


def floor():
    """A dark room with a polished floor, for the globe to rest on."""
    y, x = np.mgrid[0:H, 0:W].astype(float)
    c = np.zeros((H, W, 3)) + (5, 6, 9)
    c += (np.exp(-(((x - 240) / 210) ** 2 + ((y - 385) / 120) ** 2)) * (y >= 385))[..., None] * np.array([20, 38, 56])
    c += (np.exp(-(((x - 240) / 260) ** 2 + ((y - 290) / 170) ** 2)) * (y < 385))[..., None] * np.array([10, 17, 26])
    return dither(c)


def pane():
    """One sheet of black glass over the whole screen, the shell's own glass:
    lighter above, a hard line of gloss, slanted streaks of light."""
    y, x = np.mgrid[0:H, 0:W].astype(float)
    c = np.zeros((H, W, 3)) + (9, 11, 15)
    c += (np.clip(1 - y / 300, 0, 1) ** 1.2)[..., None] * np.array([44, 50, 58]) * .9
    c += ((y < 300) * 9.)[..., None]
    for at, wide, much in ((90, 26, 15), (150, 60, 11), (330, 34, 13), (395, 14, 10)):
        d = np.abs(x + y * .5 - at - 100) / wide
        c += (np.clip(1.25 - d, 0, 1) * much * np.clip(1.1 - y / 620, 0, 1))[..., None]
    return dither(c)


def url(im, kind="PNG"):
    b = io.BytesIO()
    im.save(b, kind, **({"quality": 93} if kind == "JPEG" else {}))
    return f"data:image/{kind.lower()};base64," + base64.b64encode(b.getvalue()).decode()


JS = """
const smooth=t=>{t=Math.max(0,Math.min(1,t));return t*t*(3-2*t)}, lerp=(a,b,t)=>a+(b-a)*t;
// t: seconds since the OS began. READY: Today's first frame, as measured.
const READY=1.69, BOX=@BOX@;
function put(g,im,cx,cy,k,al){g.globalAlpha=al;const w=im.width*k,h=im.height*k;g.drawImage(im,cx-w/2,cy-h/2,w,h);g.globalAlpha=1}
const DRAW={
A(g,I,t,page){const r=t-READY; g.fillStyle="#000";g.fillRect(0,0,480,640);
 if(r>0)g.drawImage(page,0,0);
 const al=r>0?1-smooth(r/.7):1, up=r>0?-60*smooth(r/.7):0; if(al<=0)return;
 g.globalAlpha=al*lerp(.25,1,smooth(t/1.5));g.drawImage(I.horizon,0,up);if(up)g.drawImage(I.horizon,0,639,480,1,0,640+up,480,-up);g.globalAlpha=1;
 put(g,I.name,240,270+up,1,al*smooth((t-.15)/.5));},
B(g,I,t,page){const r=t-READY; g.fillStyle="#000";g.fillRect(0,0,480,640);
 if(r>0)g.drawImage(page,0,0); if(r>0&&r<.8)g.drawImage(I["bare-"+page.look],BOX[0],BOX[1]);
 const al=r>0?1-smooth(r/.5):1;
 if(al>0){g.globalAlpha=al;g.drawImage(I.floor,0,0);g.globalAlpha=1;
  const show=smooth(t/.4); g.save();g.translate(0,770);g.scale(1,-1);put(g,I.mark,240,305,1,al*show*.16);g.restore();
  put(g,I.name,240,576,1,al*show);}
 // The Start button has no globe until this one lands in it (the owner's word).
 const q=smooth(r/.8); 
 if(r<.8)put(g,I.mark,lerp(240,I.at[0],q),lerp(305,I.at[1],q),lerp(1,24/160,q),smooth(t/.4));},
C(g,I,t,page){const r=t-READY; g.fillStyle="#000";g.fillRect(0,0,480,640);
 if(r>0)g.drawImage(page,0,0);
 const q=smooth(r/.75), al=r>0?1-q:1; if(al<=0)return;
 g.globalAlpha=al;g.drawImage(I.pane,0,0);
 g.globalAlpha=al;g.save();g.globalCompositeOperation="lighter";g.drawImage(I.sheen,lerp(-260,500,smooth((t-1.2)/1.2)),0);g.restore();g.globalAlpha=1;
 const show=smooth(t/.4);put(g,I.small,240,270,1,al*show);put(g,I.name,240,362,1,al*show);}
};
// t: seconds since the way out began, with the sound's first note.
const OFF={
A(g,I,t,page){const q=smooth(t/.62), out=1-smooth((t-1.75)/.55), dusk=smooth((t-.75)/.9);
 g.fillStyle="#000";g.fillRect(0,0,480,640);if(t<.62)g.drawImage(page,0,0);if(t<=0)return;
 if(t<.62)g.drawImage(I["bare-"+page.look],BOX[0],BOX[1]);
 g.globalAlpha=q*out;g.drawImage(I.floor,0,0);g.globalAlpha=1;
 const x=lerp(I.at[0],240,q),y=lerp(I.at[1],305,q),k=lerp(24/160,1,q);
 g.save();g.translate(0,770);g.scale(1,-1);put(g,I.mark,240,305,1,smooth((t-.4)/.3)*out*.16*(1-dusk*.8));g.restore();
 put(g,I.night,x,y,k,out);put(g,I.mark,x,y,k,out*(1-dusk));},
B(g,I,t,page){const q=smooth(t/.6), out=1-smooth((t-1.4)/.85);
 g.fillStyle="#000";g.fillRect(0,0,480,640);if(q<1)g.drawImage(page,0,0);if(t<=0)return;
 g.globalAlpha=q;g.fillRect(0,0,480,640);
 const near=smooth((t-.6)/.9);g.globalAlpha=q*(1-near);g.drawImage(I.horizon,0,0);
 g.globalCompositeOperation="lighter";g.globalAlpha=near*out;g.drawImage(I.ember,0,0);g.globalCompositeOperation="source-over";g.globalAlpha=1;},
C(g,I,t,page){const q=smooth(t/.6), out=1-smooth((t-1.7)/.55);
 g.fillStyle="#000";g.fillRect(0,0,480,640);if(q<1)g.drawImage(page,0,0);if(t<=0)return;
 g.globalAlpha=q;g.fillRect(0,0,480,640);g.globalAlpha=q*out;g.drawImage(I.pane,0,0);
 g.save();g.globalCompositeOperation="lighter";g.drawImage(I.sheen,lerp(500,-260,smooth(t/1.5)),0);g.restore();g.globalAlpha=1;
 put(g,I.small,240,270,1,q*out);put(g,I.name,240,362,1,q*out);}
};
"""
PAGE = """<!DOCTYPE html><html lang="en"><meta charset="utf-8"><title>@TITLE@</title><meta name="viewport" content="width=device-width"><style>
body{background:#14171a;color:#e8ebee;font:16px/1.5 "Segoe UI",sans-serif;margin:0;padding:22px}
h1{font-size:23px;margin:0 0 4px}p{margin:4px 0 12px;color:#aab2ba;max-width:900px}.row{display:flex;gap:26px;flex-wrap:wrap}
section{width:300px}h2{font-size:18px;margin:10px 0 0}section p{font-size:15px;margin:2px 0 10px}canvas{width:300px;height:400px;display:block;border-radius:4px;box-shadow:0 0 0 9px #26292d,0 0 0 10px #4a5058;margin:10px 0 20px}
button{font:inherit;color:#fff;background:linear-gradient(#4a535d,#2a3037 50%,#1d2227 50%,#2c333a);border:1px solid #59636e;border-radius:8px;padding:8px 14px;margin:0 6px 8px 0;cursor:pointer}
button.on{border-color:#9fd0ff;box-shadow:0 0 10px #4b9be066}button:focus-visible{outline:2px solid #9fd0ff}</style>
<h1>@TITLE@</h1><p>@INTRO@</p>
<p id="wait">Loading the pictures...</p><div id="look"></div><div id="speed"></div><div class="row" id="row"></div><script>
const SRC=@SRC@,WORDS=@WORDS@,SOUND=@SOUND@;@JS@
const DO=@DO@,RING=@RING@,REST=@REST@,END=@END@;
const LOOKS=[["modern-dark","Modern, dark"],["modern","Modern, light"],["classic-dark","Classic, dark"],["classic","Classic, light"]];
let look="modern-dark",slow=1,I={at:SRC.at},run=null,snd=new Audio(SOUND);
const load=s=>new Promise((y,n)=>{const i=new Image;i.onload=()=>y(i);i.onerror=()=>n("a picture was refused");i.src=s});
const still=()=>{for(const k in WORDS)DO[k](document.querySelector("#c"+k).getContext("2d"),I,REST,I["page-"+look])};
function play(k){cancelAnimationFrame(run);snd.pause();snd.currentTime=0;still();const g=document.querySelector("#c"+k).getContext("2d");let t0=null,rang=false;
 const step=n=>{t0??=n;const t=(n-t0)/1000/slow;DO[k](g,I,t,I["page-"+look]);if(!rang&&t>=RING&&slow==1){rang=true;snd.play()}
 if(t<END)run=requestAnimationFrame(step);else if(slow==1&&!snd.ended)run=requestAnimationFrame(step);else still()};run=requestAnimationFrame(step)}
const bar=(id,list,get,set)=>{const d=document.querySelector(id);for(const[v,w]of list){const b=document.createElement("button");b.textContent=w;b.onclick=()=>{set(v);for(const x of d.children)x.classList.toggle("on",x===b);cancelAnimationFrame(run);snd.pause();still()};b.classList.toggle("on",v===get);d.append(b)}};
(async()=>{for(const k in SRC)if(k!="at"){I[k]=await load(SRC[k]);I[k].look=k.replace("page-","")}
for(const k in WORDS){const s=document.createElement("section");s.innerHTML=`<h2>${WORDS[k][0]}</h2><p>${WORDS[k][1]}</p><button data-k="${k}">Play</button><canvas id="c${k}" width="480" height="640"></canvas>`;document.querySelector("#row").append(s);s.querySelector("button").onclick=()=>play(k)}
bar("#look",LOOKS,look,v=>look=v);bar("#speed",[[1,"Real speed, with sound"],[4,"Slow, no sound"]],slow,v=>slow=v);still();document.querySelector("#wait").remove();document.body.dataset.ready=1})().catch(e=>document.querySelector("#wait").textContent="The pictures did not load here: "+e);
</script></html>"""
ON = {
    "A": ("A. First light", "A line of light grows along the edge of a dark world. As Today is ready, the light lifts and Today comes through."),
    "B": ("B. The globe (your pick)", "The globe rests on a polished floor. As Today is ready, it glides up and drops into the empty Start button."),
    "C": ("C. Black glass", "One sheet of black glass with the globe behind it. A shine slides across, and the glass clears to show Today."),
}
OFF = {
    "A": ("A. The globe sets", "The globe leaves the Start button, grows onto the polished floor, and its light sets. The startup, backward."),
    "B": ("B. Last light", "Today goes dark, and one line of light along the edge of the world draws in and goes out."),
    "C": ("C. The glass closes", "Today darkens behind a sheet of black glass, a shine slides back across it, then black."),
}


def main():
    pages, art, on_wav, off_wav, out = sys.argv[1:]
    np.seterr(all="ignore")
    big = mark(art, 160)
    night = np.array(big).astype(float)
    night[..., :3] = night[..., :3].mean(2, keepdims=True) * np.array([.10, .12, .15]) + 5
    night = Image.fromarray(np.clip(night, 0, 255).astype(np.uint8), "RGBA")
    y, x = np.mgrid[0:H, 0:260].astype(float)
    glow = np.exp(-((x - 130 + (y - 320) * .18) / 34) ** 2) * 46
    sheen = Image.fromarray(np.stack([glow * .86, glow * .94, glow], 2).astype(np.uint8), "RGB")
    x0, y0, x1, y1 = BOX
    dusk = np.array(horizon()).astype(float) * np.exp(-((np.arange(W) - 240) / 58.) ** 2)[None, :, None]
    src = {"ember": url(Image.fromarray(dusk.astype(np.uint8)), "JPEG"), "mark": url(big), "night": url(night), "small": url(big.resize((96, 96), Image.LANCZOS)),
           "name": url(words("RetroPane", "TITLE")), "horizon": url(horizon(), "JPEG"), "floor": url(floor(), "JPEG"),
           "pane": url(pane(), "JPEG"), "sheen": url(sheen), "at": [(x0 + x1 + 1) / 2, (y0 + y1 + 1) / 2]}
    for look in ("modern", "modern-dark", "classic", "classic-dark"):
        im = Image.open(Path(pages) / f"r127-{look}.png").convert("RGB")
        # (JPEG keeps each page near 1 MB, quick to open)
        src[f"page-{look}"] = url(im, "JPEG")
        im = Image.open(io.BytesIO(base64.b64decode(src[f"page-{look}"].split(",")[1]))).convert("RGB")
        # the button with no mark: each row carried across from beside it
        a = np.array(im).astype(float)[y0:y1 + 1]
        k = np.linspace(0, 1, x1 - x0 + 1)[None, :, None]
        bare = a[:, x0 - 3:x0 - 1].mean(1, keepdims=True) * (1 - k) + a[:, x1 + 2:x1 + 4].mean(1, keepdims=True) * k
        src[f"bare-{look}"] = url(Image.fromarray(np.round(bare).astype(np.uint8)))
    for name, title, intro, text, what, ring, rest, end, wav in (
        ("startup", "Startup screens", "Press Play to watch one start with your sound, Q. The first 1.7 seconds are the time "
         "your X51v already takes to start; Today is ready to touch the moment it begins to show.", ON, "DRAW", "READY", 1.5, 4.2, on_wav),
        ("shutdown", "Shutdown screens", "Press Play to watch one shut down with your sound, Q. Your work is saved while it plays.",
         OFF, "OFF", 0, .75, 3, off_wav),
    ):
        mp3 = subprocess.run(["ffmpeg", "-v", "error", "-i", wav, "-b:a", "160k", "-f", "mp3", "-"],
                             capture_output=True, check=True).stdout
        page = PAGE.replace("@JS@", JS)
        for k, v in {"SRC": json.dumps(src), "WORDS": json.dumps(text), "BOX": str(list(BOX)), "TITLE": title, "INTRO": intro,
                     "DO": what, "RING": str(ring), "REST": str(rest), "END": str(end),
                     "SOUND": json.dumps("data:audio/mpeg;base64," + base64.b64encode(mp3).decode())}.items():
            page = page.replace(f"@{k}@", v)
        (Path(out) / f"{name}.html").write_bytes(page.encode())


# Where the Start mark is drawn, measured: every pixel that differs between the
# previews of its four candidates (left, top, right, bottom).
BOX = (10, 6, 33, 29)
if __name__ == "__main__":
    main()
