/*
 * rp-wmgroup: the drivers' group test, Dell's side (R1330,
 * docs/drivers/test-cards.md): the figures Windows Mobile still lacks, each
 * timed the way RetroPane's own test times its own
 * (shell/today/src/image/grouptest.rs).
 *
 *   flash Windows Mobile's own files read out of its ROM, each once, not
 *             cached: KB/s as a program gets them (any unpacking included)
 *             card a 4 MB file of its own written to the card it was started
 *             from, eight times, in pieces of 64 KB, written through (as
 *             rp-wmbench's one figure was): one write alone may be a card's
 *             slow one or its fast one (docs/hw/sd.md, 2026-12-28) hold Hold
 *             on, 20 presses: how many reach a program wireless from the
 *             second press of the Wireless button to both radios without
 *             power, three times dock from the dock's power line to a program
 *             being told, both ways, twice each decoder Dell's video decoder
 *             flat out: rp-wmdec, a program of its own, so what goes wrong in
 *             it can't end this one wi-fi rp-wmudp beside this one: the
 *             current joined and idle, the datagrams sent, three joins from
 *             off headset the headset in Dell's Bluetooth Manager, timed by
 *             the tap on a bar over it: that program tells no other what it
 *             does
 *
 * Untouched for 30 s it does the parts that need nobody (flash, card, decoder,
 * wi-fi if joined) and ends, for a run with unattended.
 *
 * Any part can be begun from the first page and each has its time limit. A
 * line goes to the card before and after every part and step.
 *
 * Registers: read only, all the PXA270's own, all read on this X51v under
 * Windows Mobile before without harm: the GPIO levels 0x40E00000-8 and
 * the keypad's KPAS 0x41500020 with its clock on (rp-wmdrivers and
 * rp-wmredo, 2026-12-25), CKEN 0x41300004, and Windows Mobile's own copy of
 * the board's switches, RAM at 0xA8001320 (rp-wmwake, 2026-12-26). None of
 * the 2700G's. It changes no setting, puts nothing to sleep and writes only
 * its log and one file it made itself, deleted after. The files are opened for reading, in ROM.
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL). Its log: rp-wm-group.txt,
 * beside it.
 * */
#define _WIN32_WCE 0x0501
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);
#ifndef PAGE_PHYSICAL
#define PAGE_PHYSICAL 0x400
#endif

static HANDLE logf_ = INVALID_HANDLE_VALUE;
static LARGE_INTEGER freq, t_zero;
static HWND win;
static HFONT big, text;
static RECT area;
static WCHAR head_[64], body[200];
static WCHAR logpath[MAX_PATH];

/* The keys on the page, bottom up, a row each. */
#define MOST_KEYS 10
static const WCHAR *key_[MOST_KEYS];
static int keys, tap, enters, others;

/* ---- the log ----------------------------------------------------------- */

static void out(const char *fmt, ...)
{
    char line[400];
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

/* ---- the registers ----------------------------------------------------- */

static volatile unsigned long *map_page(DWORD phys)
{
    void *v = VirtualAlloc(NULL, 0x1000, MEM_RESERVE, PAGE_NOACCESS);
    if (!v)
        return NULL;
    if (!VirtualCopy(v, (void *)(phys >> 8), 0x1000, PAGE_READONLY | PAGE_NOCACHE | PAGE_PHYSICAL)) {
        VirtualFree(v, 0, MEM_RELEASE);
        return NULL;
    }
    return (volatile unsigned long *)v;
}

static volatile unsigned long *gpio; /* GPLR0 to 2 */
static volatile unsigned long *clk;  /* CCCR, CKEN */
static volatile unsigned long *kpad; /* KPAS at 0x20 */
static volatile unsigned long *ram;  /* the board's switches at + 0x320 */

/* 0 is power in (docs/hw/battery.md). */
static int powered(void)
{
    return !((gpio[0] >> 11) & 1);
}

/* Low is held (docs/hw/keypad.md). */
static int hold_on(void)
{
    return !((gpio[1] >> (52 - 32)) & 1);
}

/* The one key down, its row and column as KPAS gives them; -1 for none. */
static int key_down(void)
{
    unsigned long k;
    if (!(clk[1] & (1ul << 19)))
        return -1;
    k = kpad[0x20 / 4];
    return (k >> 26) & 31 ? (int)(k & 0xFF) : -1;
}
#define WIRELESS_KEY 0x00 /* row 0, column 0 */

/* 1 Wi-Fi's power, 2 Bluetooth's (as rp-wmwake read them). */
static int radios(void)
{
    volatile unsigned long *s = ram + 0x320 / 4;
    return ((s[1] & 0x2008) || (s[4] & 4) ? 1 : 0) | (s[4] & 8 ? 2 : 0);
}

/* ---- the watcher: once a millisecond ------------------------------------ */

static volatile int watching = 1, resting;
static volatile DWORD press_at, off_at, line_at;
static volatile int presses, pressed_keys, line_is;

static DWORD WINAPI watcher(LPVOID arg)
{
    int key = -1, line = powered(), on = radios();
    (void)arg;
    line_is = line;
    while (watching) {
        int k, l, r;
        /* (a part that times the processor's work: nothing taken from it) */
        if (resting) {
            Sleep(100);
            continue;
        }
        k = key_down(), l = powered(), r = radios();
        if (k >= 0 && key < 0) {
            pressed_keys++;
            if (k == WIRELESS_KEY) {
                press_at = us();
                presses++;
            }
        }
        if (on && !r)
            off_at = us();
        if (l != line) {
            line_at = us();
            line_is = l;
        }
        key = k;
        on = r;
        line = l;
        Sleep(1);
    }
    return 0;
}

/* ---- the screen -------------------------------------------------------- */

static RECT key_at(int k, RECT r)
{
    RECT b;
    SetRect(&b, 12, r.bottom - (keys > 6 ? 50 : 84) * (keys - k), r.right - 12,
            r.bottom - (keys > 6 ? 50 : 84) * (keys - k) + (keys > 6 ? 43 : 72));
    return b;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    RECT r;
    int k;
    GetClientRect(h, &r);
    if (m == WM_LBUTTONUP) {
        POINT p;
        p.x = (short)LOWORD(l);
        p.y = (short)HIWORD(l);
        for (k = 0; k < keys; k++) {
            RECT b = key_at(k, r);
            if (PtInRect(&b, p))
                tap = k + 1;
        }
        return 0;
    }
    if (m == WM_KEYDOWN) {
        if (w == VK_RETURN)
            enters++;
        else
            others++;
        return 0;
    }
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        RECT t = r;
        HDC dc = BeginPaint(h, &ps);
        HGDIOBJ was = SelectObject(dc, big);
        FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
        SetBkMode(dc, TRANSPARENT);
        InflateRect(&t, -24, -20);
        t.top += DrawTextW(dc, head_, -1, &t, DT_WORDBREAK | DT_NOPREFIX) + 20;
        SelectObject(dc, text);
        DrawTextW(dc, body, -1, &t, DT_WORDBREAK | DT_NOPREFIX);
        for (k = 0; k < keys; k++) {
            RECT b = key_at(k, r);
            Rectangle(dc, b.left, b.top, b.right, b.bottom);
            DrawTextW(dc, key_[k], -1, &b, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        SelectObject(dc, was);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

static void pump(DWORD ms)
{
    DWORD t0 = GetTickCount();
    MSG msg;
    do {
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&msg);
        SystemIdleTimerReset();
        Sleep(10);
    } while (GetTickCount() - t0 < ms);
}

static void page(const WCHAR *h, const WCHAR *b)
{
    _snwprintf(head_, 63, L"%s", h);
    _snwprintf(body, 199, L"%s", b);
    keys = tap = 0;
    InvalidateRect(win, NULL, TRUE);
    UpdateWindow(win);
    pump(50);
}

/* The key tapped, from 1; 0 after `ms` without one. */
static int ask(const WCHAR *h, const WCHAR *b, DWORD ms, int n, const WCHAR **k)
{
    DWORD t0 = GetTickCount();
    int i;
    page(h, b);
    for (i = 0; i < n; i++)
        key_[i] = k[i];
    keys = n;
    SetForegroundWindow(win);
    SetFocus(win);
    InvalidateRect(win, NULL, TRUE);
    while (!tap && GetTickCount() - t0 < ms)
        pump(30);
    return tap;
}

/* START or SKIP. */
static int ready(int part, const WCHAR *h, const WCHAR *b)
{
    static const WCHAR *k[] = {L"START", L"SKIP THIS"};
    int got;
    out("INFO part %d: explained", part);
    got = ask(h, b, 180000, 2, k);
    if (got != 1)
        out("# part %d: %s", part, got ? "he tapped SKIP" : "left out, nobody there");
    else
        out("INFO part %d: begins", part);
    return got == 1;
}

/* ---- 1: the ROM's files -------------------------------------------------- */

#define PIECE 65536
#define ENOUGH (4096 * 1024)

static void flash(void)
{
    static unsigned char buf[PIECE + 4096];
    unsigned char *at = (unsigned char *)(((DWORD)buf + 4095) & ~4095ul);
    WIN32_FIND_DATAW f;
    HANDLE dir, h;
    DWORD all = 0, spent = 0, t0 = GetTickCount(), n;
    int files = 0, plain = 0, refused = 0;
    out("INFO part 1: begins");
    page(L"Hands off", L"Leave it in the dock.\n\nPart 1 of 7, about a minute.");
    resting = 1;
    dir = FindFirstFileW(L"\\Windows\\*", &f);
    if (dir == INVALID_HANDLE_VALUE) {
        out("# part 1: no files, error %lu", GetLastError());
        resting = 0;
        return;
    }
    do {
        WCHAR path[MAX_PATH];
        DWORD a, got = 0;
        /* in ROM, and no program run from there (those can't be opened) */
        if (!(f.dwFileAttributes & 0x40) || (f.dwFileAttributes & 0x2010) || f.nFileSizeLow < 32768)
            continue;
        _snwprintf(path, MAX_PATH, L"\\Windows\\%s", f.cFileName);
        h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0x20000000 /* not cached */, NULL);
        if (h == INVALID_HANDLE_VALUE) {
            plain++;
            h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
        }
        if (h == INVALID_HANDLE_VALUE) {
            refused++;
            continue;
        }
        a = us();
        while (ReadFile(h, at, PIECE, &n, NULL) && n)
            got += n;
        a = us() - a;
        CloseHandle(h);
        if (!got) {
            refused++;
            continue;
        }
        all += got;
        spent += a;
        files++;
        out("INFO flash: %S, %lu bytes in %lu us", f.cFileName, got, a);
        pump(10);
    } while (all < ENOUGH && GetTickCount() - t0 < 60000 && FindNextFileW(dir, &f));
    FindClose(dir);
    resting = 0;
    out("INFO flash: %d files, %d of them not without the cache, %d refused", files, plain, refused);
    if (all >= 1024 * 1024 && spent)
        out("BENCH flash_files %lu KB/s, %lu KB of ROM files read once each", (DWORD)((ULONGLONG)all * 1000000 / 1024 / spent),
            all / 1024);
    else
        out("# part 1: only %lu KB: no figure", all / 1024);
}

/* The slowest piece tells a card's pause from a slow way of writing. */
static void card(void)
{
    static unsigned char buf[PIECE];
    WCHAR path[MAX_PATH], *end, *slash;
    DWORD t0 = GetTickCount(), n;
    int k, i, on_card = 0;
    HANDLE h;
    lstrcpynW(path, logpath, MAX_PATH - 20);
    end = wcsrchr(path, L'\\');
    /* A card's folder is marked temporary; the built-in memory's isn't, and
     * nothing is ever written there. */
    if (path[0] == L'\\' && (slash = wcschr(path + 1, L'\\')) != NULL) {
        DWORD mark;
        *slash = 0;
        mark = GetFileAttributesW(path);
        *slash = L'\\';
        on_card = mark != 0xFFFFFFFF && (mark & FILE_ATTRIBUTE_DIRECTORY) && (mark & FILE_ATTRIBUTE_TEMPORARY);
    }
    if (!end || !on_card) {
        out("# card: not started from a card, nothing written, no figure");
        return;
    }
    lstrcpyW(end + 1, L"rp-wmgroup.tmp");
    h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        out("# card: %S not made, error %lu: nothing written", path, GetLastError());
        return;
    }
    CloseHandle(h);
    for (i = 0; i < PIECE; i++)
        buf[i] = (unsigned char)(i * 7);
    resting = 1;
    for (k = 0; k < 8 && GetTickCount() - t0 < 90000; k++) {
        DWORD a, b, worst = 0, done;
        int good = 1;
        h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_WRITE_THROUGH, NULL);
        if (h == INVALID_HANDLE_VALUE)
            break;
        a = us();
        for (done = 0; done < ENOUGH && good; done += PIECE) {
            buf[0] = (unsigned char)(done / PIECE + k);
            b = us();
            good = WriteFile(h, buf, PIECE, &n, NULL) && n == PIECE;
            b = us() - b;
            if (b > worst)
                worst = b;
        }
        good = FlushFileBuffers(h) && good;
        a = us() - a;
        CloseHandle(h);
        if (good && a)
            out("BENCH card_write_4m round %d: %lu KB/s, the slowest 64 KB %lu us", k + 1,
                (DWORD)((ULONGLONG)ENOUGH * 1000000 / 1024 / a), worst);
        else
            out("# card: round %d stopped, error %lu", k + 1, GetLastError());
        if (!good)
            break;
        pump(10);
    }
    resting = 0;
    out("INFO card: %S, %d rounds, the file deleted: %d", path, k, DeleteFileW(path));
}

/* ---- 2: Hold ------------------------------------------------------------- */

static void hold(void)
{
    DWORD t0;
    DWORD off = 0;
    int was, seen = 0;
    if (!ready(2, L"HOLD SWITCH", L"Slide Hold ON.\nPress the middle of the D-pad 20 times.\nSlide Hold OFF.\n\nTap START "
                  L"first."))
        return;
    page(L"HOLD SWITCH", L"Hold ON.\n\n20 presses of the middle of the D-pad. Nothing should happen.\n\nHold OFF.");
    SetFocus(win);
    enters = others = 0;
    was = pressed_keys;
    for (t0 = GetTickCount(); GetTickCount() - t0 < 60000; pump(20)) {
        int on = hold_on();
        if (on && !seen) {
            out("INFO hold: on, %d presses reached the program before it", enters);
            enters = others = 0;
            was = pressed_keys;
            seen = 1;
        }
        /* (off for a whole second: one flicker of the contact as the user
         * slid it ended this step at once, 2026-12-28) */
        if (on)
            off = 0;
        else if (seen == 1 && !off)
            off = GetTickCount() | 1;
        if (!on && seen == 1 && GetTickCount() - off >= 1000) {
            out("BENCH hold_presses %d reached the program, %d of other keys; the keypad saw %d", enters, others,
                pressed_keys - was);
            seen = 2;
            break;
        }
    }
    if (seen != 2)
        out("# part 2: Hold was%s: no figure", seen ? " still on after a minute" : "n't switched on in a minute");
    out("INFO part 2: done");
}

/* ---- 3: the Wireless button ---------------------------------------------- */

/* What the button does is written down as it happens, a line a change; a
 * figure is both radios going off from both on, from the last press. (Until
 * 2026-12-28 it took two presses for off, waited, and gave no figure: two left
 * Wi-Fi on.) The user taps the bar when the user has had enough, two minutes
 * at most. */
static void wireless(void)
{
    DWORD took[8], t0;
    int n = 0, was, seen;
    if (!ready(3, L"WIRELESS BUTTON", L"Tap START. Then press the button on the side TWICE, quickly, and wait until the "
                  L"lights stop changing. Do that six times."))
        return;
    page(L"PRESS TWICE, WAIT", L"The Wireless button, two quick presses. Wait until the lights stop changing.\n\n"
                               L"Six times. Then tap DONE.");
    key_[0] = L"DONE";
    keys = 1;
    InvalidateRect(win, NULL, TRUE);
    presses = 0;
    seen = 0;
    was = radios();
    out("INFO wireless: radios %d as found (1 Wi-Fi, 2 Bluetooth)", was);
    for (t0 = GetTickCount(); !tap && GetTickCount() - t0 < 120000; pump(10)) {
        int now = radios();
        if (presses != seen) {
            seen = presses;
            out("INFO wireless: press %d at %lu ms", seen, press_at / 1000);
        }
        if (now == was)
            continue;
        out("INFO wireless: radios %d to %d at %lu ms", was, now, us() / 1000);
        if (!now && press_at && off_at && (long)(off_at - press_at) > 0) {
            out("BENCH wireless_off %lu us from the last press, from radios %d", off_at - press_at, was);
            if (n < 8)
                took[n++] = off_at - press_at;
        }
        was = now;
    }
    if (n) {
        DWORD lo = took[0], hi = took[0];
        int k;
        for (k = 1; k < n; k++) {
            lo = took[k] < lo ? took[k] : lo;
            hi = took[k] > hi ? took[k] : hi;
        }
        out("INFO wireless: off %d times, %lu to %lu us", n, lo, hi);
    } else
        out("# part 3: both never went off: no figure");
    out("INFO part 3: done");
}

/* ---- 4: the dock ----------------------------------------------------------- */

/* pwrmgr and msgqueue, looked up at run time. */
typedef struct {
    DWORD size, flags, max_n, max_bytes;
    BOOL reads;
} Queue;
typedef HANDLE (*MakeQueue)(LPCWSTR, Queue *);
typedef BOOL (*ReadQueue)(HANDLE, void *, DWORD, DWORD *, DWORD, DWORD *);
typedef HANDLE (*Tell)(HANDLE, DWORD);
typedef BOOL (*Untell)(HANDLE);

static int ac(void)
{
    SYSTEM_POWER_STATUS_EX p;
    return GetSystemPowerStatusEx(&p, FALSE) ? p.ACLineStatus : -1;
}

static void dock(void)
{
    HMODULE core = GetModuleHandleW(L"coredll.dll");
    MakeQueue make = (MakeQueue)(void *)GetProcAddressW(core, L"CreateMsgQueue");
    ReadQueue read = (ReadQueue)GetProcAddressW(core, L"ReadMsgQueue");
    Tell tell = (Tell)(void *)GetProcAddressW(core, L"RequestPowerNotifications");
    Untell untell = (Untell)GetProcAddressW(core, L"StopPowerNotifications");
    Untell done = (Untell)GetProcAddressW(core, L"CloseMsgQueue");
    Queue q = {sizeof q, 0, 0, 512, TRUE};
    HANDLE queue = NULL, told = NULL;
    static DWORD msg[256];
    DWORD n, flags;
    int k;
    if (!ready(4, L"DOCK", L"Put it in the dock at IN, take it out at OUT.\n\nTwice in, twice out, about 40 seconds."))
        return;
    if (make && read && tell && (queue = make(NULL, &q)) != NULL)
        told = tell(queue, 0xFFFFFFFF);
    out("INFO dock: the system's power messages %s; the line says %s, the system %d", told ? "asked for" : "NOT there",
        powered() ? "in" : "out", ac());
    if (powered()) {
        page(L"OUT", L"Take it out of the dock.");
        for (k = 0; k < 1500 && powered(); k++)
            pump(10);
        pump(6000);
    }
    for (k = 0; k < 4; k++) {
        int in = !(k & 1);
        DWORD t0, by_msg = 0, by_ask = 0;
        while (queue && read(queue, msg, sizeof msg, &n, 0, &flags))
            ;
        line_at = 0;
        out("INFO dock: asking for %s", in ? "in" : "out");
        page(in ? L"IN" : L"OUT", in ? L"Put it in the dock." : L"Take it out of the dock.");
        for (t0 = GetTickCount(); GetTickCount() - t0 < 20000 && !(line_at && by_ask);) {
            MSG m;
            /* pm.h: PBT_POWERSTATUSCHANGE 4, the supply changed;
             * PBT_POWERINFOCHANGE 8, the battery's figures did */
            while (queue && read(queue, msg, sizeof msg, &n, 0, &flags))
                if (!by_msg && line_at && n >= 4 && (msg[0] & (4 | 8)))
                    by_msg = us();
            if (!by_ask && line_at && ac() == in)
                by_ask = us();
            while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
                DispatchMessageW(&m);
            Sleep(1);
        }
        if (!line_at)
            out("# dock: %s, the line didn't move in 20 s", in ? "in" : "out");
        else if (!by_ask)
            out("# dock: %s, the system hadn't noticed after %lu ms (message %ld us)", in ? "in" : "out",
                (us() - line_at) / 1000, by_msg ? (long)(by_msg - line_at) : -1);
        else
            out("BENCH dock_%s %lu us from the line to the system's status; its first message %ld us (-1 none)",
                in ? "in" : "out", by_ask - line_at, by_msg ? (long)(by_msg - line_at) : -1);
        pump(3000); /* it settles in the dock */
    }
    if (told && untell)
        untell(told);
    if (queue && done)
        done(queue);
    out("INFO part 4: done");
}

/* ---- 5: Dell's video decoder ------------------------------------------------ */

/* A program of its own beside this one, `most` ms at the longest: what goes
 * wrong in it can't end this one. */
static void beside(int part, const WCHAR *exe, const char *itslog, DWORD most)
{
    WCHAR prog[MAX_PATH], *slash;
    PROCESS_INFORMATION pi;
    DWORD t0, code = 0;
    GetModuleFileNameW(NULL, prog, MAX_PATH);
    slash = wcsrchr(prog, L'\\');
    if (!slash || slash - prog > MAX_PATH - 20)
        return;
    wcscpy(slash + 1, exe);
    memset(&pi, 0, sizeof pi);
    if (!CreateProcessW(prog, L"group", NULL, NULL, FALSE, 0, NULL, NULL, NULL, &pi)) {
        out("# part %d: its program didn't start, error %lu", part, GetLastError());
        return;
    }
    resting = 1;
    for (t0 = GetTickCount(); GetTickCount() - t0 < most; SystemIdleTimerReset())
        if (WaitForSingleObject(pi.hProcess, 1000) == WAIT_OBJECT_0)
            break;
    resting = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    if (code == STILL_ACTIVE) {
        out("# part %d: still going after %lu s: ended", part, most / 1000);
        TerminateProcess(pi.hProcess, 2);
    } else
        out("INFO part %d: it ended with %lu; its figures are in %s", part, code, itslog);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    SetForegroundWindow(win);
    out("INFO part %d: done", part);
}

static void decoder(void)
{
    out("INFO part 5: begins");
    page(L"Hands off", L"Leave it in the dock.\n\nPart 5 of 7, a minute and a half at most. A picture may flash up.");
    beside(5, L"rp-wmdec.exe", "rp-wm-decoder.txt", 100000);
}

/* ---- 7: Dell's Wi-Fi --------------------------------------------------------- */

/* rp-wmudp as it is (run here 2026-12-09): the current joined and idle, the
 * sends, and three joins from off. The same hour as ours, on the same air. */
/* A bar over whatever is on the screen; when it was tapped, 0 for never. */
static DWORD bar(const WCHAR *what)
{
    static const WCHAR *k[1];
    DWORD t0 = GetTickCount(), at = 0;
    int h = GetSystemMetrics(SM_CYSCREEN), soft = h * 26 / 320;
    k[0] = what;
    head_[0] = body[0] = 0;
    key_[0] = k[0];
    keys = 1;
    tap = 0;
    SetWindowPos(win, HWND_TOPMOST, area.left, h - soft - 96, area.right - area.left, 96, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(win, NULL, TRUE);
    while (!tap && GetTickCount() - t0 < 600000)
        pump(10);
    if (tap)
        at = us();
    return at ? at : (tap ? 1 : 0);
}

/* The whole page again after a bar. */
static void whole(void)
{
    SetWindowPos(win, HWND_TOPMOST, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_SHOWWINDOW);
}

static void wifi(void)
{
    DWORD joined;
    /* (a bar while the user joins: the whole page lay over the Wi-Fi
     * settings, the visit of 2026-12-28) */
    if (!ready(7, L"DELL'S WI-FI", L"Out of the dock. Tap START first: this page shrinks to a bar. Then turn Wi-Fi on, join "
                  L"the open network, and tap the bar."))
        return;
    joined = bar(L"TAP WHEN WI-FI IS JOINED");
    whole();
    if (!joined) {
        out("# part 7: never joined");
        return;
    }
    page(L"Hands off", L"Leave it out of the dock.\n\nPart 7 of 7, two minutes, five at most.");
    beside(7, L"rp-wmudp.exe", "rp-wm-udp.txt", 300000);
}

/* ---- 6: the headset ---------------------------------------------------------- */

static void headset(void)
{
    static const WCHAR *skips[] = {L"NONE", L"1", L"2", L"3 to 5", L"MORE", L"IT DIDN'T PLAY"};
    DWORD a, b;
    int k;
    if (!ready(6, L"YOUR HEADSET", L"Tap START first: this page shrinks to a bar. Then turn Bluetooth on, open "
                  L"Bluetooth Manager, put the headset in pairing mode. The bar asks for four taps."))
        return;
    a = bar(L"TAP AS THE SEARCH STARTS");
    b = a ? bar(L"TAP WHEN IT IS LISTED") : 0;
    if (b)
        out("BENCH headset_search %lu ms by his tap", (b - a) / 1000);
    a = b ? bar(L"TAP AS YOU TAP CONNECT") : 0;
    b = a ? bar(L"TAP WHEN IT CONNECTS") : 0;
    if (b)
        out("BENCH headset_connect %lu ms by his tap", (b - a) / 1000);
    if (b) {
        a = bar(L"PLAY A SONG, THEN TAP");
        SetWindowPos(win, HWND_TOPMOST, area.left, area.top, area.right - area.left, area.bottom - area.top,
                     SWP_SHOWWINDOW);
        if (a) {
            page(L"LISTEN", L"One minute. Stay where you are and count the skips.");
            pump(60000);
            k = ask(L"HOW MANY SKIPS?", L"", 120000, 6, skips);
            out("INFO headset: skips in 60 s, his answer %d (1 none, 2 one, 3 two, 4 three to five, 5 more, 6 no sound)", k);
        }
    }
    SetWindowPos(win, HWND_TOPMOST, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_SHOWWINDOW);
    if (!b)
        out("# part 6: a tap never came: what is above is all there is");
    out("INFO part 6: done");
}

/* ---- */
static void looks(void)
{
    LOGFONTW f;
    int w = GetSystemMetrics(SM_CXSCREEN), h = GetSystemMetrics(SM_CYSCREEN);
    if (!SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0) || area.right <= area.left || area.bottom <= area.top)
        SetRect(&area, 0, 0, w, h);
    if (area.top < h * 26 / 320) /* the top bar's height */
        area.top = h * 26 / 320;
    memset(&f, 0, sizeof f);
    wcscpy(f.lfFaceName, L"Tahoma");
    f.lfHeight = -h * 22 / 320;
    f.lfWeight = 700;
    big = CreateFontIndirectW(&f);
    f.lfHeight = -h * 17 / 320;
    f.lfWeight = 400;
    text = CreateFontIndirectW(&f);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int how)
{
    static const WCHAR *parts[] = {L"ALL OF IT", L"1 Flash", L"2 Hold switch", L"3 Wireless", L"4 Dock", L"5 Decoder", L"6 Headset", L"7 Wi-Fi", L"8 AGAIN", L"STOP"};
    static const WCHAR *close[] = {L"CLOSE"};
    WCHAR path[MAX_PATH], *slash;
    WNDCLASSW wc;
    SYSTEMTIME st;
    HANDLE t = NULL;
    int from;
    (void)prev; (void)cmd; (void)how;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t_zero);
    GetModuleFileNameW(NULL, path, MAX_PATH);
    _snwprintf(logpath, MAX_PATH, L"%s", path);
    slash = wcsrchr(logpath, L'\\');
    if (slash && slash - logpath < MAX_PATH - 20)
        wcscpy(slash + 1, L"rp-wm-group.txt");
    looks();
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"rp-wmgroup";
    RegisterClassW(&wc);
    win = CreateWindowExW(WS_EX_TOPMOST, L"rp-wmgroup", L"rp-wmgroup", WS_POPUP | WS_VISIBLE, area.left, area.top,
                          area.right - area.left, area.bottom - area.top, NULL, NULL, inst, NULL);
    SetForegroundWindow(win);
    logf_ = CreateFileW(logpath, GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_ALWAYS, 0, NULL);
    if (logf_ == INVALID_HANDLE_VALUE) {
        ask(L"It can't start", L"The log can't be written to the card. Nothing was measured.\n\nPlease say so in the "
            L"chat.", 600000, 1, close);
        return 1;
    }
    SetFilePointer(logf_, 0, NULL, FILE_END);
    GetLocalTime(&st);
    out("# rp-wmgroup run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute,
        st.wSecond);
    out("INFO registers: mapping them, read only");
    gpio = map_page(0x40E00000);
    clk = map_page(0x41300000);
    kpad = map_page(0x41500000);
    ram = map_page(0xA8001000);
    if (gpio && clk && kpad && ram) {
        out("INFO registers: mapped; the dock's line %s, Hold %s, radios %d", powered() ? "in" : "out",
            hold_on() ? "ON" : "off", radios());
        t = CreateThread(NULL, 0, watcher, NULL, 0, NULL);
    }
    if (!t) {
        out("# a register or the watcher isn't there: nothing measured");
        ask(L"It can't be measured", L"Nothing was done to the Axim.\n\nPlease say so in the chat.", 600000, 1, close);
        return 1;
    }
    SetThreadPriority(t, THREAD_PRIORITY_HIGHEST);
    out("INFO start: the first page");
    from = ask(L"DRIVERS TEST", L"Leave it in the dock and tap ALL OF IT.\n\nUntouched for 30 s, it does what needs nobody.", 30000, 10, parts);
    out("INFO start: key %d", from);
    if (!from) {
        /* nobody there: the parts that need no hand, then home */
        out("INFO start: nobody there, the hands-off parts alone");
        flash();
        card();
        out("INFO part 1: done");
        decoder();
        /* (its currents are the dock's: the sends and the joins count) */
        out("INFO part 7: begins, in the dock");
        page(L"Hands off", L"Leave it in the dock.\n\nWi-Fi, five minutes at most.");
        beside(7, L"rp-wmudp.exe", "rp-wm-udp.txt", 300000);
    }
    if (from >= 1 && from <= 9) {
        if (from <= 2) {
            flash();
            card();
            out("INFO part 1: done");
        }
        if (from == 1 || from == 6)
            decoder();
        if (from == 1) {
            static const WCHAR *k[] = {L"IT IS OUT"};
            out("INFO start: asked to take it out of the dock");
            ask(L"TAKE IT OUT", L"Take the Axim out of the dock.", 180000, 1, k);
        }
        if (from == 1 || from == 8 || from == 9)
            wifi();
        if (from == 1 || from == 3 || from == 9)
            hold();
        if (from == 1 || from == 4 || from == 9)
            wireless();
        if (from == 1 || from == 5)
            dock();
        if (from == 1 || from == 7 || from == 9)
            headset();
    }
    watching = 0;
    WaitForSingleObject(t, 1000);
    out("# done");
    CloseHandle(logf_);
    ask(L"ALL DONE", L"Put the Axim in the dock.\n\nThen write \"done\" in the chat.", from ? 600000 : 5000, 1, close);
    DestroyWindow(win);
    return 0;
}
