"""Renders the shell's fonts into Rust glyph tables (ADR-0021).

    python -I tools/shell-assets/fonts.py <DidactGothic-Regular.ttf> <out.rs>

The font is Didact Gothic (SIL Open Font License 1.1; its licence text is
committed next to the output, as the OFL requires). Each size becomes an
`rp_draw::Font`: coverage masks from FreeType's anti-aliasing (via Pillow)
in the 16 steps the 2700G draws (`rp_draw::step16`), two pixels a byte
(`rp_draw::HALF`), placed on the baseline. The output is deterministic, so it is
committed and regenerated only when sizes change; the TTF's SHA-256 is
recorded in it.

Run with `-I` (isolated): the TTF is downloaded data.
"""

import hashlib
import sys
import unicodedata

from PIL import Image, ImageDraw, ImageFont

# name, pixel size, first..last character, extra tracking (spaced capitals
# for labels), characters actually drawn (others are empty entries).
SIZES = [
    # 0x7F draws the degree sign (DEL has no other use) and 0x80 the middle
    # dot (a separator, " · "): the small fonts have no room for the whole
    # Latin-1 range, and the shell needs only these two extras.
    ("UI", 18, 0x20, 0x80, 0, None),
    ("LABEL", 15, 0x20, 0x80, 2, None),
    # The clock's digits and the degree sign, and the calculator's large
    # answer: its point, thousands comma and minus (the answer drew
    # "12.5" as "125" with them missing: R399, run today-0014).
    # 0x3B, right after the colon, draws the degree sign: at its own 0xB0 the
    # table held 117 empty entries (1,872 bytes).
    ("BIG", 76, 0x2C, 0x3B, 0, "0123456789:°.,-"),
    # The calculator's display and keys (docs/design/calculator-rule0.md):
    # numerals with the signs a sum needs, at half the clock's size.
    ("NUM", 36, 0x25, 0x78, 0, "0123456789.,-+x/=%"),
    # The large title of an app's home (design-language.md version 2,
    # 2026-11-14): the app's name and a contact's name at 30 px.
    ("TITLE", 30, 0x20, 0x7E, 0, None),
]


# The letters past ASCII (docs/design/accents.md; 2026-12-25): Latin-1's
# letters and signs, every Latin alphabet of Europe (Welsh and Romanian's
# comma letters among them), and the signs text comes with. Four rare letters
# the font hasn't are left out. Greek's and Cyrillic's letters too (R1019:
# songs and stations are named in them): Russian, Ukrainian, Belarusian,
# Bulgarian, Serbian and Macedonian.
GREEK = [c for c in range(0x386, 0x3CF) if chr(c).isalpha()]
CYRILLIC = [*range(0x400, 0x460), 0x490, 0x491]
MORE = sorted(
    [c for c in list(range(0xA1, 0xAD)) + list(range(0xAE, 0x180)) if chr(c) not in "Ĳĳŉſ"]
    + [ord(c) for c in "ȘșȚțẞẀẁẂẃẄẅỲỳƒ–—‘’‚“”„†‡•…‰‹›€™"]
    + GREEK
    + CYRILLIC
)
# What a letter goes on where Unicode doesn't say (a stroke through it).
ON = dict(zip("ŁłĐđÐĦħŦŧØøĿŀ", "LlDdDHhTtOoLl"))
DOTLESS = 1


def steps(font, ch):
    """`ch`'s pixels that aren't blank, in 16 steps, by their place from the
    pen and the baseline."""
    w, h, left, top, _, mask = glyph(font, ch, 0)
    return {(left + i % w, i // w - top): (c + 8) // 17 for i, c in enumerate(mask) if c >= 9}


def boxed(px):
    """The smallest box holding `px`: (w, h, left, top, its steps)."""
    xs, ys = [x for x, _ in px], [y for _, y in px]
    x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
    rows = [px.get((x, y), 0) for y in range(y0, y1 + 1) for x in range(x0, x1 + 1)]
    return x1 - x0 + 1, y1 - y0 + 1, x0, -y0, rows


def extra(font, code, tracking):
    """A letter past ASCII: the plain letter it goes on and the pixels that
    differ from it (`rp_draw::letters`), or a whole picture where the plain
    letter doesn't lie inside it exactly or saves nothing."""
    ch = chr(code)
    real = steps(font, ch)
    advance = round(font.getlength(ch)) + tracking
    best = (0, boxed(real))
    if code in GREEK or code in CYRILLIC:
        # Whichever plain letter leaves the least to keep: A, P and o are
        # the same pictures in all three alphabets, and keep nothing.
        for base in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz":
            under = steps(font, chr(base))
            if any(real.get(k, 0) < v for k, v in under.items()):
                continue
            own = {k: v for k, v in real.items() if v != under.get(k, 0)}
            if not own:
                _, _, left, top, _ = boxed(under)
                return base, 0, 0, left, top, advance, b""
            made = {k: max(own.get(k, 0), under.get(k, 0)) for k in own.keys() | under.keys()}
            assert made == real, ch
            part = boxed(own)
            if len(part[4]) < len(best[1][4]):
                best = (base, part)
        base, (w, h, left, top, rows) = best
        return base, w, h, left, top, advance, half([c * 17 for c in rows])
    parts = unicodedata.normalize("NFD", ch)
    on = ON.get(ch) or (parts[0] if len(parts) > 1 else None)
    if on == "i" and ch != "į":
        on, base = "ı", DOTLESS
    elif on is not None and on.isascii():
        base = ord(on)
    else:
        on = None
    if on is not None:
        under = steps(font, on)
        if all(real.get(k, 0) >= v for k, v in under.items()):
            own = {k: v for k, v in real.items() if v != under.get(k, 0)}
            part = boxed(own)
            if len(part[4]) < len(best[1][4]):
                best = (base, part)
                made = {k: max(own.get(k, 0), under.get(k, 0)) for k in own.keys() | under.keys()}
                assert made == real, ch
    base, (w, h, left, top, rows) = best
    return base, w, h, left, top, advance, half([c * 17 for c in rows])


def glyph(font, ch, tracking):
    ascent, descent = font.getmetrics()
    pad = 8
    size = (font.size * 2 + pad * 2, ascent + descent + pad * 2)
    img = Image.new("L", size, 0)
    base = pad + ascent
    ImageDraw.Draw(img).text((pad, base), ch, font=font, fill=255, anchor="ls")
    advance = round(font.getlength(ch)) + tracking
    box = img.getbbox()
    if box is None:
        return (0, 0, 0, 0, advance, b"")
    x0, y0, x1, y1 = box
    mask = img.crop(box).tobytes()
    return (x1 - x0, y1 - y0, x0 - pad, base - y0, advance, mask)


def half(mask):
    """Two pixels a byte, the first in the high half, each to the nearest
    of 16 steps as `rp_draw::step16` has it."""
    n = [min(15, (c + 8) // 17) for c in mask]
    n += [0] * (len(n) % 2)
    return bytes(a << 4 | b for a, b in zip(n[::2], n[1::2]))


def main():
    ttf, out = sys.argv[1], sys.argv[2]
    data = open(ttf, "rb").read()
    digest = hashlib.sha256(data).hexdigest()
    lines = [
        "//! Generated by `tools/shell-assets/fonts.py` from Didact Gothic",
        "//! (SIL Open Font License 1.1: `OFL-DidactGothic.txt` in this crate),",
        f"//! `DidactGothic-Regular.ttf` SHA-256 {digest}. Do not edit.",
        "",
        "use rp_draw::{Extra, Font, Glyph, HALF, More};",
        "",
        "const fn g(w: u8, h: u8, left: i8, top: i8, advance: u8, cover: &'static [u8]) -> Glyph {",
        "    Glyph { w, h, left, top, advance, cover, sub: HALF }",
        "}",
        "",
        "const fn e(at: u16, w: u8, h: u8, left: i8, top: i8, advance: u8, base: u8) -> Extra {",
        "    Extra { at, w, h, left, top, advance, base }",
        "}",
        "",
        "/// The letters past ASCII, the same in every font that has them.",
        f"pub static MORE: [u16; {len(MORE)}] = {MORE};",
        "",
    ]
    total = 0
    for name, px, first, last, tracking, only in SIZES:
        font = ImageFont.truetype(ttf, px)
        ascent, descent = font.getmetrics()
        entries = []
        for code in range(first, last + 1):
            ch = {0x7F: "°", 0x80: "·"}.get(code, chr(code))
            if name == "BIG" and code == 0x3B:
                ch = "°"
            if only is not None and ch not in only:
                entries.append("    g(0, 0, 0, 0, 0, &[]),")
                continue
            w, h, left, top, advance, mask = glyph(font, ch, tracking)
            assert w < 256 and h < 256 and -128 <= left < 128 and -128 <= top < 128 and advance < 256
            mask = half(mask)
            total += len(mask)
            body = ",".join(str(b) for b in mask)
            entries.append(f"    g({w}, {h}, {left}, {top}, {advance}, &[{body}]),")
        n = last - first + 1
        more = "None"
        if only is None:
            more = f"Some(&{name}_MORE)"
            cover, seen, extras = b"", {}, []
            for code in MORE:
                base, w, h, left, top, advance, mask = extra(font, code, tracking)
                if mask not in seen:
                    seen[mask] = len(cover)
                    cover += mask
                assert advance < 256 and -128 <= left < 128 and -128 <= top < 128
                extras.append(f"    e({seen[mask]}, {w}, {h}, {left}, {top}, {advance}, {base}),")
            assert len(cover) < 65536
            total += len(cover)
            print(f"{name}: {len(MORE)} letters past ASCII, {len(cover)} bytes of pictures")
        lines.append(f"/// Didact Gothic {px} px" + (f", tracking +{tracking}" if tracking else "") + ".")
        lines.append(f"pub static {name}: Font = Font {{ line: {ascent + descent}, ascent: {ascent}, first: {first}, glyphs: &{name}_GLYPHS, glow: Some(&{name}_GLOW), glows: false, more: {more} }};")
        lines.append("/// The same, with Aero's glow behind its words (the glass over the wallpaper).")
        lines.append(f"pub static {name}_GLOW: Font = Font {{ line: {ascent + descent}, ascent: {ascent}, first: {first}, glyphs: &{name}_GLYPHS, glow: None, glows: true, more: {more} }};")
        lines.append(f"static {name}_GLYPHS: [Glyph; {n}] = [")
        lines.extend(entries)
        lines.append("];")
        lines.append("")
        if only is None:
            body = ",".join(str(b) for b in cover)
            lines.append(f"static {name}_MORE: More = More {{ codes: &MORE, extras: &{name}_EXTRAS, cover: &{name}_COVER }};")
            lines.append(f"static {name}_EXTRAS: [Extra; {len(MORE)}] = [")
            lines.extend(extras)
            lines.append("];")
            lines.append(f"static {name}_COVER: [u8; {len(cover)}] = [{body}];")
            lines.append("")
    with open(out, "w", newline="\n") as f:
        f.write("\n".join(lines))
    print(f"{out}: {total} bytes of coverage")


if __name__ == "__main__":
    main()
