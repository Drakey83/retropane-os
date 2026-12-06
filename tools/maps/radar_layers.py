"""Draws the radar's base map as layers (`RPML`, rp_weather::maplayers) for a
place and zoom: R184 step 1, docs/research/sheets/r184-radar-map-looks.md.

    radar_layers.py <maps dir> <font> <out file> <lat> <lon> <zoom>
    radar_layers.py --index <maps dir>   (the index alone, built ahead)

The view is the device's (rp_weather::tiles::View::centred): 480 x 462
pixels of web Mercator at `zoom`, centred on the place. Data: Natural Earth
(public domain, `<maps dir>/ne/*.geojson`) and the open elevation tiles
(terrarium PNGs, fetched once into `<maps dir>/terrain/`). No colours here:
the device colours the layers in each look, so the looks live in one place
(rp_weather::maplayers::palette).

Everything is drawn at twice the size and averaged down, so each layer's
byte is how much of the pixel it covers (anti-aliased edges).

Speed (R472, the owner's run today-0013: a contact's first map took 5.6 s,
nearly all of it here):
- **The textbook way** parses the GeoJSON whole each draw (100 MB of the
  world for a 50 km view: a second of JSON alone) and fetches the elevation
  tiles one after another (six round trips to S3 for a new place).
- **Ours**: each Natural Earth file is indexed once into flat arrays
  (`<maps dir>/ne-index`, rebuilt when the file changes): every ring or
  line's points in one memory-mapped array, its box beside it, so a draw
  reads only the pieces whose boxes meet the view; the missing tiles are
  fetched at once, in parallel.
- **Why it wins**: the same bytes out (the pieces kept are those the
  whole-file walk kept, in its order), the parse gone after the first map,
  and a new place's tiles in one round trip's time."""
import concurrent.futures, hashlib, json, math, os, pathlib, sys, urllib.request, zlib
import numpy as np
from PIL import Image, ImageDraw, ImageFont

INDEX_ONLY = sys.argv[1] == '--index'
if INDEX_ONLY:
    maps = pathlib.Path(sys.argv[2])
    fontp, out, LAT, LON, Z = None, None, 0.0, 0.0, 3
else:
    maps, fontp, out = pathlib.Path(sys.argv[1]), sys.argv[2], pathlib.Path(sys.argv[3])
    LAT, LON, Z = float(sys.argv[4]), float(sys.argv[5]), int(sys.argv[6])
W, H, S = 480, 462, 2
WORLD = 256 * 2 ** Z
# The layers, in the file's order (maplayers::Layer).
LAND, SHADE, RIVER, BORDER, ROAD, COAST, HALO, TEXT = range(8)


def merc(lon, lat):
    x = (lon + 180) / 360 * WORLD
    r = math.radians(max(-85.0, min(85.0, lat)))
    y = (1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2 * WORLD
    return x, y


# The view's top left, as the device works it out (whole pixels).
CX, CY = merc(LON, LAT)
X0, Y0 = math.floor(CX) - W // 2, math.floor(CY) - H // 2


def px(lon, lat):
    x, y = merc(lon, lat)
    return ((x - X0) * S, (y - Y0) * S)


def lonlat(x, y):
    lon = x / WORLD * 360 - 180
    lat = math.degrees(math.atan(math.sinh(math.pi * (1 - 2 * y / WORLD))))
    return lon, lat


LON0, LAT1 = lonlat(X0 - 64, Y0 - 64)
LON1, LAT0 = lonlat(X0 + W + 64, Y0 + H + 64)


def inbox(coords):
    xs = [c[0] for c in coords]
    ys = [c[1] for c in coords]
    return not (max(xs) < LON0 or min(xs) > LON1 or max(ys) < LAT0 or min(ys) > LAT1)


def load(name):
    return json.load(open(maps / 'ne' / (name + '.geojson'), encoding='utf-8'))['features']


def rings(geom):
    if not geom:
        return []
    t, c = geom['type'], geom['coordinates']
    return [c] if t == 'Polygon' else c if t == 'MultiPolygon' else []


def lines(geom):
    if not geom:
        return []
    t, c = geom['type'], geom['coordinates']
    return [c] if t == 'LineString' else c if t == 'MultiLineString' else []


# The index (R472): per file, `pts` (every point, lon and lat), `ring` (each
# ring's first point, and the end), `part` (each piece's first ring, and the
# end: a polygon's outer ring then its holes; a line one ring), `box` (each
# piece's first ring's box: lon0, lat0, lon1, lat1, as `inbox` tests it) and
# `tag` (each piece's road kind: 1 major); places as their own arrays.
INDEX_VERSION = 1


def index(name, kind):
    src = maps / 'ne' / (name + '.geojson')
    st = src.stat()
    key = hashlib.sha1(f'{INDEX_VERSION} {kind} {st.st_size} {st.st_mtime_ns}'.encode()).hexdigest()[:12]
    d = maps / 'ne-index' / f'{name}.{key}'
    if not (d / 'done').exists():
        tmp = maps / 'ne-index' / f'{name}.{key}.tmp{os.getpid()}'
        tmp.mkdir(parents=True, exist_ok=True)
        feats = load(name)
        if kind == 'places':
            got = [(f['geometry']['coordinates'][:2], f['properties'].get('pop_max', 0) or 0, f['properties']['name']) for f in feats if f['geometry']]
            np.save(tmp / 'at.npy', np.array([g[0] for g in got], np.float64).reshape(-1, 2))
            np.save(tmp / 'pop.npy', np.array([g[1] for g in got], np.int64))
            (tmp / 'names.json').write_text(json.dumps([g[2] for g in got]), encoding='utf-8')
        else:
            pts, ring, part, box, tag = [], [0], [0], [], []
            for f in feats:
                major = 'Major' in f['properties'].get('type', '') if kind == 'roads' else False
                ps = rings(f['geometry']) if kind == 'polys' else [[l] for l in lines(f['geometry'])]
                for p in ps:
                    for r in p:
                        pts.extend(c[:2] for c in r)
                        ring.append(len(pts))
                    part.append(len(ring) - 1)
                    xs = [c[0] for c in p[0]] or [0.0]
                    ys = [c[1] for c in p[0]] or [0.0]
                    box.append((min(xs), min(ys), max(xs), max(ys)))
                    tag.append(1 if major else 0)
            np.save(tmp / 'pts.npy', np.array(pts, np.float64).reshape(-1, 2))
            np.save(tmp / 'ring.npy', np.array(ring, np.int64))
            np.save(tmp / 'part.npy', np.array(part, np.int64))
            np.save(tmp / 'box.npy', np.array(box, np.float64).reshape(-1, 4))
            np.save(tmp / 'tag.npy', np.array(tag, np.int8))
        (tmp / 'done').write_text(key)
        try:
            tmp.rename(d)
        except OSError:
            # Another draw indexed it first: theirs is the same.
            for f in tmp.iterdir():
                f.unlink()
            tmp.rmdir()
    return d


def pieces(name, kind, major=None):
    """The pieces of `name` whose first ring's box meets the view, in the
    file's order: each a list of rings, each a list of [lon, lat]."""
    d = index(name, kind)
    box = np.load(d / 'box.npy')
    keep = ~((box[:, 2] < LON0) | (box[:, 0] > LON1) | (box[:, 3] < LAT0) | (box[:, 1] > LAT1))
    if major is not None:
        keep &= np.load(d / 'tag.npy') == (1 if major else 0)
    pts = np.load(d / 'pts.npy', mmap_mode='r')
    ring, part = np.load(d / 'ring.npy'), np.load(d / 'part.npy')
    return [[pts[ring[r]:ring[r + 1]].tolist() for r in range(part[k], part[k + 1])] for k in np.flatnonzero(keep)]


def canvas():
    return Image.new('L', (W * S, H * S), 0)


def down(img):
    """Twice the size averaged down: each pixel's coverage, 0-255."""
    return np.asarray(img.resize((W, H), Image.BOX), dtype=np.uint8)


def polys(img, ps, holes=True):
    d = ImageDraw.Draw(img)
    for p in ps:
        if len(p[0]) > 2:
            d.polygon([px(*c[:2]) for c in p[0]], fill=255)
        if holes:
            for h in p[1:]:
                if len(h) > 2:
                    d.polygon([px(*c[:2]) for c in h], fill=0)


if INDEX_ONLY:
    # The relay's start (xtask net): every file indexed before a map is
    # asked, so no map waits for it.
    for name, kind in [('ne_10m_land', 'polys'), ('ne_10m_minor_islands', 'polys'), ('ne_10m_lakes', 'polys'),
                       ('ne_10m_rivers_lake_centerlines', 'lines'), ('ne_10m_admin_1_states_provinces_lines', 'lines'),
                       ('ne_10m_roads', 'roads'), ('ne_10m_populated_places_simple', 'places')]:
        if (maps / 'ne' / (name + '.geojson')).exists():
            index(name, kind)
    sys.exit(0)

land = pieces('ne_10m_land', 'polys') + pieces('ne_10m_minor_islands', 'polys')
lakes = pieces('ne_10m_lakes', 'polys')
layers = np.zeros((8, H, W), np.uint8)

# Land, less the lakes.
m = canvas()
polys(m, land)
d = ImageDraw.Draw(m)
for p in lakes:
    if len(p[0]) > 2:
        d.polygon([px(*c[:2]) for c in p[0]], fill=0)
landm = down(m)
layers[LAND] = landm
# The coast: the land's edge, a pixel wide.
edge = np.zeros((H, W), np.int32)
lm = landm.astype(np.int32)
for dy, dx in ((0, 1), (1, 0), (0, -1), (-1, 0)):
    edge = np.maximum(edge, np.abs(lm - np.roll(np.roll(lm, dy, 0), dx, 1)))
layers[COAST] = np.clip(edge, 0, 255).astype(np.uint8)

# Rivers, borders, roads: lines at their widths (major roads 2 px whole,
# minor 1 px at half).
def strokes(layer, items, width, value=255):
    img = canvas()
    d = ImageDraw.Draw(img)
    for l in items:
        if len(l) > 1:
            d.line([px(*c[:2]) for c in l], fill=value, width=width * S)
    layers[layer] = np.maximum(layers[layer], down(img))


strokes(RIVER, [p[0] for p in pieces('ne_10m_rivers_lake_centerlines', 'lines')], 1)
strokes(BORDER, [p[0] for p in pieces('ne_10m_admin_1_states_provinces_lines', 'lines')], 1)
strokes(ROAD, [p[0] for p in pieces('ne_10m_roads', 'roads', major=False)], 1, 128)
strokes(ROAD, [p[0] for p in pieces('ne_10m_roads', 'roads', major=True)], 2)

# The terrain's light, from the open elevation tiles at this zoom
# (terrarium: height = R * 256 + G + B / 256 - 32768 metres).
def tile(z, x, y):
    p = maps / 'terrain' / f'{z}_{x}_{y}.png'
    if not p.exists():
        p.parent.mkdir(parents=True, exist_ok=True)
        url = f'https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png'
        req = urllib.request.Request(url, headers={'User-Agent': 'RetroPane-dev-maps'})
        # Whole or not at all: the relay draws zooms side by side (R472).
        t = p.with_name(p.name + f'.tmp{os.getpid()}')
        t.write_bytes(urllib.request.urlopen(req, timeout=20).read())
        os.replace(t, p)
    a = np.asarray(Image.open(p).convert('RGB'), dtype=np.float64)
    return a[..., 0] * 256 + a[..., 1] + a[..., 2] / 256 - 32768


n = 2 ** Z
tx0, ty0 = X0 // 256, Y0 // 256
tx1, ty1 = (X0 + W - 1) // 256, (Y0 + H - 1) // 256
# A new place's tiles fetched at once (R472), then read as before.
need = [(tx % n, ty) for ty in range(ty0, ty1 + 1) for tx in range(tx0, tx1 + 1) if 0 <= ty < n]
with concurrent.futures.ThreadPoolExecutor(max(1, len(need))) as pool:
    list(pool.map(lambda t: tile(Z, *t) is None, need))
mosaic = np.zeros(((ty1 - ty0 + 1) * 256, (tx1 - tx0 + 1) * 256))
for j, ty in enumerate(range(ty0, ty1 + 1)):
    for i, tx in enumerate(range(tx0, tx1 + 1)):
        if 0 <= ty < n:
            mosaic[j * 256:(j + 1) * 256, i * 256:(i + 1) * 256] = tile(Z, tx % n, ty)
elev = mosaic[Y0 - ty0 * 256:Y0 - ty0 * 256 + H, X0 - tx0 * 256:X0 - tx0 * 256 + W]
cell = 156543.03 * math.cos(math.radians(LAT)) / 2 ** Z
gy, gx = np.gradient(elev, cell)
# Steeper at the wide zooms, where a pixel spans a kilometre or more.
slope = np.arctan(np.hypot(gx, gy) * 3.0 * 2 ** (max(0, 9 - Z) / 2))
aspect = np.arctan2(-gx, gy)
az, alt = math.radians(315), math.radians(45)
shade = np.sin(alt) * np.cos(slope) + np.cos(alt) * np.sin(slope) * np.cos(az - aspect)
layers[SHADE] = (np.clip(shade, 0, 1) * 255).astype(np.uint8)

# Places: the biggest that fit, clear of the page's panels (the layer chip
# at the top, the timeline at the bottom) and of each other.
font = ImageFont.truetype(fontp, 15 * S)
small = ImageFont.truetype(fontp, 13 * S)
cand = []
pd = index('ne_10m_populated_places_simple', 'places')
names = json.loads((pd / 'names.json').read_text(encoding='utf-8'))
for (lon, lat), pop, name in zip(np.load(pd / 'at.npy').tolist(), np.load(pd / 'pop.npy').tolist(), names):
    x, y = px(lon, lat)
    if 12 * S < x < (W - 120) * S and 64 * S < y < (H - 96) * S:
        cand.append((pop, name, x, y))
cand.sort(reverse=True)
text, halo = canvas(), canvas()
dt, dh = ImageDraw.Draw(text), ImageDraw.Draw(halo)
taken = []
for pop, name, x, y in cand:
    f = font if len(taken) < 3 else small
    box = dt.textbbox((x + 8 * S, y - 9 * S), name, font=f)
    box = (min(box[0], x - 5 * S), box[1] - 3 * S, box[2] + 3 * S, box[3] + 3 * S)
    if any(not (box[2] < b[0] or box[0] > b[2] or box[3] < b[1] or box[1] > b[3]) for b in taken):
        continue
    taken.append(box)
    r = (4 if len(taken) == 1 else 3) * S
    dh.ellipse((x - r - S, y - r - S, x + r + S, y + r + S), fill=255)
    dt.ellipse((x - r, y - r, x + r, y + r), fill=255)
    dh.text((x + 8 * S, y - 9 * S), name, font=f, fill=255, stroke_width=2 * S, stroke_fill=255)
    dt.text((x + 8 * S, y - 9 * S), name, font=f, fill=255)
    if len(taken) == 8:
        break
layers[HALO] = down(halo)
layers[TEXT] = down(text)

# The file (version 2, R184 step 3): header, each layer's stream length,
# then one zlib stream a layer (the device unpacks a layer a pass), each row
# as differences from its left.
diff = layers.copy()
diff[:, :, 1:] = (layers[:, :, 1:].astype(np.int16) - layers[:, :, :-1]).astype(np.uint8)
streams = [zlib.compress(diff[k].tobytes(), 9) for k in range(8)]
head = b'RPML' + bytes([2]) + W.to_bytes(2, 'little') + H.to_bytes(2, 'little') + bytes([8]) + bytes(range(8))
head += b''.join(len(z).to_bytes(4, 'little') for z in streams)
# Whole or not at all (R472: the relay draws a zoom ahead while it may be
# asked for it, and answers the file once it is there).
tmp = out.with_name(out.name + f'.tmp{os.getpid()}')
tmp.write_bytes(head + b''.join(streams))
os.replace(tmp, out)
print(f'{out}: {out.stat().st_size} bytes, {len(taken)} places')
