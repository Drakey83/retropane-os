"""R708's sheets: the music player's looks as `cargo xtask ui-preview` drew
them (RP_PREVIEW_ONLY=music-), captioned, into docs/design/mockups/music:

  music-realistic.jpg   A1 Turntable and A2 Glass stage, light and dark
  music-sheet.jpg       every look, light and dark
  music-*-film.jpg      six frames of each look's film; the films
                        themselves go to target/music-films/*.gif
                        (12 frames a second here; the X51v draws 60)

    RP_PREVIEW_ONLY=music- cargo xtask ui-preview
    python tools/mockups/music_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
out = root / 'docs/design/mockups/music'
out.mkdir(parents=True, exist_ok=True)
font = ImageFont.truetype('arial.ttf', 17)


def sheet(name, tiles, cols, scale):
    cap, pad = 34, 12
    tw, th = int(480 * scale), int(640 * scale)
    rows = (len(tiles) + cols - 1) // cols
    img = Image.new('RGB', (cols * (tw + pad) + pad, rows * (th + cap + pad) + pad), (236, 239, 244))
    d = ImageDraw.Draw(img)
    for i, (file, words) in enumerate(tiles):
        x = pad + (i % cols) * (tw + pad)
        y = pad + (i // cols) * (th + cap + pad)
        d.text((x, y + 6), words, fill=(20, 24, 30), font=font)
        tile = Image.open(src / f'{file}.png').convert('RGB')
        if scale != 1:
            tile = tile.resize((tw, th), Image.LANCZOS)
        img.paste(tile, (x, y + cap))
    img.save(out / name, quality=90)
    print(out / name)


REAL = [
    ('music-a2-stage', 'A2 black glass'),
    ('music-a2-blue', 'A2 Media Center blue'),
    ('music-a2-silver', 'A2 silver'),
    ('music-a2-hifi', 'A2 hi-fi shelf'),
    ('music-a2-nocover', 'A2, no cover yet'),
    ('music-a1-turntable', 'A1 Turntable'),
]
FLAT = [
    ('music-m1-record', 'M1 Record'),
    ('music-m2-meters', 'M2 Meters'),
    ('music-m3-library', 'M3 Library first'),
    ('music-w1-classic-large', 'W1 Classic widget, large'),
    ('music-w2-classic-small', 'W2 Classic widget, small'),
]
both = lambda looks: [(n, f'{c} (light)') for n, c in looks] + [(f'{n}-dark', f'{c} (dark)') for n, c in looks]
sheet('music-realistic.jpg', both(REAL), 6, 0.75)
sheet('music-sheet.jpg', both(REAL + FLAT), 11, 0.5)

# The moving pictures: A1's record turning (100 ms a frame); each of A2's
# treatments from a song's start (80 ms a frame).
FILMS = [('a1', 'music-a1-turntable', 100)] + [
    (f'a2{w}', f'music-a2-{w}', 80) for w in ('black', 'blue', 'silver', 'hifi')
]
# The films are big, so they go to target/music-films (not committed);
# docs keeps each as a strip of six of its frames.
films = root / 'target/music-films'
films.mkdir(parents=True, exist_ok=True)
BOX = (0, 104, 480, 600)
for which, name, ms in FILMS:
    for suffix in ('', '-dark'):
        frames = sorted(src.glob(f'music-turn-{which}{suffix}-[0-9][0-9].png'))
        want = 18 if which == 'a1' else 30
        if len(frames) != want:
            continue
        shots = [Image.open(f).convert('RGB').crop(BOX) for f in frames]
        pics = [p.quantize(colors=255, method=Image.MEDIANCUT, dither=Image.NONE) for p in shots]
        # the film ends on the playing look, held a second, then starts again
        gif = films / f'{name}{suffix}.gif'
        times = [ms] * (len(pics) - 1) + [1000 if which != 'a1' else ms]
        pics[0].save(gif, save_all=True, append_images=pics[1:], duration=times, loop=0, optimize=False)
        picks = [0, 3, 6, 10, 13, len(shots) - 1] if which != 'a1' else [0, 3, 6, 9, 12, 15]
        strip = Image.new('RGB', (len(picks) * 240, 248))
        for i, k in enumerate(picks):
            strip.paste(shots[k].resize((240, 248), Image.LANCZOS), (i * 240, 0))
        strip.save(out / f'{name}{suffix}-film.jpg', quality=86)
        print(gif, len(pics), 'frames')
