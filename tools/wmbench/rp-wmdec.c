/*
 * rp-wmdec: Dell's 2700G video decoder flat out (R1330,
 * docs/drivers/video.toml "decode"). His library gives its decoder to Windows
 * Media Player's engine alone (DirectShow couldn't render the film,
 * 2026-12-26), so this asks the library itself for its media object and hands
 * it clip-mute.wmv's pictures one by one (rp-wmdec.frm, make-frames.py).
 *
 * Twice through: each picture taken out into memory (some are looked at, and
 * number 300 is kept as rp-wmdec.yuv for the PC to check), then with none
 * taken out. His library refuses to begin when the 2700G's decoder can't be
 * had, so a run that decodes is the chip's.
 *
 * This program touches no register: what reaches the chip is Dell's own code,
 * as when the player shows a film. It writes its log and that one picture,
 * beside it. It has no window: rp-wmgroup runs it, or File Explorer. It ends
 * by itself, 40 s a pass at most.
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 * */
#define _WIN32_WCE 0x0501
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

#define LIMIT_MS 40000
#define SHOWN 300

static HANDLE logf_ = INVALID_HANDLE_VALUE;
static LARGE_INTEGER freq, t_zero;
static WCHAR here[MAX_PATH];

static void out(const char *fmt, ...)
{
    char line[300];
    va_list a;
    DWORD n;
    int k;
    va_start(a, fmt);
    k = _vsnprintf(line, sizeof line - 2, fmt, a);
    va_end(a);
    if (k < 0 || k > (int)sizeof line - 2)
        k = sizeof line - 2;
    line[k++] = '\r';
    line[k++] = '\n';
    WriteFile(logf_, line, k, &n, NULL);
    FlushFileBuffers(logf_);
}

static DWORD us(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (DWORD)((t.QuadPart - t_zero.QuadPart) * 1000000 / freq.QuadPart);
}

static HANDLE beside(const WCHAR *name, DWORD how, DWORD make)
{
    WCHAR p[MAX_PATH];
    _snwprintf(p, MAX_PATH, L"%s%s", here, name);
    p[MAX_PATH - 1] = 0;
    return CreateFileW(p, how, FILE_SHARE_READ, NULL, make, 0, NULL);
}

/* ---- the media object, as Microsoft's documents give it (mediaobj.h) ---- */

typedef struct Buf Buf;
typedef struct {
    HRESULT (*query)(Buf *, const GUID *, void **);
    ULONG (*add)(Buf *);
    ULONG (*release)(Buf *);
    HRESULT (*set_length)(Buf *, DWORD);
    HRESULT (*most)(Buf *, DWORD *);
    HRESULT (*get)(Buf *, BYTE **, DWORD *);
} BufCalls;
struct Buf {
    const BufCalls *calls;
    BYTE *at;
    DWORD len, most;
};

static HRESULT b_query(Buf *b, const GUID *id, void **to)
{
    (void)id;
    *to = b;
    return S_OK;
}
/* (never freed: the program's own) */
static ULONG b_count(Buf *b)
{
    (void)b;
    return 1;
}
static HRESULT b_set(Buf *b, DWORD n)
{
    if (n > b->most)
        return E_INVALIDARG;
    b->len = n;
    return S_OK;
}
static HRESULT b_most(Buf *b, DWORD *n)
{
    *n = b->most;
    return S_OK;
}
static HRESULT b_get(Buf *b, BYTE **at, DWORD *n)
{
    if (at)
        *at = b->at;
    if (n)
        *n = b->len;
    return S_OK;
}
static const BufCalls buf_calls = {b_query, b_count, b_count, b_set, b_most, b_get};

typedef struct {
    GUID major, sub;
    BOOL fixed, temporal;
    ULONG sample;
    GUID format;
    void *unk;
    ULONG size;
    BYTE *at;
} MediaType;

typedef struct {
    Buf *buf;
    DWORD status;
    LONGLONG when, length;
} Output;

typedef struct Dmo Dmo;
typedef HRESULT (*Any)(void);
typedef struct {
    Any query, add;
    ULONG (*release)(Dmo *);
    Any streams, in_info, out_info, in_type, out_type;
    HRESULT (*set_in)(Dmo *, DWORD, const MediaType *, DWORD);
    HRESULT (*set_out)(Dmo *, DWORD, const MediaType *, DWORD);
    Any in_now, out_now, in_size;
    HRESULT (*out_size)(Dmo *, DWORD, DWORD *, DWORD *);
    Any latency, set_latency, flush, gap, allocate, let_go, status;
    HRESULT (*put)(Dmo *, DWORD, Buf *, DWORD, LONGLONG, LONGLONG);
    HRESULT (*take)(Dmo *, DWORD, DWORD, Output *, DWORD *);
} DmoCalls;
struct Dmo {
    const DmoCalls *calls;
};

typedef struct {
    RECT from, to;
    DWORD rate, errors;
    LONGLONG each;
    BITMAPINFOHEADER bmi;
    BYTE head[8];
} VideoInfo;

/* The four letters, then the tail every such name has. */
#define OF(d) {d, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71}}
static const GUID VIDEO = OF(0x73646976);
static const GUID VIDEO_INFO = {0x05589F80, 0xC356, 0x11CE, {0xBF, 0x01, 0x00, 0xAA, 0x00, 0x55, 0x59, 0x5A}};
#define YV12 0x32315659

typedef struct {
    char magic[4];
    DWORD w, h, codec, n, head_len;
    BYTE head[8];
} Film;

static Film *film;
static DWORD film_len;

static void describe(MediaType *t, VideoInfo *v, DWORD fourcc, int bits, int head)
{
    static const GUID like = OF(0);
    memset(t, 0, sizeof *t);
    memset(v, 0, sizeof *v);
    t->major = VIDEO;
    t->sub = like;
    t->sub.Data1 = fourcc;
    t->fixed = !head;
    t->temporal = head != 0;
    t->format = VIDEO_INFO;
    t->at = (BYTE *)v;
    SetRect(&v->from, 0, 0, film->w, film->h);
    v->to = v->from;
    v->each = 10000000 / 30;
    v->bmi.biSize = sizeof v->bmi;
    v->bmi.biWidth = film->w;
    v->bmi.biHeight = film->h;
    v->bmi.biPlanes = 1;
    v->bmi.biBitCount = bits;
    v->bmi.biCompression = fourcc;
    v->bmi.biSizeImage = head ? 0 : film->w * film->h * bits / 8;
    t->sample = v->bmi.biSizeImage;
    t->size = (BYTE *)v->head - (BYTE *)v + head;
    if (head) {
        /* (the header after the picture's own, counted in it: the library
         * takes its length from there) */
        v->bmi.biSize += head;
        memcpy(v->head, film->head, head);
    }
}

typedef HRESULT (*Create)(Dmo **);

/* One time through the film. */
static void pass(Create create, int keep)
{
    static VideoInfo vin, vout;
    static MediaType tin, tout;
    Dmo *d = NULL;
    DWORD size = 0, align = 0, k, n = 0, bad = 0, moved = 0, sum = 0, spent = 0, worst = 0;
    BYTE *at = (BYTE *)(film + 1);
    Buf in = {&buf_calls, NULL, 0, 0}, pic = {&buf_calls, NULL, 0, 0};
    HRESULT r = create(&d);
    DWORD t0;
    if (FAILED(r) || !d) {
        out("# decoder: his library made none: %08lx", r);
        return;
    }
    describe(&tin, &vin, film->codec, 24, film->head_len);
    describe(&tout, &vout, YV12, 12, 0);
    r = d->calls->set_in(d, 0, &tin, 0);
    out("INFO decoder: the film's kind taken: %08lx", r);
    if (SUCCEEDED(r)) {
        r = d->calls->set_out(d, 0, &tout, 0);
        out("INFO decoder: YV12 pictures: %08lx (80040204: the chip's decoder not to be had)", r);
    }
    if (FAILED(r)) {
        out("# decoder: not begun: no figure");
        d->calls->release(d);
        return;
    }
    r = d->calls->out_size(d, 0, &size, &align);
    out("INFO decoder: %lu bytes a picture (%08lx)", size, r);
    pic.most = (size > film->w * film->h * 3 / 2 ? size : film->w * film->h * 3 / 2) + 4096;
    pic.at = (BYTE *)VirtualAlloc(NULL, pic.most, MEM_COMMIT, PAGE_READWRITE);
    if (!pic.at) {
        out("# decoder: no memory for a picture");
        d->calls->release(d);
        return;
    }
    t0 = GetTickCount();
    for (k = 0; k < film->n && GetTickCount() - t0 < LIMIT_MS; k++) {
        DWORD len = ((DWORD *)at)[0], alone = ((DWORD *)at)[1], a, s = 0, j, got = 0;
        Output o;
        at += 8;
        if (len < 4 || at + ((len + 3) & ~3u) > (BYTE *)film + film_len)
            break;
        in.at = at;
        in.len = in.most = len;
        at += (len + 3) & ~3u;
        memset(&o, 0, sizeof o);
        o.buf = keep ? &pic : NULL;
        pic.len = 0;
        a = us();
        r = d->calls->put(d, 0, &in, 2 | 4 | (alone ? 1 : 0), (LONGLONG)k * 10000000 / 30, 10000000 / 30);
        if (SUCCEEDED(r))
            r = d->calls->take(d, 0, 1, &o, &got);
        a = us() - a;
        spent += a;
        worst = a > worst ? a : worst;
        n++;
        if (FAILED(r)) {
            if (!bad++)
                out("# decoder: picture %lu refused: %08lx", k, r);
            if (bad > 20)
                break;
            continue;
        }
        if (keep) {
            for (j = 0; j < film->w * film->h; j += 997)
                s = s * 31 + pic.at[j];
            moved += s != sum;
            sum = s;
            if (k == SHOWN) {
                HANDLE f = beside(L"rp-wmdec.yuv", GENERIC_WRITE, CREATE_ALWAYS);
                DWORD w = 0;
                if (f != INVALID_HANDLE_VALUE) {
                    WriteFile(f, pic.at, film->w * film->h * 3 / 2, &w, NULL);
                    CloseHandle(f);
                }
                out("INFO decoder: picture %d kept, %lu bytes, its length given as %lu", SHOWN, w, pic.len);
            }
        }
    }
    if (n > 100 && !bad && (!keep || moved > n / 2))
        out("BENCH %s %lu pictures/s: %lu pictures, %lu us each, the longest %lu us%s",
            keep ? "decode_taken_out" : "decode", (DWORD)((ULONGLONG)n * 1000000 / spent), n, spent / n, worst,
            n < film->n ? " (stopped at 40 s)" : "");
    else
        out("# decoder: %lu pictures, %lu refused, %lu unlike the one before: no figure", n, bad, moved);
    d->calls->release(d);
    VirtualFree(pic.at, 0, MEM_RELEASE);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int how)
{
    HMODULE lib;
    Create create;
    HANDLE f;
    WCHAR *slash;
    (void)inst; (void)prev; (void)cmd; (void)how;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t_zero);
    GetModuleFileNameW(NULL, here, MAX_PATH);
    slash = wcsrchr(here, L'\\');
    if (slash)
        slash[1] = 0;
    logf_ = beside(L"rp-wm-decoder.txt", GENERIC_WRITE, OPEN_ALWAYS);
    if (logf_ == INVALID_HANDLE_VALUE)
        return 1;
    SetFilePointer(logf_, 0, NULL, FILE_END);
    out("# rp-wmdec: Dell's decoder fed by hand");
    f = beside(L"rp-wmdec.frm", GENERIC_READ, OPEN_EXISTING);
    film_len = f == INVALID_HANDLE_VALUE ? 0 : GetFileSize(f, NULL);
    if (film_len > sizeof *film && film_len < 8 * 1024 * 1024) {
        DWORD n = 0;
        film = (Film *)VirtualAlloc(NULL, film_len, MEM_COMMIT, PAGE_READWRITE);
        if (film && (!ReadFile(f, film, film_len, &n, NULL) || n != film_len))
            film = NULL;
    }
    if (f != INVALID_HANDLE_VALUE)
        CloseHandle(f);
    if (!film || memcmp(film->magic, "RPFR", 4) || film->w != 320 || film->h != 240 || film->head_len > 8) {
        out("# decoder: rp-wmdec.frm isn't beside it, or isn't whole");
        return 1;
    }
    out("INFO decoder: %lu pictures of %lu x %lu in memory", film->n, film->w, film->h);
    lib = LoadLibraryW(L"wmv9decoder2700G.dll");
    create = lib ? (Create)(void *)GetProcAddressW(lib, (LPCWSTR)101) : NULL;
    if (!create) {
        out("# decoder: his library %s (%lu)", lib ? "has no such call" : "didn't load", GetLastError());
        return 1;
    }
    out("INFO decoder: his library is in; each picture taken out");
    pass(create, 1);
    out("INFO decoder: again, none taken out");
    pass(create, 0);
    out("INFO decoder: done");
    CloseHandle(logf_);
    return 0;
}
