"""The Classic desktop mock-ups' icon atlas (R180): the stand-in base set
(icon_drafts*.js, ruled to ship 2026-10-30, icons.md) rendered once on the
PC, as the shipped set will be, at the sizes the Classic desktop and its
Start menu use. Chrome draws the 256 px SVG masters (the filters need a
browser); Pillow scales each down with a Lanczos filter and stacks the
sizes into one RGBA PNG that `cargo xtask ui-preview` decodes with the
device's own PNG reader (rp_weather:png).

    python tools/mockups/classic_icon_atlas.py

Layout of docs/design/mockups/classic/icon-atlas.png: one column per name
in NAMES (xtask/src/classic_mockups.rs holds the same list), one row per
size in SIZES, each row SIZES[0] px apart in x and stacked in y.
"""
import io, pathlib, subprocess, tempfile
from PIL import Image

here = pathlib.Path(__file__).resolve().parent
root = here.parent.parent
NAMES = ['Calendar', 'Tasks', 'Notes', 'Inbox', 'Contacts', 'Weather', 'Browser',
         'Media', 'Games', 'Settings', 'My Device', 'Trash can', 'Folder',
         'Documents folder', 'Calculator', 'File Explorer', 'Programs', 'Today',
         'Start: orb', 'Clock & Alarms', 'Pictures & Videos', 'LegacySync', 'Help',
         'Search', 'Themes & desktop', 'Record', 'Reader']
SIZES = [64, 48, 32, 24]
COLS = 8
CHROME = r'C:\Program Files\Google\Chrome\Application\chrome.exe'

js = '\n'.join(io.open(f, encoding='utf-8').read()
               for f in [here / 'icon_drafts.js'] + sorted(here.glob('icon_drafts_*.js')))
rows = (len(NAMES) + COLS - 1) // COLS
names_js = repr(NAMES).replace("'", '"')
page = f'''<!doctype html><meta charset="utf-8"><style>html,body{{margin:0;background:transparent}}
svg{{position:absolute;width:256px;height:256px}}</style><body><script>{js}
const N={names_js};N.forEach((n,i)=>{{if(!ICONS[n])throw n;document.body.insertAdjacentHTML('beforeend',
`<svg viewBox="0 0 256 256" style="left:${{(i%{COLS})*256}}px;top:${{Math.floor(i/{COLS})*256}}px">${{ICONS[n]}}</svg>`)}});
</script></body>'''
with tempfile.TemporaryDirectory() as d:
    html = pathlib.Path(d) / 'atlas.html'
    html.write_text(page, encoding='utf-8')
    shot = pathlib.Path(d) / 'shot.png'
    subprocess.run([CHROME, '--headless=new', '--disable-gpu', '--hide-scrollbars',
                    '--default-background-color=00000000', f'--window-size={COLS*256},{rows*256}',
                    f'--screenshot={shot}', html.as_uri()], check=True, capture_output=True)
    big = Image.open(shot).convert('RGBA')
out = Image.new('RGBA', (len(NAMES) * SIZES[0], sum(SIZES)), (0, 0, 0, 0))
y = 0
for s in SIZES:
    for i, n in enumerate(NAMES):
        cell = big.crop(((i % COLS) * 256, (i // COLS) * 256, (i % COLS + 1) * 256, (i // COLS + 1) * 256))
        out.paste(cell.resize((s, s), Image.LANCZOS), (i * SIZES[0], y))
    y += s
dst = root / 'docs/design/mockups/classic/icon-atlas.png'
out.save(dst, optimize=True)
print(dst, out.size, dst.stat().st_size)
