"""The art of File Explorer's look sheet, made once on the PC: the ruled
stand-in icons (icon_drafts*.js, icons.md) and small pictures of the
wallpaper candidates (docs/design/wallpaper-cands.jpg) as the photos and
covers a card holds. Written raw (ARGB, little endian) to target/files-look/
for `cargo test -p xtask file_explorers_choices -- --ignored`.

    python tools/mockups/files_art.py
"""
import io, pathlib, subprocess, tempfile
from PIL import Image, ImageDraw, ImageFont

here = pathlib.Path(__file__).resolve().parent
root = here.parent.parent
out = root / 'target/files-look'
out.mkdir(parents=True, exist_ok=True)
NAMES = ['Folder', 'Documents folder', 'Pictures folder', 'Video folder', 'Downloads folder', 'Games folder',
         'Shared folder', 'Music', 'Text file', 'PDF file', 'Music file', 'Video file', 'Archive (zip)',
         'Program file', 'Spreadsheet file', 'SD card (Juanje)', 'CF card (Juanje)', 'My Device', 'USB / PC',
         'Search', 'Programs folder', 'Recent folder', 'Folder, open', 'Document file',
         'Picture file']
CHROME = r'C:\Program Files\Google\Chrome\Application\chrome.exe'
js = '\n'.join(io.open(f, encoding='utf-8').read()
               for f in [here / 'icon_drafts.js'] + sorted(here.glob('icon_drafts_*.js')))
js = js.replace('../../../assets', (root / 'assets').as_uri())
page = '''<!doctype html><meta charset="utf-8"><style>html,body{margin:0;background:transparent}
svg{position:absolute;width:256px;height:256px}</style><body><script>%s
const N=%s;N.forEach((n,i)=>{const k=ICONS[n]?n:Object.keys(ICONS).find(k=>k.replace(/ /g,'')==n.replace(/ /g,''));
if(!k)throw document.title='missing '+n;document.body.insertAdjacentHTML('beforeend',
`<svg viewBox="0 0 256 256" style="left:${(i%%8)*256}px;top:${Math.floor(i/8)*256}px">${ICONS[k]}</svg>`)});
</script></body>''' % (js, repr(NAMES))


def keep(name, im):
    im = im.convert('RGBA')
    (out / f'{name.replace(" / ", " ")}-{im.width}x{im.height}.argb').write_bytes(im.tobytes('raw', 'BGRA'))


with tempfile.TemporaryDirectory() as d:
    html, shot = pathlib.Path(d) / 'a.html', pathlib.Path(d) / 'a.png'
    html.write_text(page, encoding='utf-8')
    subprocess.run([CHROME, '--headless=new', '--disable-gpu', '--hide-scrollbars',
                    '--default-background-color=00000000', f'--window-size=2048,{(len(NAMES) + 7) // 8 * 256}',
                    f'--screenshot={shot}', html.as_uri()], check=True, capture_output=True)
    big = Image.open(shot).convert('RGBA')
for i, n in enumerate(NAMES):
    x, y = i % 8 * 256, i // 8 * 256
    cell = big.crop((x, y, x + 256, y + 256))
    assert cell.getbbox(), f'{n}: not in the drafts'
    for s in (64, 48, 32, 24):
        keep(n, cell.resize((s, s), Image.LANCZOS))

# the nine photos of the candidates' sheet, their captions left out
sheet = Image.open(root / 'docs/design/wallpaper-cands.jpg').convert('RGB')
cw, ch = sheet.width / 5, sheet.height / 2
photos = [sheet.crop((int(c * cw) + 4, int(r * ch) + 4, int(c * cw + cw * .88), int(r * ch + ch * .82)))
          for r in range(2) for c in range(5)][:9]


def fill(im, w, h):
    k = max(w / im.width, h / im.height)
    im = im.resize((max(w, round(im.width * k)), max(h, round(im.height * k))), Image.LANCZOS)
    x, y = (im.width - w) // 2, (im.height - h) // 2
    return im.crop((x, y, x + w, y + h))


for i, p in enumerate(photos):
    for w, h in ((36, 36), (100, 74), (122, 84), (84, 66), (240, 180), (204, 153)):
        keep(f'photo{i}', fill(p, w, h))
whole = fill(photos[4], 436, 300)
for k in range(4):
    x, y = k % 2 * 218, k // 2 * 150
    keep(f'big{k}', whole.crop((x, y, x + 218, y + 150)))
font = r'C:\Windows\Fonts\segoeuib.ttf'
for i, (p, a, b) in enumerate(((6, 'HARBOR', 'LIGHTS'), (3, 'OPEN', 'ROADS'))):
    c = fill(photos[p], 240, 240)
    g = ImageDraw.Draw(c)
    g.text((16, 14), a, font=ImageFont.truetype(font, 46), fill='white')
    g.text((16, 60), b, font=ImageFont.truetype(font, 46), fill='white')
    for w, h in ((36, 36), (122, 84), (84, 66)):
        keep(f'cover{i}', fill(c, w, h))
print(len(list(out.glob('*.argb'))), 'pictures in', out)
