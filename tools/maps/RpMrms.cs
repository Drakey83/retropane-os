// The dock relay's rain from the US National Weather Service (R159, the
// pick B, 2026-12-25): NOAA's MRMS, every US and Canadian radar merged into
// one grid of the rain reaching the ground, a new one every two minutes,
// free for any use (Amazon's open data, bucket noaa-mrms-pds).
//
// Iterate, don't imitate: web maps ask a tile service for pictures of the
// rain in the service's colors, at the zooms it sells. This reads the
// numbers themselves (GRIB2, a 16-bit PNG inside) and draws them once at the
// X51v's own pixels, in the colors of the page's own LIGHT to HEAVY scale,
// as the RPRN frame the device already takes: nothing changes on the device
// but the name of the source. A frame is the whole country (1.7 MB, 24.5
// million points), so only the rows and columns under the view are kept, the
// file read as a stream and left at the view's foot.
//
// Used where the view is covered; RainViewer (RpRain.cs) everywhere else.
// Loaded with RpRain.cs in one Add-Type (Windows PowerShell 5.1: C# 5).
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading.Tasks;

public static class RpMrms
{
    const string Bucket = "https://noaa-mrms-pds.s3.amazonaws.com/";
    const string Product = "CONUS/PrecipRate_00.00/";
    // The most a frame's file may be (1.7 MB on a wet Christmas Eve).
    const int MaxFile = 16 * 1024 * 1024;
    // The most points a side (the country is 7000 x 3500).
    const int MaxSide = 20000;

    static readonly ConcurrentDictionary<long, Task<byte[]>> Files =
        new ConcurrentDictionary<long, Task<byte[]>>();
    static readonly ConcurrentDictionary<string, Task<byte[]>> Frames =
        new ConcurrentDictionary<string, Task<byte[]>>();

    // ---- The list ----

    static readonly DateTime Epoch = new DateTime(1970, 1, 1, 0, 0, 0, DateTimeKind.Utc);

    static string Key(long unix)
    {
        DateTime t = Epoch.AddSeconds(unix);
        return Product + t.ToString("yyyyMMdd", CultureInfo.InvariantCulture)
            + "/MRMS_PrecipRate_00.00_" + t.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture) + ".grib2.gz";
    }

    // The times in a bucket listing, oldest first.
    public static List<long> Times(string xml)
    {
        List<long> all = new List<long>();
        foreach (Match m in Regex.Matches(xml, @"<Key>[^<]*_(\d{8}-\d{6})\.grib2\.gz</Key>"))
        {
            DateTime t;
            if (DateTime.TryParseExact(m.Groups[1].Value, "yyyyMMdd-HHmmss", CultureInfo.InvariantCulture,
                DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal, out t))
            {
                all.Add((long)(t - Epoch).TotalSeconds);
            }
        }
        all.Sort();
        return all;
    }

    // The loop's frames, 13 at most: the newest, and before it every ten
    // minutes on the clock for two hours. A refresh two minutes on then asks
    // for one new frame, not thirteen.
    public static long[] Pick(List<long> all)
    {
        if (all.Count == 0) return new long[0];
        long newest = all[all.Count - 1];
        List<long> got = new List<long>();
        foreach (long t in all)
        {
            if (t % 600 == 0 && t < newest && t >= newest - 7200) got.Add(t);
        }
        while (got.Count > 12) got.RemoveAt(0);
        got.Add(newest);
        return got.ToArray();
    }

    // The frames to show for the view, or none when MRMS can't serve it (no
    // answer, none in the last 20 minutes, or under nine tenths of the view
    // covered by its radars).
    public static long[] List(int z, int tx, int ty, int ox, int oy, string ua)
    {
        long now = (long)(DateTime.UtcNow - Epoch).TotalSeconds;
        List<long> all = new List<long>();
        long from = now - 7800;
        string day0 = Key(from).Substring(0, Product.Length + 9);
        string day1 = Key(now).Substring(0, Product.Length + 9);
        foreach (string day in day0 == day1 ? new string[] { day1 } : new string[] { day0, day1 })
        {
            string url = Bucket + "?list-type=2&prefix=" + day + "&start-after=" + Key(from);
            all.AddRange(Times(Encoding.UTF8.GetString(RpRain.Get(url, ua).Result)));
        }
        all.Sort();
        long[] pick = Pick(all);
        if (pick.Length == 0 || pick[pick.Length - 1] < now - 1200) return new long[0];
        byte[] file = File(pick[pick.Length - 1], ua).Result;
        if (Cut(file, z, tx, ty, ox, oy).Covered() < 0.9) return new long[0];
        Keep(pick);
        return pick;
    }

    static void Keep(long[] times)
    {
        HashSet<long> keep = new HashSet<long>(times);
        foreach (long t in Files.Keys)
        {
            Task<byte[]> gone;
            if (!keep.Contains(t)) Files.TryRemove(t, out gone);
        }
        foreach (string k in Frames.Keys)
        {
            Task<byte[]> gone;
            if (!keep.Contains(long.Parse(k.Substring(0, k.IndexOf('|')), CultureInfo.InvariantCulture))) Frames.TryRemove(k, out gone);
        }
    }

    // ---- A frame ----

    static Task<byte[]> File(long t, string ua)
    {
        // (one that failed is fetched again, not kept as failed)
        Task<byte[]> had;
        if (Files.TryGetValue(t, out had) && had.IsFaulted) Files.TryRemove(t, out had);
        return Files.GetOrAdd(t, k => RpRain.Get(Bucket + Key(k), ua));
    }

    // The frame of `t` for the view as RPRN, made once; it faults if the
    // file can't be fetched or read.
    public static Task<byte[]> Frame(long t, int z, int tx, int ty, int ox, int oy, string ua)
    {
        string key = t.ToString(CultureInfo.InvariantCulture) + "|" + z + "|" + tx + "|" + ty + "|" + ox + "|" + oy;
        return Frames.GetOrAdd(key, k => Make(t, z, tx, ty, ox, oy, ua));
    }

    static async Task<byte[]> Make(long t, int z, int tx, int ty, int ox, int oy, string ua)
    {
        byte[] file = await File(t, ua).ConfigureAwait(false);
        return await Task.Run(() => Encode(file, z, tx, ty, ox, oy)).ConfigureAwait(false);
    }

    // Every frame made in the background, the newest first, two at a time
    // (a phone's hotspot isn't filled by thirteen downloads at once).
    public static void Prefetch(long[] times, int z, int tx, int ty, int ox, int oy, string ua)
    {
        Task.Run(async () =>
        {
            for (int k = times.Length - 1; k >= 0; k -= 2)
            {
                Task<byte[]> a = Frame(times[k], z, tx, ty, ox, oy, ua);
                Task<byte[]> b = k > 0 ? Frame(times[k - 1], z, tx, ty, ox, oy, ua) : a;
                try { await Task.WhenAll(a, b).ConfigureAwait(false); } catch (Exception) { }
            }
        });
    }

    // Time `t` forgotten (its fetch failed: asked again, fetched again).
    public static void Drop(long t)
    {
        Task<byte[]> gone;
        Files.TryRemove(t, out gone);
        string head = t.ToString(CultureInfo.InvariantCulture) + "|";
        foreach (string k in Frames.Keys)
        {
            if (k.StartsWith(head, StringComparison.Ordinal)) Frames.TryRemove(k, out gone);
        }
    }

    public static byte[] Encode(byte[] gz, int z, int tx, int ty, int ox, int oy)
    {
        Window w = Cut(gz, z, tx, ty, ox, oy);
        // Twelve steps between the scale's five colors: 64 made the nor'easter
        // of 2026-12-24 a 248 KB frame, 12 makes it 111 KB (a dry view 2 KB),
        // and the bands read against the page's scale. Fewer only when a
        // storm would make the frame more than the device takes.
        for (int steps = 12; ; steps -= 2)
        {
            byte[] f = RpRain.Runs(w.Draw(steps), RpRain.W, 0);
            if (steps == 6 || (f != null && f.Length <= 240000)) return f;
        }
    }

    // ---- The view on the grid ----

    // The points of the grid under a view: rain in mm/h, below 0 where no
    // radar sees.
    public sealed class Window
    {
        public int I0, J0, Ni, Nj;
        public float[] V;
        // Each view column's and row's place on the grid, in points.
        public double[] X = new double[RpRain.W];
        public double[] Y = new double[RpRain.H];

        // `V` at a point, or -3 (no radar) off the grid.
        float At(int i, int j)
        {
            i -= I0;
            j -= J0;
            return i < 0 || j < 0 || i >= Ni || j >= Nj ? -3f : V[j * Ni + i];
        }

        // The share of the view its radars cover.
        public double Covered()
        {
            int seen = 0, all = 0;
            for (int y = 0; y < RpRain.H; y += 6)
            {
                for (int x = 0; x < RpRain.W; x += 6)
                {
                    all++;
                    if (At((int)Math.Round(X[x]), (int)Math.Round(Y[y])) >= 0) seen++;
                }
            }
            return (double)seen / all;
        }

        // The view's pixels: the four points round each blended (on the
        // scale's own even steps, not in mm/h: a cloudburst's edge isn't
        // smeared over the drizzle beside it).
        public int[] Draw(int steps)
        {
            uint[] ramp = Ramp(steps);
            int[] px = new int[RpRain.W * RpRain.H];
            for (int y = 0; y < RpRain.H; y++)
            {
                int j = (int)Math.Floor(Y[y]);
                double fy = Y[y] - j;
                for (int x = 0; x < RpRain.W; x++)
                {
                    int i = (int)Math.Floor(X[x]);
                    double fx = X[x] - i;
                    double v = (Scale(At(i, j)) * (1 - fx) + Scale(At(i + 1, j)) * fx) * (1 - fy)
                        + (Scale(At(i, j + 1)) * (1 - fx) + Scale(At(i + 1, j + 1)) * fx) * fy;
                    // (the lightest step starts at half its own rate, so a
                    // lone wet point still shows)
                    int s = (int)(v * steps);
                    if (v > 0.04) px[y * RpRain.W + x] = (int)ramp[Math.Min(s, steps - 1)];
                }
            }
            return px;
        }
    }

    // The page's scale (rp_weather::radar::STEPS, LIGHT to HEAVY), at the
    // US weather service's own bounds: light to 2.5 mm/h (0.1 in), moderate
    // to 7.6 (0.3 in), heavy above, here split at 25 and 50 (1 and 2 in).
    static readonly double[] Rate = { 0.1, 2.5, 7.6, 25, 50 };
    static readonly uint[] Color = { 0x3CBE50, 0x1E963C, 0xEBD73C, 0xF08C28, 0xDC3232 };
    // See-through all the way up, so the towns under the rain keep their
    // names (the light maps raise it by 1.35 and 1.44: maplayers::rain_k).
    static readonly int[] Alpha = { 80, 115, 145, 170, 185 };

    // A rate on the scale, 0 (none) to 1 (the heaviest), even by eye: the
    // logarithm between the bounds.
    public static double Scale(double mm)
    {
        if (mm < 0.05) return 0;
        if (mm <= Rate[0]) return 0.05;
        for (int k = 1; k < Rate.Length; k++)
        {
            if (mm < Rate[k])
            {
                double f = Math.Log(mm / Rate[k - 1]) / Math.Log(Rate[k] / Rate[k - 1]);
                return 0.05 + 0.95 * (k - 1 + f) / (Rate.Length - 1);
            }
        }
        return 1;
    }

    static uint[] Ramp(int steps)
    {
        uint[] c = new uint[steps];
        for (int s = 0; s < steps; s++)
        {
            double at = Math.Max(0, ((s + 0.5) / steps - 0.05) / 0.95) * (Rate.Length - 1);
            int k = Math.Min((int)at, Rate.Length - 2);
            double f = Math.Min(1, at - k);
            uint v = (uint)Math.Round(Alpha[k] + (Alpha[k + 1] - Alpha[k]) * f) << 24;
            for (int sh = 0; sh <= 16; sh += 8)
            {
                double a = (Color[k] >> sh) & 0xFF, b = (Color[k + 1] >> sh) & 0xFF;
                v |= (uint)Math.Round(a + (b - a) * f) << sh;
            }
            c[s] = v;
        }
        return c;
    }

    // ---- The file ----

    static InvalidDataException Bad(string what)
    {
        return new InvalidDataException("MRMS: " + what);
    }

    static uint U32(byte[] b, int at)
    {
        return (uint)b[at] << 24 | (uint)b[at + 1] << 16 | (uint)b[at + 2] << 8 | b[at + 3];
    }

    // GRIB's signed numbers: a sign bit, then the size.
    static int Signed(uint v, int bits)
    {
        uint top = 1u << (bits - 1);
        return (v & top) != 0 ? -(int)(v & (top - 1)) : (int)v;
    }

    static byte[] Gunzip(byte[] gz)
    {
        using (GZipStream g = new GZipStream(new MemoryStream(gz), CompressionMode.Decompress))
        using (MemoryStream to = new MemoryStream())
        {
            byte[] buf = new byte[65536];
            int n;
            while ((n = g.Read(buf, 0, buf.Length)) > 0)
            {
                to.Write(buf, 0, n);
                if (to.Length > 4L * MaxFile) throw Bad("too big");
            }
            return to.ToArray();
        }
    }

    // The points of `gz` (a GRIB2 file, as the bucket keeps it) under the
    // view whose top left is (ox, oy) in tile (tx, ty) at zoom z. Every
    // length and count in the file is checked before it is used.
    public static Window Cut(byte[] gz, int z, int tx, int ty, int ox, int oy)
    {
        if (gz.Length > MaxFile) throw Bad("too big");
        byte[] b = Gunzip(gz);
        if (b.Length < 20 || b[0] != 'G' || b[1] != 'R' || b[2] != 'I' || b[3] != 'B' || b[7] != 2) throw Bad("not GRIB2");
        int grid = -1, rep = -1, data = -1, end = 0;
        for (int at = 16; data < 0; )
        {
            if (at + 5 > b.Length) throw Bad("cut short");
            uint len = U32(b, at);
            if (len < 5 || len > b.Length - at) throw Bad("a section past the end");
            int least = 5;
            if (b[at + 4] == 3) { grid = at; least = 72; }
            if (b[at + 4] == 5) { rep = at; least = 21; }
            if (b[at + 4] == 6) { least = 6; }
            if (b[at + 4] == 7) { data = at + 5; end = at + (int)len; }
            if (len < least) throw Bad("a short section");
            if (b[at + 4] == 6 && b[at + 5] != 255) throw Bad("a bitmap");
            at += (int)len;
        }
        if (grid < 0 || rep < 0) throw Bad("no grid");
        if (b[grid + 12] != 0 || b[grid + 13] != 0) throw Bad("not a latitude and longitude grid");
        if (b[rep + 9] != 0 || b[rep + 10] != 41) throw Bad("not PNG packed");
        uint ni = U32(b, grid + 30), nj = U32(b, grid + 34);
        if (ni < 2 || nj < 2 || ni > MaxSide || nj > MaxSide) throw Bad("its size");
        // From the north west, eastward then south (scan mode 0).
        if (b[grid + 71] != 0) throw Bad("its order");
        double la1 = Signed(U32(b, grid + 46), 32) / 1e6, lo1 = Signed(U32(b, grid + 50), 32) / 1e6;
        double di = U32(b, grid + 63) / 1e6, dj = U32(b, grid + 67) / 1e6;
        if (di <= 0 || dj <= 0) throw Bad("its step");
        if (lo1 > 180) lo1 -= 360;
        byte[] r = { b[rep + 14], b[rep + 13], b[rep + 12], b[rep + 11] };
        double refv = BitConverter.ToSingle(r, 0);
        double two = Math.Pow(2, Signed((uint)(b[rep + 15] << 8 | b[rep + 16]), 16));
        double ten = Math.Pow(10, Signed((uint)(b[rep + 17] << 8 | b[rep + 18]), 16));

        Window w = new Window();
        double world = 256.0 * (1 << z);
        for (int x = 0; x < RpRain.W; x++)
        {
            double lon = (tx * 256.0 + ox + x + 0.5) / world * 360 - 180;
            w.X[x] = (lon - lo1) / di;
        }
        for (int y = 0; y < RpRain.H; y++)
        {
            double m = Math.PI * (1 - 2 * (ty * 256.0 + oy + y + 0.5) / world);
            double lat = Math.Atan(Math.Sinh(m)) * 180 / Math.PI;
            w.Y[y] = (la1 - lat) / dj;
        }
        int i0 = (int)Math.Max(0, Math.Floor(w.X[0]));
        int i1 = (int)Math.Min(ni - 1, Math.Floor(w.X[RpRain.W - 1]) + 1);
        int j0 = (int)Math.Max(0, Math.Floor(w.Y[0]));
        int j1 = (int)Math.Min(nj - 1, Math.Floor(w.Y[RpRain.H - 1]) + 1);
        w.V = new float[0];
        if (i1 < i0 || j1 < j0) return w;
        w.I0 = i0;
        w.J0 = j0;
        w.Ni = i1 - i0 + 1;
        w.Nj = j1 - j0 + 1;
        w.V = new float[w.Ni * w.Nj];
        Png(b, data, end, (int)ni, (int)nj, w, refv, two, ten);
        return w;
    }

    // The gray PNG in b[from..end], its rows read to the view's foot, the
    // view's points put in `w`.
    static void Png(byte[] b, int from, int end, int ni, int nj, Window w, double refv, double two, double ten)
    {
        byte[] sig = { 137, 80, 78, 71, 13, 10, 26, 10 };
        if (end - from < 33) throw Bad("no PNG");
        for (int k = 0; k < 8; k++) if (b[from + k] != sig[k]) throw Bad("no PNG");
        int depth = 0;
        MemoryStream z = new MemoryStream();
        for (int at = from + 8; ; )
        {
            if (at + 12 > end) throw Bad("its PNG cut short");
            uint len = U32(b, at);
            if (len > end - at - 12) throw Bad("a chunk past the end");
            uint kind = U32(b, at + 4);
            if (kind == 0x49484452)
            {
                if (len != 13 || U32(b, at + 8) != ni || U32(b, at + 12) != nj) throw Bad("its PNG's size");
                depth = b[at + 16];
                // gray, plain rows
                if ((depth != 8 && depth != 16) || b[at + 17] != 0 || b[at + 20] != 0) throw Bad("its PNG's kind");
            }
            if (kind == 0x49444154) z.Write(b, at + 8, (int)len);
            if (kind == 0x49454E44) break;
            at += 12 + (int)len;
        }
        if (depth == 0 || z.Length < 6) throw Bad("an empty PNG");
        z.Position = 2; // zlib's own two bytes
        int bpp = depth / 8, stride = ni * bpp;
        byte[] row = new byte[stride], up = new byte[stride];
        using (DeflateStream d = new DeflateStream(z, CompressionMode.Decompress))
        using (BufferedStream s = new BufferedStream(d, 1 << 16))
        {
            for (int j = 0; j < w.J0 + w.Nj; j++)
            {
                int filter = s.ReadByte();
                for (int n = 0; n < stride; )
                {
                    int got = s.Read(row, n, stride - n);
                    if (got <= 0) throw Bad("its rows cut short");
                    n += got;
                }
                Unfilter(filter, row, up, bpp);
                if (j >= w.J0)
                {
                    int o = (j - w.J0) * w.Ni;
                    for (int i = 0; i < w.Ni; i++)
                    {
                        int p = (w.I0 + i) * bpp;
                        int v = bpp == 2 ? row[p] << 8 | row[p + 1] : row[p];
                        w.V[o + i] = (float)((refv + v * two) / ten);
                    }
                }
                byte[] t = up;
                up = row;
                row = t;
            }
        }
    }

    static void Unfilter(int filter, byte[] row, byte[] up, int bpp)
    {
        int n = row.Length;
        switch (filter)
        {
            case 0:
                return;
            case 1:
                for (int i = bpp; i < n; i++) row[i] += row[i - bpp];
                return;
            case 2:
                for (int i = 0; i < n; i++) row[i] += up[i];
                return;
            case 3:
                for (int i = 0; i < n; i++) row[i] += (byte)(((i < bpp ? 0 : row[i - bpp]) + up[i]) >> 1);
                return;
            case 4:
                for (int i = 0; i < n; i++)
                {
                    int a = i < bpp ? 0 : row[i - bpp], u = up[i], c = i < bpp ? 0 : up[i - bpp];
                    int pa = Math.Abs(u - c), pb = Math.Abs(a - c), pc = Math.Abs(a + u - 2 * c);
                    row[i] += (byte)(pa <= pb && pa <= pc ? a : pb <= pc ? u : c);
                }
                return;
            default:
                throw Bad("a row's filter");
        }
    }
}
