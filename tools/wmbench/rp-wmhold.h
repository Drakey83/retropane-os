/*
 * Where a Windows CE program's parts lie in memory, worked out from the first
 * bytes of its own file. Nothing here reads memory at an address it was given:
 * `here` is only compared. (rp-wmrest took GetModuleHandle(NULL) for an
 * address and read there. It is a process handle: on the X51v that read once
 * gave rubbish, and most likely once a fault.) No Windows call, so
 * rp-wmhold-test.c runs the same lines on the PC.
 */
typedef struct {
    unsigned at, size;
} Part;

#define HEAD_BYTES 4096
#define MOST_PARTS 16

static unsigned get16(const unsigned char *b, unsigned at)
{
    return b[at] | (unsigned)b[at + 1] << 8;
}

static unsigned get32(const unsigned char *b, unsigned at)
{
    return get16(b, at) | get16(b, at + 2) << 16;
}

/* The parts to hold, from the `n` bytes read of the file; `here` is the
 * address of a function of the program, which must lie in a part that holds
 * code. How many parts, or 0 with the reason in *why. */
static int parts_of(const unsigned char *b, unsigned n, unsigned here, Part *part, const char **why)
{
    unsigned pe, count, list, base, k;
    int held = 0, found = 0;
    *why = "the file is too short";
    if (n > HEAD_BYTES || n < 64)
        return 0;
    *why = "the file isn't a program";
    pe = get32(b, 60);
    if (get16(b, 0) != 0x5A4D || pe > n || n - pe < 24 + 32 || get32(b, pe) != 0x4550)
        return 0;
    count = get16(b, pe + 6);
    list = pe + 24 + get16(b, pe + 20);
    base = get32(b, pe + 24 + 28);
    *why = "the file's list of parts isn't whole";
    if (!count || count > MOST_PARTS || list > n || (n - list) / 40 < count)
        return 0;
    for (k = 0; k < count; k++) {
        unsigned size = get32(b, list + 40 * k + 8), at = base + get32(b, list + 40 * k + 12);
        unsigned kind = get32(b, list + 40 * k + 36);
        if (!size || (kind & 0x02000000)) /* not kept in memory */
            continue;
        *why = "a part lies outside a program's memory";
        if (at < 0x10000 || at >= 0x02000000 || size > 0x02000000 - at)
            return 0;
        found |= (kind & 0x20000000) && here >= at && here - at < size;
        part[held].at = at;
        part[held++].size = size;
    }
    *why = "the program isn't where its file says";
    return found ? held : 0;
}
