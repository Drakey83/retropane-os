"""The X51v small, for LegacySync's app and the wireless map (R940, R843).

The drawing is LegacySync's own (pc/legacysync/src/window/page.html, `pda`),
measured on the owner's photo of his X51v, so the PC and the X51v show the
same machine. It is drawn 12 times its size by Edge and brought down with
Lanczos, a real Today screen on its display.

    python -I tools/mockups/x51v_small.py <today.png> <out.png> [height]
"""
import base64
import pathlib
import re
import subprocess
import sys
import tempfile

from PIL import Image

EDGE = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
ROOT = pathlib.Path(__file__).resolve().parents[2]
UP = 12


def main() -> None:
    today, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    h = int(sys.argv[3]) if len(sys.argv) > 3 else 140
    w = round(h * 316 / 526)
    page = (ROOT / "pc/legacysync/src/window/page.html").read_text("utf-8")
    pda = re.search(r"^const pda=.*?</svg>`\};$", page, re.S | re.M).group(0)
    data = base64.b64encode(today.read_bytes()).decode()
    html = (
        "<!doctype html><style>*{margin:0}svg{display:block;width:%dpx;height:%dpx}"
        "</style><body><script>%s\ndocument.body.innerHTML=pda('data:image/png;base64,%s','');"
        "</script>" % (w * UP, h * UP, pda, data)
    )
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
        src, big = pathlib.Path(d, "x.html"), pathlib.Path(d, "x.png")
        src.write_text(html, "utf-8", newline="\n")
        subprocess.run(
            [EDGE, "--headless", "--disable-gpu", f"--user-data-dir={d}\\p",
             "--default-background-color=00000000", "--hide-scrollbars",
             f"--window-size={w * UP},{h * UP}", f"--screenshot={big}", src.as_uri()],
            check=True, timeout=60, capture_output=True,
        )
        im = Image.open(big).convert("RGBa").resize((w, h), Image.LANCZOS)
    im.convert("RGBA").save(out)
    print(out, im.size)


main()
