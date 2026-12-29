"""File Explorer's look sheet: the pages `cargo test -p xtask
file_explorers_choices -- --ignored` drew, laid out with the question and the
letters on it, one sheet for each look.

    python tools/mockups/files_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src, to = root / 'target/files-look', root / 'docs/design/mockups/files'
to.mkdir(parents=True, exist_ok=True)
F = lambda s, b=False: ImageFont.truetype(r'C:\Windows\Fonts\segoeui%s.ttf' % ('b' if b else ''), s)
WAYS = [
    ('A', 'One over the other', 'Both cards on the page, whole file names. Four files of each at a time.',
     'Copy down or Move down. A picture shows in the lower half.'),
    ('B', 'One folder, large pictures', 'The other card waits at the right edge and slides in beside it.',
     'Chosen files wait on a shelf: Copy here or Move here. A picture fills the page.'),
    ('C', 'Side by side', 'Both cards on the page, seven files of each. Long names are cut short.',
     'Copy across or Move across. A picture shows on the other side.'),
]
PAGES = [('Home', 'Front page'), ('Folder', 'In a folder'), ('Several', 'Three files chosen'), ('Look', 'Looking at a picture')]
W, H, GAP, LEFT = 408, 544, 22, 30
for look in ('Light', 'Dark'):
    s = Image.new('RGB', (LEFT * 2 + 4 * W + 3 * GAP, 150 + 3 * (H + 104)), (244, 244, 246))
    g = ImageDraw.Draw(s)
    g.text((LEFT, 16), 'File Explorer: which way should it be laid out, A, B or C?', font=F(40, True), fill=(20, 20, 24))
    g.text((LEFT, 72), 'All three do the same things, by stylus and by D-pad (the blue ring is where the D-pad is). '
           'You can mix them: "C with B\'s front page".', font=F(22), fill=(70, 70, 78))
    for c, (_, words) in enumerate(PAGES):
        g.text((LEFT + c * (W + GAP), 108), words, font=F(21, True), fill=(15, 60, 140))
    for r, (way, name, one, two) in enumerate(WAYS):
        y = 142 + r * (H + 104)
        for c, (page, _) in enumerate(PAGES):
            p = Image.open(src / f'{way}-{page}-{look}.png').resize((W, H), Image.LANCZOS)
            s.paste(p, (LEFT + c * (W + GAP), y))
        g.text((LEFT, y + H + 2), way, font=F(46, True), fill=(15, 60, 140))
        g.text((LEFT + 52, y + H + 8), name, font=F(24, True), fill=(20, 20, 24))
        g.text((LEFT + 52, y + H + 42), f'{one} {two}', font=F(21), fill=(70, 70, 78))
    s.save(to / f'files-{look.lower()}.jpg', quality=90)
    print(to / f'files-{look.lower()}.jpg', s.size)
