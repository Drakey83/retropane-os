// The dock relay's answer trimmer (quality audit C103, 2026-12-02): a
// provider's JSON cut to what the image reads, byte for byte otherwise, so
// the device's one checked parser reads it as the provider's own answer and
// rp_weather::fcard can keep it on the card (under its 32 KiB).
//
// Tempest's better_forecast is ~95 KB, almost all of it 240 hourly entries;
// the image reads the first rp_weather::HOURS (24) and DAYS (10). The relay
// passes those constants, so it can never cut what the image reads, and
// nothing else is touched: strings stay as the provider wrote them (a
// parse-and-reserialize by ConvertTo-Json would rewrite ' as ', which
// the device's reader keeps raw). Loaded by Add-Type, Windows PowerShell
// 5.1: C# 5.
using System;
using System.IO;
using System.Text;

public static class RpTrim
{
    // `json` with each array named in `keys` (at any depth) cut to its first
    // `keep[i]` elements. Anything unexpected (unbalanced, too deep, cut
    // inside a string) gives back `json` whole: the device's parser is the
    // judge, and a whole answer is never worse than before.
    public static byte[] Arrays(byte[] json, string[] keys, int[] keep)
    {
        const int Deep = 64;
        var o = new MemoryStream(json.Length);
        var limit = new int[Deep];
        var seen = new int[Deep];
        int depth = 0, skip = -1, from = -1, to = -1;
        bool inString = false, escaped = false;
        string key = null;
        for (int i = 0; i < json.Length; i++)
        {
            byte c = json[i];
            bool emit = skip < 0;
            if (inString)
            {
                if (escaped) escaped = false;
                else if (c == (byte)'\\') escaped = true;
                else if (c == (byte)'"') { inString = false; to = i; }
            }
            else
            {
                switch (c)
                {
                    case (byte)'"':
                        inString = true; from = i + 1; to = -1;
                        break;
                    case (byte)':':
                        key = to >= from && from >= 0 ? Encoding.UTF8.GetString(json, from, to - from) : null;
                        break;
                    case (byte)'{':
                    case (byte)'[':
                        if (++depth >= Deep) return json;
                        limit[depth] = -1;
                        seen[depth] = 0;
                        if (c == (byte)'[' && skip < 0 && key != null)
                        {
                            int k = Array.IndexOf(keys, key);
                            if (k >= 0)
                            {
                                limit[depth] = keep[k];
                                if (keep[k] <= 0) skip = depth;
                            }
                        }
                        key = null;
                        break;
                    case (byte)'}':
                    case (byte)']':
                        if (skip == depth) { skip = -1; emit = true; }
                        if (--depth < 0) return json;
                        key = null;
                        break;
                    case (byte)',':
                        if (skip < 0 && limit[depth] >= 0 && ++seen[depth] == limit[depth])
                        {
                            skip = depth;
                            emit = false;
                        }
                        key = null;
                        break;
                }
            }
            if (emit) o.WriteByte(c);
        }
        return depth == 0 && !inString && skip < 0 ? o.ToArray() : json;
    }
}
