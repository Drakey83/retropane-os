/*
 * rp-wmdrivers: Dell's sound, touch and button drivers, timed under Windows
 * Mobile, for the driver records (docs/drivers/, rule 0's proof; R1151).
 * What rp-wmbench already times (thread switches, sleeps, card files, 2D
 * fills) is not timed again here.
 *
 * Every time starts at the hardware, never at a message: a time-critical
 * thread looks at the line or the register once a millisecond (sleeping in
 * between, so no driver is starved), so each figure is right to 1 ms.
 *
 * Alone, about a minute and a half, sound at 5%: first_sound asking for a
 *   sound, the driver idle 15 s before, until the first sample that isn't
 *   silence is under the I2S DMA channel's source address (3 times, the median)
 *   next_sound the same 50 ms after the last one ended (5 times) sound_gaps 20
 *   s of 44.1 kHz stereo beside a busy program: silences inside it, the
 *   controller's underrun flag, how late it ended sound_cpu what an
 *   idle-priority counter loses while that stream plays video_cpu what the same
 *   counter loses while clip.wmv plays in Windows Media Player (left out with
 *   no clip there) With the user, about a minute: touch_delay the pen line
 *   (GPIO94) falling to WM_LBUTTONDOWN, ten crosses held a moment each
 *   touch_miss how far from each cross the held stylus read touch_wander the
 *   pen held still 5 s, three times: how far the last position a program was
 *   given is from its median, read every 10 ms (Windows Mobile sends nothing
 *   while the pen stays put, so steps between reports measure nothing)
 *   touch_rate reports a second in a 3 s drag button_delay KPAS showing a key
 *   to WM_KEYDOWN, the D-pad's centre button_misses 40 quick presses, the
 *   controller's matched one by one with the program's: lost and doubled ones
 *
 * It only reads registers (mapped read-only, uncached), never one whose
 * read changes anything (KPC, SADR) and never one of a unit whose clock is
 * off. No code or data from Windows Mobile (docs/CLEANROOM.md). The log,
 * rp-wm-drivers.txt, lands beside the program, in its own folder.
 *
 * "alone" on the command line runs the first part only. Copied as
 * rp-wmredo.exe it runs touch and buttons only (its log rp-wm-redo.txt), then
 * waits on the USB cable's own network for tools/wmbench/usb-link.ps1: the PC
 * calls the Axim, so ActiveSync isn't needed and the PC's firewall not
 * touched. It listens on that cable's address alone (169.254.2.1), for 4
 * minutes, and writes and deletes one file of its own, usb.tmp beside it.
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 * */

#define _WIN32_WCE 0x0501
#include <winsock2.h>
#include <windows.h>
#include <mmsystem.h>
#include <shellapi.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>

BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);

static HANDLE logf_ = INVALID_HANDLE_VALUE;
static LARGE_INTEGER freq, t_zero;
static HWND win;
static int scr_w, scr_h;

static void out(const char *fmt, ...)
{
    char line[256];
    int n;
    DWORD wrote;
    va_list ap;
    va_start(ap, fmt);
    n = _vsnprintf(line, sizeof line - 3, fmt, ap);
    va_end(ap);
    if (n < 0 || n > (int)sizeof line - 3)
        n = sizeof line - 3;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(logf_, line, n, &wrote, NULL);
    FlushFileBuffers(logf_);
}

/* Microseconds since the program started. */
static DWORD us(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (DWORD)((t.QuadPart - t_zero.QuadPart) * 1000000 / freq.QuadPart);
}

/* ---- Registers, read-only -------------------------------------------- */

static volatile unsigned long *map_phys(DWORD phys, DWORD size)
{
    void *v = VirtualAlloc(NULL, size, MEM_RESERVE, PAGE_NOACCESS);
    if (!v)
        return NULL;
    if (!VirtualCopy(v, (void *)(phys >> 8), size, PAGE_READONLY | PAGE_NOCACHE | PAGE_PHYSICAL)) {
        VirtualFree(v, 0, MEM_RELEASE);
        return NULL;
    }
    return (volatile unsigned long *)v;
}

static volatile unsigned long *gpio; /* 0x40E00000 */
static volatile unsigned long *clk;  /* 0x41300000 */
static volatile unsigned long *i2s;  /* 0x40400000 */
static volatile unsigned long *dma;  /* 0x40000000 */
static volatile unsigned long *kpad; /* 0x41500000 */

#define CKEN_I2S (1ul << 8)
#define CKEN_KEYPAD (1ul << 19)
#define HAVE(bit) (clk[1] & (bit))

static int pen_down(void)
{
    return !((gpio[0x008 / 4] >> (94 - 64)) & 1);
}

static int keys_down(void)
{
    return HAVE(CKEN_KEYPAD) ? (int)((kpad[0x20 / 4] >> 26) & 31) : 0;
}

/* The pages the sound DMA reads, mapped as they are met. */
#define PAGES 32
static struct {
    DWORD phys;
    volatile unsigned long *at;
} page[PAGES];
static int pages, pages_failed;

static volatile unsigned long *word_at(DWORD phys)
{
    DWORD base = phys & ~0xFFFul;
    int i;
    for (i = 0; i < pages; i++)
        if (page[i].phys == base)
            return page[i].at + (phys & 0xFFC) / 4;
    if (pages == PAGES)
        return NULL;
    page[pages].at = map_phys(base, 0x1000);
    if (!page[pages].at) {
        pages_failed++;
        return NULL;
    }
    page[pages].phys = base;
    pages++;
    return page[pages - 1].at + (phys & 0xFFC) / 4;
}

/* What the I2S sends next: 1 sound, 0 silence, -1 not sending. */
static int sending(void)
{
    unsigned long map, ch, src;
    volatile unsigned long *w;
    if (!HAVE(CKEN_I2S) || !(i2s[0] & 1))
        return -1;
    map = dma[0x10C / 4]; /* DRCMR3: I2S transmit's channel */
    ch = map & 31;
    if (!(map & 0x80) || !(dma[ch] >> 31))
        return -1;
    src = dma[(0x204 + ch * 16) / 4]; /* DSADR */
    w = word_at(src);
    return w ? *w != 0 : -1;
}

/* ---- The watcher ------------------------------------------------------ */

#define EDGES 256
static volatile int watch_run = 1, watch_sound;
static volatile DWORD sound_at;          /* first sample that isn't silence */
static volatile LONG gaps, underruns;
static volatile DWORD pen_at[EDGES], key_at[EDGES];
static volatile BYTE key_code[EDGES]; /* KPAS bits 7-0: the key's row and column */
static volatile LONG pens, keys;

static DWORD WINAPI watcher(LPVOID arg)
{
    int pen = 0, key = 0, last = -1, flag = 0;
    (void)arg;
    while (watch_run) {
        if (watch_sound) {
            int s = sending();
            if (s == 1 && !sound_at)
                sound_at = us();
            /* A gap: sound, then silence or nothing, then sound again. */
            if (s == 1 && last == 0 && flag)
                gaps++;
            if (s == 1)
                flag = 1;
            last = s == 1;
            if (HAVE(CKEN_I2S) && (i2s[0x0C / 4] & (1ul << 5)))
                underruns++;
        } else {
            int p = pen_down(), k = keys_down() > 0;
            last = -1;
            flag = 0;
            if (p && !pen && pens < EDGES)
                pen_at[pens] = us(), pens++;
            if (k && !key && keys < EDGES) {
                key_at[keys] = us();
                key_code[keys] = (BYTE)kpad[0x20 / 4];
                keys++;
            }
            pen = p;
            key = k;
        }
        Sleep(1);
    }
    return 0;
}

/* Keeps Windows Mobile from switching the Axim off by itself: part 1 is 2.5
 * minutes untouched, and the PC's USB test follows part 2. As rp-wmbench: a
 * sleeping thread, a call every 5 s. */
static volatile int awake_run = 1;

static DWORD WINAPI keep_awake(LPVOID arg)
{
    (void)arg;
    while (awake_run) {
        SystemIdleTimerReset();
        Sleep(5000);
    }
    return 0;
}

/* ---- Sound ------------------------------------------------------------ */

#define RATE 44100
#define NOTE_MS 200
#define LONG_S 20
/* 5% (the standing rule for every test on the device). */
#define VOLUME 0x0CCC0CCCul

static short note[RATE * NOTE_MS / 1000 * 2];
static DWORD wander;
static short *stream_pcm; /* one second, played LONG_S times */

/* A 441 Hz square wave: never zero, so a zero under the DMA is silence. */
static void square(short *p, int frames)
{
    int k;
    for (k = 0; k < frames; k++)
        p[2 * k] = p[2 * k + 1] = (short)(((k / 50) & 1) ? 16000 : -16000);
}

static int cmp(const void *a, const void *b)
{
    DWORD x = *(const DWORD *)a, y = *(const DWORD *)b;
    return x < y ? -1 : x > y;
}

static HWAVEOUT open_wave(void)
{
    WAVEFORMATEX f;
    HWAVEOUT w = NULL;
    memset(&f, 0, sizeof f);
    f.wFormatTag = WAVE_FORMAT_PCM;
    f.nChannels = 2;
    f.nSamplesPerSec = RATE;
    f.wBitsPerSample = 16;
    f.nBlockAlign = 4;
    f.nAvgBytesPerSec = RATE * 4;
    if (waveOutOpen(&w, WAVE_MAPPER, &f, 0, 0, CALLBACK_NULL) != MMSYSERR_NOERROR)
        return NULL;
    waveOutSetVolume(w, VOLUME);
    return w;
}

/* One note, opened, played and closed: us from asking to the first sample. */
static DWORD one_note(void)
{
    WAVEHDR h;
    HWAVEOUT w;
    DWORD asked, until;
    sound_at = 0;
    watch_sound = 1;
    Sleep(5);
    asked = us();
    w = open_wave();
    if (!w) {
        watch_sound = 0;
        return 0;
    }
    memset(&h, 0, sizeof h);
    h.lpData = (LPSTR)note;
    h.dwBufferLength = sizeof note;
    waveOutPrepareHeader(w, &h, sizeof h);
    waveOutWrite(w, &h, sizeof h);
    until = GetTickCount() + 4000;
    while (!(h.dwFlags & WHDR_DONE) && (LONG)(GetTickCount() - until) < 0)
        Sleep(1);
    waveOutReset(w);
    waveOutUnprepareHeader(w, &h, sizeof h);
    waveOutClose(w);
    watch_sound = 0;
    return sound_at ? sound_at - asked : 0;
}

static void starts(const char *name, int n, DWORD quiet_ms)
{
    DWORD t[8];
    int i;
    for (i = 0; i < n; i++) {
        Sleep(quiet_ms);
        t[i] = one_note();
        out("INFO %s_%d %lu us", name, i + 1, t[i]);
        if (!t[i]) {
            out("# %s: no sample seen (pages %d, %d not mapped)", name, pages, pages_failed);
            return;
        }
    }
    qsort(t, n, sizeof t[0], cmp);
    out("BENCH %s %lu us", name, t[n / 2]);
}

static volatile int spin_run;
static volatile DWORD spins;

static DWORD WINAPI spinner(LPVOID arg)
{
    DWORD n = 0;
    (void)arg;
    while (spin_run) {
        volatile int k;
        for (k = 0; k < 1000; k++)
            ;
        spins = ++n;
    }
    return 0;
}

static HANDLE spin(int priority)
{
    HANDLE t;
    spin_run = 1;
    spins = 0;
    t = CreateThread(NULL, 0, spinner, NULL, CREATE_SUSPENDED, NULL);
    if (t) {
        SetThreadPriority(t, priority);
        ResumeThread(t);
    }
    return t;
}

static DWORD spin_end(HANDLE t)
{
    spin_run = 0;
    if (t) {
        WaitForSingleObject(t, 5000);
        CloseHandle(t);
    }
    return spins;
}

/* Plays the second `s` times over from four headers; how late it ended. */
static LONG long_stream(int s)
{
    WAVEHDR h[4];
    HWAVEOUT w = open_wave();
    int i, sent = 0, busy;
    DWORD start;
    if (!w)
        return -1;
    memset(h, 0, sizeof h);
    for (i = 0; i < 4; i++) {
        h[i].lpData = (LPSTR)stream_pcm;
        h[i].dwBufferLength = RATE * 4;
        waveOutPrepareHeader(w, &h[i], sizeof h[i]);
        h[i].dwFlags |= WHDR_DONE;
    }
    start = GetTickCount();
    do {
        busy = 0;
        for (i = 0; i < 4; i++) {
            if (!(h[i].dwFlags & WHDR_DONE)) {
                busy = 1;
            } else if (sent < s) {
                h[i].dwFlags &= ~WHDR_DONE;
                waveOutWrite(w, &h[i], sizeof h[i]);
                sent++;
                busy = 1;
            }
        }
        Sleep(20);
    } while (busy && GetTickCount() - start < (DWORD)(s + 10) * 1000);
    start = GetTickCount() - start;
    waveOutReset(w);
    for (i = 0; i < 4; i++)
        waveOutUnprepareHeader(w, &h[i], sizeof h[i]);
    waveOutClose(w);
    return (LONG)start - s * 1000;
}

static void sound(void)
{
    HANDLE t;
    DWORD quiet, loud;
    LONG late;
    square(note, sizeof note / 4);
    starts("first_sound", 3, 15000);
    starts("next_sound", 5, 50);
    stream_pcm = (short *)malloc(RATE * 4);
    if (!stream_pcm) {
        out("# no memory for the stream");
        return;
    }
    square(stream_pcm, RATE);

    /* Gaps: a busy program at an application's own priority beside it. */
    gaps = underruns = 0;
    t = spin(THREAD_PRIORITY_NORMAL);
    sound_at = 0;
    watch_sound = 1;
    late = long_stream(LONG_S);
    watch_sound = 0;
    spin_end(t);
    out("BENCH sound_gaps %ld in %d s", gaps, LONG_S);
    out("INFO sound_underrun_flag %ld ms, ended %ld ms after its length", underruns, late);

    /* The processor it takes: the watcher sleeps through both halves the
     * same way, so it cancels out. */
    Sleep(1000);
    t = spin(THREAD_PRIORITY_IDLE);
    Sleep(10000);
    quiet = spin_end(t);
    t = spin(THREAD_PRIORITY_IDLE);
    {
        DWORD from;
        HWAVEOUT w = open_wave();
        WAVEHDR h[2];
        int i;
        memset(h, 0, sizeof h);
        for (i = 0; w && i < 2; i++) {
            h[i].lpData = (LPSTR)stream_pcm;
            h[i].dwBufferLength = RATE * 4;
            h[i].dwFlags = 0;
            waveOutPrepareHeader(w, &h[i], sizeof h[i]);
            h[i].dwFlags |= WHDR_BEGINLOOP | WHDR_ENDLOOP;
            h[i].dwLoops = 12;
        }
        if (w)
            waveOutWrite(w, &h[0], sizeof h[0]);
        Sleep(1000); /* past the start */
        from = spins;
        Sleep(10000);
        loud = spins - from;
        spin_end(t);
        if (w) {
            waveOutReset(w);
            for (i = 0; i < 2; i++)
                waveOutUnprepareHeader(w, &h[i], sizeof h[i]);
            waveOutClose(w);
        }
        if (w && quiet)
            out("BENCH sound_cpu %ld.%ld %%", (long)(((LONGLONG)quiet - loud) * 100 / quiet),
                (long)(labs((long)(((LONGLONG)quiet - loud) * 1000 / quiet)) % 10));
        out("INFO sound_cpu_counts quiet %lu playing %lu", quiet, loud);
    }
    free(stream_pcm);
}

/* ---- The window ------------------------------------------------------- */

#define REPORTS 4096
static struct {
    DWORD t;
    short x, y;
} rep[REPORTS];
static volatile short last_x, last_y; /* the last position given to us */
static volatile int reps, presses, lifted, key_presses;
static DWORD press_t[EDGES], keydown_t[EDGES];
/* The key a press is counted by (the first to come), and how many key
 * messages came as any other: on 2026-12-25 two came for every press of the
 * D-pad's centre, and both were counted. */
static volatile int one_key, other_keys, other_key;
/* The presses asked for, shown as they come ("7 of 20"); 0: not shown. */
static volatile int count_to;
static WCHAR text[600], title[64], tally[32];
static HFONT big, plain;
static int choice; /* "AGAIN" and "GO ON" shown along the bottom */
static int cross_x = -1, cross_y;

/* The count under the words, its own strip repainted alone. */
static void show_count(int n, int of)
{
    RECT r = {0, scr_h * 7 / 10, scr_w, scr_h * 8 / 10};
    if (of)
        wsprintfW(tally, L"%d of %d", n, of);
    else
        wsprintfW(tally, L"%d", n);
    InvalidateRect(win, &r, FALSE);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    DWORD now = us();
    switch (m) {
    case WM_LBUTTONDOWN:
        if (presses < EDGES) {
            press_t[presses] = now;
            presses++;
        }
        SetCapture(h);
        /* fall through: a press is a report too */
    case WM_MOUSEMOVE:
        last_x = (short)LOWORD(l), last_y = (short)HIWORD(l);
        if (reps < REPORTS) {
            rep[reps].t = now;
            rep[reps].x = (short)LOWORD(l);
            rep[reps].y = (short)HIWORD(l);
            reps++;
        }
        return 0;
    case WM_LBUTTONUP:
        ReleaseCapture();
        lifted++;
        return 0;
    case WM_KEYDOWN:
        /* bit 30: the key was down already (a repeat) */
        if (l & (1 << 30))
            return 0;
        if (!one_key)
            one_key = (int)w;
        if ((int)w != one_key)
            other_keys++, other_key = (int)w;
        else if (key_presses < EDGES) {
            keydown_t[key_presses++] = now;
            if (count_to)
                show_count(keys, count_to);
        }
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT ps;
        RECT r = {0, 0, scr_w, scr_h};
        HDC dc = BeginPaint(h, &ps);
        FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
        r.left = scr_w / 20;
        r.right = scr_w - r.left;
        r.top = scr_h * 14 / 100;
        if (title[0]) {
            RECT m = r;
            SelectObject(dc, big);
            DrawTextW(dc, title, -1, &m, DT_WORDBREAK | DT_CENTER | DT_CALCRECT);
            DrawTextW(dc, title, -1, &r, DT_WORDBREAK | DT_CENTER);
            r.top = m.bottom + scr_h / 40;
        }
        SelectObject(dc, plain);
        DrawTextW(dc, text, -1, &r, DT_WORDBREAK | DT_CENTER);
        SelectObject(dc, big);
        r.top = scr_h * 7 / 10;
        DrawTextW(dc, tally, -1, &r, DT_CENTER);
        if (choice) {
            RECT a = {scr_w / 20, scr_h * 8 / 10, scr_w * 19 / 40, scr_h * 95 / 100};
            RECT g = {scr_w * 21 / 40, a.top, scr_w * 19 / 20, a.bottom};
            Rectangle(dc, a.left, a.top, a.right, a.bottom);
            Rectangle(dc, g.left, g.top, g.right, g.bottom);
            DrawTextW(dc, L"AGAIN", -1, &a, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            DrawTextW(dc, L"GO ON", -1, &g, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        SelectObject(dc, GetStockObject(SYSTEM_FONT));
        if (cross_x >= 0) {
            MoveToEx(dc, cross_x - 16, cross_y, NULL);
            LineTo(dc, cross_x + 17, cross_y);
            MoveToEx(dc, cross_x, cross_y - 16, NULL);
            LineTo(dc, cross_x, cross_y + 17);
        }
        EndPaint(h, &ps);
        return 0;
    }
    }
    return DefWindowProcW(h, m, w, l);
}

static void show(const WCHAR *head, const WCHAR *s)
{
    wcsncpy(title, head, 63);
    title[63] = 0;
    wcsncpy(text, s, 599);
    text[599] = 0;
    InvalidateRect(win, NULL, FALSE);
    UpdateWindow(win);
}

static void say(const WCHAR *s)
{
    show(L"", s);
}

static int pump(volatile int *n, int want, DWORD ms)
{
    MSG m;
    DWORD start = GetTickCount(), gone;
    while ((!n || *n < want) && (gone = GetTickCount() - start) < ms) {
        MsgWaitForMultipleObjects(0, NULL, FALSE, ms - gone, QS_ALLINPUT);
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    return n && *n >= want;
}

/* The last edge before `t`: us from it, or 0 (none within half a second). */
static DWORD since(volatile DWORD *edge, LONG n, DWORD t)
{
    LONG i;
    for (i = n - 1; i >= 0; i--)
        if ((LONG)(t - edge[i]) >= 0)
            return t - edge[i] < 500000 ? t - edge[i] : 0;
    return 0;
}

static DWORD root(DWORD v)
{
    DWORD r = 0;
    while ((r + 1) * (r + 1) <= v)
        r++;
    return r;
}

static void spread(const char *name, DWORD *d, int n, const char *unit)
{
    if (!n) {
        out("# %s: nothing measured", name);
        return;
    }
    qsort(d, n, sizeof d[0], cmp);
    out("BENCH %s %lu %s", name, d[n / 2], unit);
    out("INFO %s_range least %lu p90 %lu most %lu of %d", name, d[0], d[(n - 1) * 9 / 10], d[n - 1], n);
}

/* Where the reports from `from` on settled, across or down: their median. */
static DWORD held(int from, int down)
{
    static DWORD v[64];
    int n = 0;
    while (from < reps && n < 64) {
        v[n++] = (DWORD)(down ? rep[from].y : rep[from].x);
        from++;
    }
    qsort(v, n, sizeof v[0], cmp);
    return n ? v[n / 2] : 0;
}

/* RetroPane's own align crosses (shell/core/src/align.rs, TARGETS), as
 * shares of a 480 x 640 screen: the same places for both. */
static const short at[5][2] = {{48, 64}, {432, 64}, {48, 576}, {432, 576}, {240, 320}};
#define ROUNDS 10

/* The pen held still on the cross for HOLD_MS after its landing: how far the
 * last position given strays from its median, one look every 10 ms. Whether
 * it was held to the end (a lift asks again). */
#define HOLDS 3
#define HOLD_MS 5000
static int hold(int k)
{
    static DWORD xs[HOLD_MS / 10], ys[HOLD_MS / 10], d[HOLD_MS / 10];
    static short px[HOLD_MS / 10], py[HOLD_MS / 10];
    char name[24];
    int i, n = 0, up, secs = HOLD_MS / 1000;
    DWORD t;
    cross_x = at[k][0] * scr_w / 480;
    cross_y = at[k][1] * scr_h / 640;
    show(L"HOLD STILL", L"Press the middle of the cross.");
    wsprintfW(tally, L"%d of %d", k + 1, HOLDS);
    if (!pump(&presses, presses + 1, 20000))
        return 0;
    up = lifted;
    pump(NULL, 0, 300); /* past the landing */
    reps = 0;
    show_count(secs, 0);
    t = GetTickCount();
    while (n < HOLD_MS / 10 && GetTickCount() - t < HOLD_MS && lifted == up) {
        pump(NULL, 0, 10);
        px[n] = last_x, py[n] = last_y;
        xs[n] = (DWORD)last_x, ys[n] = (DWORD)last_y;
        n++;
        /* The seconds left. Only where the last position stands counts
         * here, so a repaint once a second takes nothing from it. */
        if (secs != HOLD_MS / 1000 - (int)((GetTickCount() - t) / 1000) && secs > 1)
            show_count(--secs, 0);
    }
    up = lifted != up;
    cross_x = -1;
    tally[0] = 0;
    show(up ? L"IT LIFTED" : L"LIFT", up ? L"That one is asked again." : L"");
    pump(NULL, 0, 1500);
    if (up || n < 100) {
        out("# touch: hold %d ended early after %d looks", k + 1, n);
        return 0;
    }
    qsort(xs, n, sizeof xs[0], cmp);
    qsort(ys, n, sizeof ys[0], cmp);
    for (i = 0; i < n; i++) {
        int dx = px[i] - (int)xs[n / 2], dy = py[i] - (int)ys[n / 2];
        d[i] = root((DWORD)(dx * dx + dy * dy));
    }
    sprintf(name, "touch_wander_%d", k + 1);
    qsort(d, n, sizeof d[0], cmp);
    out("INFO %s p90 %lu px, most %lu, of %d looks, %d reports, median at %lu,%lu", name,
        d[(n - 1) * 9 / 10], d[n - 1], n, reps, xs[n / 2], ys[n / 2]);
    if (d[(n - 1) * 9 / 10] > wander)
        wander = d[(n - 1) * 9 / 10];
    if (k == HOLDS - 1)
        out("BENCH touch_wander %lu px", wander);
    return 1;
}

/* Reports a second over 3 s of a drag. NULL when it is a figure; else why
 * not: it lifted, stood still (Windows Mobile sends nothing then) or hardly
 * moved. */
static const WCHAR *drag(void)
{
    int up, n, i, l = scr_w, r = 0;
    DWORD t, ms, still = 0;
    presses = lifted = 0;
    show(L"DRAW CIRCLES", L"Big ones, without stopping or lifting, until this screen changes.");
    if (!pump(&presses, 1, 20000))
        return L"The screen wasn't touched.";
    pump(NULL, 0, 300);
    up = lifted;
    reps = 0;
    t = us();
    pump(NULL, 0, 3000);
    ms = (us() - t) / 1000;
    n = reps;
    up = lifted != up;
    show(L"LIFT", L"");
    pump(NULL, 0, 1000);
    for (i = 0; i < n; i++) {
        DWORD gap = rep[i].t - (i ? rep[i - 1].t : t);
        if (gap > still)
            still = gap;
        if (rep[i].x < l)
            l = rep[i].x;
        if (rep[i].x > r)
            r = rep[i].x;
    }
    out("INFO touch_rate_counts %d in %lu ms, longest wait %lu us, %d px wide, lifted %d", n, ms, still,
        r - l, up);
    if (up)
        return L"The stylus lifted.";
    if (r - l < scr_w / 5)
        return L"The circles were very small.";
    if (still > 100000)
        return L"The stylus stopped on the way.";
    out("BENCH touch_rate %lu per second", (DWORD)n * 1000 / ms);
    return NULL;
}

static const WCHAR *crosses(void)
{
    DWORD delay[EDGES], miss[EDGES];
    int i, n = 0, m = 0, far_off = 0;
    reps = presses = lifted = 0;
    pens = 0;
    for (i = 0; i < ROUNDS; i++) {
        int want = lifted + 1, from = reps;
        cross_x = at[i % 5][0] * scr_w / 480;
        cross_y = at[i % 5][1] * scr_h / 640;
        wsprintfW(tally, L"%d of %d", i, ROUNDS);
        show(L"", L"Press the middle of the cross, hold a moment, lift.");
        if (!pump(&lifted, want, 20000)) {
            out("# touch: cross %d not tapped", i + 1);
            break;
        }
        if (presses) {
            POINT p;
            DWORD d = since(pen_at, pens, press_t[presses - 1]);
            int dx, dy;
            p.x = (LONG)held(from, 0);
            p.y = (LONG)held(from, 1);
            dx = p.x - cross_x;
            dy = p.y - cross_y;
            if (d)
                delay[n++] = d;
            miss[m] = root((DWORD)(dx * dx + dy * dy));
            far_off += miss[m++] > (DWORD)scr_w / 5; /* not a try at the cross */
            out("INFO cross_%d at %d,%d held %ld,%ld after %lu us", i + 1, cross_x, cross_y, p.x,
                p.y, d);
        }
        pump(NULL, 0, 200);
    }
    cross_x = -1;
    tally[0] = 0;
    if (i < ROUNDS)
        return L"Not every cross was pressed.";
    if (far_off || presses != ROUNDS)
        return L"Some presses were away from the cross.";
    spread("touch_delay", delay, n, "us");
    spread("touch_miss", miss, m, "px");
    return NULL;
}

static const WCHAR *holds(void)
{
    int i, n = 0;
    presses = lifted = 0;
    wander = 0;
    for (i = 0; i < 6 && n < HOLDS; i++)
        n += hold(n);
    tally[0] = 0;
    return n < HOLDS ? L"The stylus lifted too early." : NULL;
}

/* What an idle-priority counter loses while Windows Media Player plays
 * clip.wmv from beside this program (tools/wmbench/make-clip.ps1), 20 s of
 * it from 6 s in; our window out of the way, the player closed after. */
static void video(const WCHAR *folder)
{
    static WCHAR clip[MAX_PATH];
    SHELLEXECUTEINFOW x;
    DWORD quiet, playing;
    HANDLE t;
    wsprintfW(clip, L"%s\\clip.wmv", folder);
    if (GetFileAttributesW(clip) == 0xFFFFFFFF) {
        out("# video: no clip.wmv beside the program, left out");
        return;
    }
    ShowWindow(win, SW_HIDE);
    Sleep(1500);
    t = spin(THREAD_PRIORITY_IDLE);
    Sleep(10000);
    quiet = spin_end(t);
    memset(&x, 0, sizeof x);
    x.cbSize = sizeof x;
    x.fMask = SEE_MASK_NOCLOSEPROCESS;
    x.lpFile = clip;
    x.nShow = SW_SHOW;
    if (!ShellExecuteEx(&x) || !x.hProcess) {
        out("# video: the player didn't start, error %lu", GetLastError());
    } else {
        Sleep(6000);
        t = spin(THREAD_PRIORITY_IDLE);
        Sleep(20000);
        playing = spin_end(t) / 2;
        if (quiet)
            out("BENCH video_cpu %ld %%", (long)(((LONGLONG)quiet - playing) * 100 / quiet));
        out("INFO video_cpu_counts quiet %lu playing %lu in 10 s", quiet, playing);
        TerminateProcess(x.hProcess, 0);
        CloseHandle(x.hProcess);
    }
    ShowWindow(win, SW_SHOW);
    SetForegroundWindow(win);
}

/* The controller's presses of the key pressed most, each matched with the
 * program's messages between it and the next: none is a lost press, more
 * than one a doubled one. Fills `delay` with the first message's; how many. */
static int match(const char *name, DWORD *delay, int *bad)
{
    int k, i, n = 0, seen = 0, lost = 0, twice = 0, stray = 0, others = 0, m = 0, best = 0, code = 0;
    for (k = 0; k < keys; k++) {
        int c = 0;
        for (i = 0; i < keys; i++)
            c += key_code[i] == key_code[k];
        if (c > best)
            best = c, code = key_code[k];
    }
    while (m < key_presses && (!keys || (LONG)(keydown_t[m] - key_at[0]) < 0))
        m++, stray++;
    for (k = 0; k < keys; k++) {
        int got = 0;
        while (m < key_presses && (k + 1 >= keys || (LONG)(keydown_t[m] - key_at[k + 1]) < 0)) {
            if (!got && key_code[k] == code)
                delay[n++] = keydown_t[m] - key_at[k];
            got++, m++;
        }
        if (key_code[k] != code) {
            others++;
            stray += got;
            continue;
        }
        seen++;
        lost += !got;
        twice += got > 1;
        if (got != 1)
            out("INFO %s_press_%d came %d times", name, seen, got);
    }
    *bad = lost + twice;
    out("INFO %s controller %d program %d lost %d doubled %d stray %d, other keys %d", name, seen,
        key_presses, lost, twice, stray, others);
    return n;
}

/* Presses until the controller has seen `want`, its count on the screen: a
 * press Windows Mobile lost is counted too. NULL when they can be judged. */
static const WCHAR *ask_presses(int want, const WCHAR *head, const WCHAR *what)
{
    int shown = 0, i, odd = 0;
    DWORD last = GetTickCount();
    one_key = other_keys = 0;
    key_presses = 0;
    keys = 0;
    count_to = want;
    wsprintfW(tally, L"0 of %d", want);
    show(head, what);
    while (keys < want && GetTickCount() - last < 20000) {
        pump(NULL, 0, 20);
        if (keys != shown) {
            last = GetTickCount();
            /* The message repaints the count; without one, this does, well
             * after the time it could still come. */
            if (us() - key_at[keys - 1] > 250000)
                show_count(shown = keys, want);
        }
    }
    pump(NULL, 0, 700);
    count_to = 0;
    tally[0] = 0;
    for (i = 1; i < keys; i++)
        odd += key_code[i] != key_code[0];
    if (keys < want)
        return L"There were too few presses.";
    if (odd)
        return L"More than one button was pressed.";
    if (keys > want + want / 4)
        return L"There were too many presses.";
    return NULL;
}

static const WCHAR *slow(void)
{
    DWORD delay[EDGES];
    int n, bad;
    const WCHAR *why = ask_presses(20, L"PRESS SLOWLY", L"The middle of the D-pad, about once a second. Stop at 20.");
    n = match("button_slow", delay, &bad);
    if (!why)
        spread("button_delay", delay, n, "us");
    out("INFO button_keys counted 0x%02x, others %d (the last 0x%02x)", one_key, other_keys, other_key);
    return why;
}

static const WCHAR *quick(void)
{
    DWORD delay[EDGES];
    int bad;
    const WCHAR *why = ask_presses(40, L"PRESS FAST", L"The middle of the D-pad, as fast as you can. Stop at 40.");
    match("button_fast", delay, &bad);
    if (!why)
        out("BENCH button_misses %d presses", bad);
    return why;
}

/* ---- The parts: each explained first, started by the tap -------- */

static int tapped(DWORD ms)
{
    int ok;
    presses = lifted = 0;
    ok = pump(&lifted, 1, ms);
    pump(NULL, 0, 300);
    return ok;
}

static const struct {
    const WCHAR *head, *what;
    const WCHAR *(*run)(void);
} part[5] = {
    {L"10 CROSSES", L"A cross shows, ten times in all.\n\nPress its middle with the stylus, hold a moment, "
                    L"lift.\n\nAbout 20 seconds.", crosses},
    {L"HOLD STILL", L"A cross shows, three times.\n\nPress its middle and keep the stylus still while the "
                    L"seconds count down. Lift when it says LIFT.\n\n5 seconds each.", holds},
    {L"DRAW CIRCLES", L"Draw big circles with the stylus, without stopping or lifting, until it says "
                      L"LIFT.\n\nAbout 4 seconds.", drag},
    {L"20 SLOW PRESSES", L"Press the middle of the D-pad about once a second.\n\nThe screen counts. Stop at "
                         L"20.\n\nAbout 20 seconds.", slow},
    {L"40 FAST PRESSES", L"Press the middle of the D-pad as fast as you can.\n\nThe screen counts. Stop at "
                         L"40.\n\nAbout 10 seconds.", quick},
};

/* A part that can't be judged gives no figure (no BENCH line) and is offered
 * again. 0 if the user never started. */
static int parts(void)
{
    static WCHAR words[600];
    int i, tries, good = 0;
    show(L"5 SHORT PARTS", L"1. Press 10 crosses\n2. Hold still, 3 times\n3. Draw circles once\n"
                           L"4. 20 slow button presses\n5. 40 fast button presses\n\nAbout 2 minutes. Each part is "
                           L"explained first, and nothing starts until you tap.\n\nTap to go on.");
    if (!tapped(1800000))
        return 0;
    for (i = 0; i < 5; i++) {
        for (tries = 1;; tries++) {
            const WCHAR *why;
            int again;
            wsprintfW(words, L"%sPart %d of 5.\n\n%s\n\nTap when you are ready.", good ? L"Good. Next is " : L"",
                      i + 1, part[i].what);
            show(part[i].head, words);
            if (!tapped(1800000)) {
                out("# part %d not started", i + 1);
                return 0;
            }
            out("# part %d, try %d", i + 1, tries);
            why = part[i].run();
            good = !why;
            if (!why)
                break;
            out("# part %d, try %d: no figure", i + 1, tries);
            wsprintfW(words, L"%s\n\nAGAIN does this part once more. GO ON leaves it out.", why);
            choice = 1;
            show(L"NOT QUITE", words);
            do
                again = tapped(1800000);
            while (again && last_y < scr_h * 3 / 4);
            choice = 0;
            if (!again || last_x >= scr_w / 2) {
                out("# part %d left out", i + 1);
                break;
            }
        }
    }
    return 1;
}

/* ---- USB: the PC calls over the cable's own network -------------------- */

#define LINK_PORT 5711
#define LINK_MAX (16ul << 20)
static WCHAR link_file[MAX_PATH];
static volatile int link_over, link_on, link_good;

static int all_in(SOCKET c, char *b, int n)
{
    while (n > 0) {
        int k = recv(c, b, n, 0);
        if (k <= 0)
            return 0;
        b += k, n -= k;
    }
    return 1;
}

static int all_out(SOCKET c, const char *b, int n)
{
    while (n > 0) {
        int k = send(c, b, n, 0);
        if (k <= 0)
            return 0;
        b += k, n -= k;
    }
    return 1;
}

/* One order: 'W' bytes to the card, 'R' them back, 'N' bytes taken and
 * dropped, 'S' bytes sent from memory, 'Q' the end. Each is 1 letter and 4
 * bytes of length, and is answered by one byte once it is done ('k'), so the
 * PC times all of it. */
static int order(SOCKET c, char *b, int size, int *made)
{
    unsigned char head[5];
    DWORD left, io;
    HANDLE f = INVALID_HANDLE_VALUE;
    int ok = 1;
    if (!all_in(c, (char *)head, 5))
        return 0;
    if (head[0] == 'Q') {
        link_good = 1;
        return 0;
    }
    left = head[1] | head[2] << 8 | head[3] << 16 | (DWORD)head[4] << 24;
    if (left > LINK_MAX)
        return 0;
    if (head[0] == 'W') {
        /* new the first time: a file already there is not ours */
        f = CreateFileW(link_file, GENERIC_WRITE, 0, NULL, *made ? CREATE_ALWAYS : CREATE_NEW, 0, NULL);
        if (f != INVALID_HANDLE_VALUE)
            *made = 1;
    } else if (head[0] == 'R' && *made) {
        f = CreateFileW(link_file, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    }
    if ((head[0] == 'W' || head[0] == 'R') && f == INVALID_HANDLE_VALUE)
        return 0;
    while (ok && left) {
        int n = left < (DWORD)size ? (int)left : size;
        if (head[0] == 'W' || head[0] == 'N')
            ok = all_in(c, b, n);
        if (head[0] == 'W')
            ok = ok && WriteFile(f, b, n, &io, NULL) && io == (DWORD)n;
        if (head[0] == 'R')
            ok = ReadFile(f, b, n, &io, NULL) && io == (DWORD)n;
        if (head[0] == 'R' || head[0] == 'S')
            ok = ok && all_out(c, b, n);
        left -= n;
    }
    if (f != INVALID_HANDLE_VALUE)
        CloseHandle(f);
    return ok && all_out(c, "k", 1);
}

static DWORD WINAPI usb_link(LPVOID arg)
{
    struct sockaddr_in me;
    WSADATA w;
    SOCKET s;
    char *b = malloc(65536);
    int made = 0, tries;
    (void)arg;
    if (!b || WSAStartup(MAKEWORD(2, 2), &w) != 0) {
        free(b);
        link_over = 1;
        return 0;
    }
    memset(b, 0x5A, 65536);
    memset(&me, 0, sizeof me);
    me.sin_family = AF_INET;
    me.sin_port = htons(LINK_PORT);
    me.sin_addr.s_addr = inet_addr("169.254.2.1"); /* the cable's network alone */
    s = socket(AF_INET, SOCK_STREAM, 0);
    for (tries = 0; tries < 20 && s != INVALID_SOCKET; tries++) {
        if (bind(s, (struct sockaddr *)&me, sizeof me) == 0)
            break;
        Sleep(1000);
    }
    if (s != INVALID_SOCKET && tries < 20 && listen(s, 1) == 0) {
        SOCKET c;
        fd_set in;
        struct timeval most = {600, 0};
        FD_ZERO(&in);
        FD_SET(s, &in);
        c = select(0, &in, NULL, NULL, &most) == 1 ? accept(s, NULL, NULL) : INVALID_SOCKET;
        if (c != INVALID_SOCKET) {
            link_on = 1;
            while (order(c, b, 65536, &made))
                ;
            closesocket(c);
        }
    }
    if (s != INVALID_SOCKET)
        closesocket(s);
    if (made)
        DeleteFileW(link_file);
    free(b);
    WSACleanup();
    link_over = 1;
    return 0;
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int how)
{
    WCHAR path[MAX_PATH], logpath[MAX_PATH], *slash;
    WNDCLASSW wc;
    SYSTEMTIME st;
    HANDLE t, awake;
    int alone = cmd && wcsstr(cmd, L"alone") != NULL, redo;
    (void)prev; (void)how;

    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t_zero);
    GetModuleFileNameW(inst, path, MAX_PATH);
    redo = wcsstr(path, L"rp-wmredo") != NULL;
    slash = wcsrchr(path, L'\\');
    if (slash)
        *slash = 0;
    wsprintfW(logpath, redo ? L"%s\\rp-wm-redo.txt" : L"%s\\rp-wm-drivers.txt", path);
    wsprintfW(link_file, L"%s\\usb.tmp", path);
    logf_ = CreateFileW(logpath, GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_ALWAYS, 0, NULL);
    if (logf_ == INVALID_HANDLE_VALUE) {
        MessageBoxW(NULL, L"Can't write the log next to the program.", L"rp-wmdrivers", MB_OK);
        return 1;
    }
    SetFilePointer(logf_, 0, NULL, FILE_END);
    GetLocalTime(&st);
    out("# rp-wmdrivers run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour,
        st.wMinute, st.wSecond);

    gpio = map_phys(0x40E00000, 0x1000);
    clk = map_phys(0x41300000, 0x1000);
    i2s = map_phys(0x40400000, 0x1000);
    dma = map_phys(0x40000000, 0x1000);
    kpad = map_phys(0x41500000, 0x1000);
    if (!gpio || !clk || !i2s || !dma || !kpad) {
        out("# the registers can't be mapped, error %lu", GetLastError());
        CloseHandle(logf_);
        MessageBoxW(NULL, L"The registers can't be read.", L"rp-wmdrivers", MB_OK);
        return 1;
    }
    out("INFO clocks CCCR %08lx CKEN %08lx", clk[0], clk[1]);

    scr_w = GetSystemMetrics(SM_CXSCREEN);
    scr_h = GetSystemMetrics(SM_CYSCREEN);
    {
        LOGFONTW f;
        memset(&f, 0, sizeof f);
        wcscpy(f.lfFaceName, L"Tahoma");
        f.lfHeight = -scr_h / 24;
        plain = CreateFontIndirectW(&f);
        f.lfHeight = -scr_h / 15;
        f.lfWeight = FW_BOLD;
        big = CreateFontIndirectW(&f);
    }
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"rp-wmdrivers";
    RegisterClassW(&wc);
    wcscpy(text, redo ? L"RetroPane is measuring Windows Mobile." : L"RetroPane is measuring Windows Mobile.\n\nPart 1 of 2: leave the Axim alone for about "
                 L"two minutes. It plays a few quiet notes, then a short film.");
    win = CreateWindowExW(WS_EX_TOPMOST, L"rp-wmdrivers", L"rp-wmdrivers", WS_POPUP | WS_VISIBLE, 0, 0,
                          scr_w, scr_h, NULL, NULL, inst, NULL);
    SetForegroundWindow(win);
    UpdateWindow(win);

    awake = CreateThread(NULL, 0, keep_awake, NULL, 0, NULL);
    if (!awake)
        out("# the keep-awake thread didn't start, error %lu", GetLastError());
    t = CreateThread(NULL, 0, watcher, NULL, 0, NULL);
    if (t)
        SetThreadPriority(t, THREAD_PRIORITY_TIME_CRITICAL);
    if (!redo) {
        sound();
        video(path);
    }
    if (!alone) {
        if (!parts())
            out("# the owner's part not finished");
    }
    watch_run = 0;
    if (t) {
        WaitForSingleObject(t, 2000);
        CloseHandle(t);
    }
    out("# done");
    CloseHandle(logf_);
    /* Up while the PC's USB test runs (it waits for the "# done" above),
     * the keep-awake thread with it. */
    if (redo) {
        HANDLE u = CreateThread(NULL, 0, usb_link, NULL, 0, NULL);
        int k, on = 0;
        show(L"YOUR PART IS DONE", L"Now write \"done\" in the chat.\n\nStay in Windows Mobile. Leave the Axim in "
                                   L"the dock.\n\nThe PC is testing USB. Do NOT start RetroPane's loader until this "
                                   L"screen says ALL DONE.");
        /* 20 s for the address, 600 for the PC's call, then the test: a
         * cable pulled in the middle leaves by the count here. */
        for (k = 0; u && k < 1500 && !link_over; k++) {
            pump(NULL, 0, 1000);
            if (link_on && !on) {
                on = 1;
                show(L"TESTING USB", L"About 2 to 5 minutes.\n\nStay in Windows Mobile. Leave the Axim in the "
                                     L"dock.\n\nThis screen says ALL DONE when you can leave.");
            }
        }
        if (u)
            CloseHandle(u);
        show(L"ALL DONE", link_good ? L"USB is tested. Thank you.\n\nYou can leave now: tap to close this, then "
                                      L"start RetroPane's loader."
                                    : L"USB couldn't be tested this time. That isn't your doing.\n\nYou can leave "
                                      L"now: tap to close this, then start RetroPane's loader.");
        while (!tapped(3600000))
            ;
    } else {
        say(L"Done. Thank you.\n\nPlease leave the Axim alone until you are told in the chat.");
        pump(NULL, 0, 240000);
    }
    awake_run = 0;
    if (awake)
        CloseHandle(awake);
    DestroyWindow(win);
    return 0;
}
