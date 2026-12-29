"""The page R860's sounds are played on (tools/shell-assets/start_sounds.py)."""
import base64
import json
import subprocess
from pathlib import Path

WORDS = {
    "xp": ("The real Windows XP", "For comparing only."),
    "vista": ("The real Windows Vista", "For comparing only."),
    "P": ("P. Four steps up", "Soft glass climbing one step at a time, then its echo. Shutdown steps back down."),
    "Q": ("Q. With deep bass", "Glass over two warm, deep chords, the second one home."),
    "R": ("R. Leap and lift", "A leap, a step back, then up to the top. Shutdown is one soft chord."),
}
PAGE = """<!DOCTYPE html><html lang="en"><meta charset="utf-8"><title>Startup and shutdown sounds</title>
<meta name="viewport" content="width=device-width"><style>
body{background:#0b0d10;color:#e8ebee;font:16px/1.5 "Segoe UI",sans-serif;margin:0;padding:28px}
main{max-width:640px;margin:auto}h1{font-size:24px;margin:0 0 6px}p{margin:4px 0 14px;color:#aab2ba}
section{background:linear-gradient(#23282e,#14171b 50%,#0e1013 50%,#171b20);border:1px solid #363d45;
border-radius:12px;padding:16px 18px;margin:14px 0}h2{margin:0;font-size:19px}
section.real{background:none;border-style:dashed}
button{font:inherit;color:#fff;background:linear-gradient(#4a535d,#2a3037 50%,#1d2227 50%,#2c333a);
border:1px solid #59636e;border-radius:8px;padding:9px 16px;margin:0 8px 0 0;cursor:pointer}
button.on{border-color:#9fd0ff;box-shadow:0 0 10px #4b9be066}button:focus-visible{outline:2px solid #9fd0ff}
</style><main><h1>Startup and shutdown sounds</h1>
<p>All at the same loudness. "Axim speaker" is worked out from how your X51v's speaker measured;
the real one still has to be heard.</p>
<div><button data-r="headphones" class="on">Headphones</button><button data-r="speaker">Axim speaker</button></div>
@CARDS@</main><script>
const S=@DATA@;let road="headphones",a=null,lit=null;
const quiet=()=>{if(a){a.pause();a=null}if(lit){lit.classList.remove("on");lit=null}};
document.querySelectorAll("[data-r]").forEach(b=>b.onclick=()=>{quiet();road=b.dataset.r;
document.querySelectorAll("[data-r]").forEach(x=>x.classList.toggle("on",x===b))});
document.querySelectorAll("[data-s]").forEach(b=>b.onclick=()=>{quiet();
a=new Audio("data:audio/mpeg;base64,"+S[b.dataset.s+"-"+road]);lit=b;b.classList.add("on");a.onended=quiet;a.play()});
</script></html>"""


def page(out, to, names):
    data, cards = {}, []
    for name in names:
        title, words = WORDS[name]
        cards.append(f'<section{" class=real" if name in ("xp", "vista") else ""}><h2>{title}</h2><p>{words}</p>'
                     f'<button data-s="{name}-start">Startup</button>'
                     f'<button data-s="{name}-stop">Shutdown</button></section>')
        for which in ("start", "stop"):
            for road in ("speaker", "headphones"):
                k = f"{name}-{which}-{road}"
                mp3 = subprocess.run(["ffmpeg", "-v", "error", "-i", str(out / f"{k}.wav"), "-b:a", "160k",
                                      "-f", "mp3", "-"], capture_output=True, check=True).stdout
                data[k] = base64.b64encode(mp3).decode()
    Path(to).write_bytes(PAGE.replace("@CARDS@", "\n".join(cards)).replace("@DATA@", json.dumps(data)).encode())
