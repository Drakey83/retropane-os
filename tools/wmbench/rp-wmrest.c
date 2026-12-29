/*
 * rp-wmrest: every one of Dell's figures still missing (R1151,
 * docs/drivers/), one program for the whole visit under Windows Mobile
 * (2026-12-26). One tap, about 7 minutes with no hand, then the parts
 * together at the end.
 *
 *   triangles rp-wmtriangles, if it lies beside this one: first, on a freshly
 *               started Windows Mobile light the backlight's steps: each
 *               level Dell's own SDK takes asked for, and the light's own
 *               register read back states out of the dock: rp-wmstates, if
 *               beside (R659) bt_idle Bluetooth off, then on and unused: the
 *               battery's current wifi rp-wmudp, if beside: on the network
 *               the user joined wake last of all: five sleeps ended by the
 *               clock's alarm: from the alarm to the screen lit and drawn on
 *
 * Its first run (2026-12-26) lost the light, a film and all after the first
 * sleep. The light: Dell's driver is told by a call (the SDK's
 * SetACBrightness), not by the event this program signalled. The film: this
 * ROM's registry gives Dell's decoder to Windows Media Player's own engine
 * alone, DirectShow has none for it, so the player's figure (video_cpu,
 * rp-wmdrivers) stands and the film is out. The sleep: not shown, most likely
 * the SD card gone with this program's code and log on it. Its code is now
 * held in memory (never copied to the Axim's own storage: that is the flash)
 * and its log closed while the Axim sleeps, or it doesn't sleep at all.
 *
 * Its second run (2026-12-26) refused every sleep: it looked for its own code
 * at GetModuleHandle(NULL), which on this Windows Mobile is the process's
 * handle and no address (docs/reports/runs/2026-12-26-wmrest-2.md). Where the
 * code lies is now read from the program's own file and checked against a
 * function's address, and it is held before anything is asked of the user. A
 * page said where it had to be out of it: each page now says which. That run
 * was opened twice, and the first time it stopped at the same place without a
 * word: reading at a handle as if it were an address may as well fault as read
 * rubbish. So every step to a sleep now has its line on the card before it is
 * taken, and its number on the screen. A part whose BENCH line is in the log
 * beside it is not measured again.
 *
 * Each part's log is written as it goes, so a part that hangs costs only
 * itself; a program beside this one whose log is there already isn't run
 * again. Every part of the can be passed over.
 *
 * The registers it reads, all the PXA270's own and none the 2700G's: the
 * RTC's 0x40900000-C, the PWM's 0x40B00000-8 (its clock on), CKEN
 * 0x41300004: mapped read-only, reads only. Never the 2700G's display block (0x2000 up): reads there froze the X51v
 * three times under Windows Mobile (docs/hw/2700g.md, 2026-10-23), which is
 * why rp-wmtears is not among these.
 *
 * Rule 0: a stopwatch on the power button needs a hand and is good to a
 * fifth of a second; a day's drift needs a day. The clock's alarm starts a
 * wake at an instant the program can work out afterwards to a microsecond
 * (the clock ticks whole seconds: the time to its next tick says how far
 * into this one the program is), and both systems share one crystal, so its
 * trim is what sets them apart.
 *
 * Registers are read, never written. One of Windows Mobile's own settings is
 * changed, the brightness on power, and put back; if the program is
 * stopped half way the brightness stays where it was, to be set by hand.
 * The log, rp-wm-rest.txt, is written beside the program.
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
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
static WCHAR says[300] = L"Starting";
static int keys, tap;

/* The screen below Windows Mobile's top bar (26 of its 320 lines), which is
 * drawn over a window that lies under it: all of ours stays clear of it. */
static RECT area;
#define KEYS_H 112 /* READY and SKIP, at the window's foot */
#define EDGE 24

static void find_area(void)
{
    int w = GetSystemMetrics(SM_CXSCREEN), h = GetSystemMetrics(SM_CYSCREEN);
    if (!SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0) || area.right <= area.left || area.bottom <= area.top)
        SetRect(&area, 0, 0, w, h);
    if (area.top < h * 26 / 320)
        area.top = h * 26 / 320;
}

/* The log, closed while the Axim sleeps: lines wait here meanwhile. */
static WCHAR logpath[MAX_PATH];
static char held[4000];
static DWORD held_n;

static int log_open(DWORD ms)
{
    DWORD t0 = GetTickCount(), n;
    while ((logf_ = CreateFileW(logpath, GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_ALWAYS, 0, NULL)) ==
           INVALID_HANDLE_VALUE) {
        if (GetTickCount() - t0 >= ms)
            return 0;
        Sleep(250);
    }
    SetFilePointer(logf_, 0, NULL, FILE_END);
    if (held_n) {
        WriteFile(logf_, held, held_n, &n, NULL);
        FlushFileBuffers(logf_);
        held_n = 0;
    }
    return 1;
}

static void log_close(void)
{
    if (logf_ != INVALID_HANDLE_VALUE)
        CloseHandle(logf_);
    logf_ = INVALID_HANDLE_VALUE;
}

static void out(const char *fmt, ...)
{
    char line[600];
    va_list a;
    DWORD n;
    int k;
    va_start(a, fmt);
    k = _vsnprintf(line, sizeof line - 2, fmt, a);
    va_end(a);
    if (k < 0)
        k = sizeof line - 2;
    line[k++] = '\r';
    line[k++] = '\n';
    if (logf_ == INVALID_HANDLE_VALUE) {
        if (held_n + k <= sizeof held) {
            memcpy(held + held_n, line, k);
            held_n += k;
        }
        return;
    }
    WriteFile(logf_, line, k, &n, NULL);
    FlushFileBuffers(logf_);
}

static DWORD us(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (DWORD)((t.QuadPart - t_zero.QuadPart) * 1000000 / freq.QuadPart);
}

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

static volatile unsigned long *rtc; /* 0x40900000: RCNR, RTAR, RTSR, RTTR */
static volatile unsigned long *pwm; /* 0x40B00000: PWMCR0, PWMDCR0, PWMPCR0 */
static volatile unsigned long *clk; /* 0x41300000: CCCR, CKEN */

/* The light's counts of the cycle's; -1 with its clock off (not read then). */
static int duty(void)
{
    return clk[1] & 1 ? (int)(pwm[1] & 0x7FF) : -1;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_LBUTTONUP) {
        RECT r;
        GetClientRect(h, &r);
        if ((short)HIWORD(l) > r.bottom - KEYS_H)
            tap = (short)LOWORD(l) < r.right / 2 ? 1 : 2;
        return 0;
    }
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        RECT r;
        HDC dc = BeginPaint(h, &ps);
        GetClientRect(h, &r);
        FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
        InflateRect(&r, -EDGE, -EDGE);
        DrawTextW(dc, says, -1, &r, DT_WORDBREAK | DT_NOPREFIX);
        if (keys) {
            GetClientRect(h, &r);
            r.top = r.bottom - KEYS_H;
            Rectangle(dc, r.left + 8, r.top, r.right / 2 - 4, r.bottom - 8);
            Rectangle(dc, r.right / 2 + 4, r.top, r.right - 8, r.bottom - 8);
            r.right /= 2;
            DrawTextW(dc, L"READY", -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            OffsetRect(&r, r.right, 0);
            DrawTextW(dc, L"SKIP", -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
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
        Sleep(20);
    } while (GetTickCount() - t0 < ms);
}

/* Where the Axim has to be while a page shows. */
#define DOCKED L"in the dock"
#define UNDOCKED L"out of the dock, no cable in it"

static void say(const WCHAR *where, const WCHAR *s)
{
    _snwprintf(says, 299, L"RetroPane is measuring Windows Mobile. Leave the Axim alone, %s.\n\n%s", where, s);
    InvalidateRect(win, NULL, TRUE);
    UpdateWindow(win);
    pump(200);
}

/* The next tick of the clock: its count then, *at the time it came. */
static unsigned long tick(DWORD *at)
{
    unsigned long was = rtc[0], now;
    while ((now = rtc[0]) == was)
        ;
    *at = us();
    return now;
}

/* ---- light ------------------------------------------------------------ */

/* Dell's own SDK, in the ROM: it opens the light driver and hands it the
 * level; nothing else moves the light at once. 0 is well. */
typedef DWORD (*Sdk)(DWORD *);

static void light(void)
{
    HMODULE sdk = LoadLibraryW(L"AximSDK.dll");
    Sdk most = sdk ? (Sdk)GetProcAddressW(sdk, L"GetBrightnessMaxLevel") : NULL;
    Sdk get = sdk ? (Sdk)GetProcAddressW(sdk, L"GetACBrightness") : NULL;
    Sdk set = sdk ? (Sdk)GetProcAddressW(sdk, L"SetACBrightness") : NULL;
    DWORD had = 0, top = 0, v, r1, r2;
    int last = -2, steps = 0, least = 9999, d;
    if (!most || !get || !set) {
        out("# light: Dell's AximSDK.dll or its calls aren't there, error %lu", GetLastError());
        return;
    }
    r1 = most(&top);
    r2 = get(&had);
    if (r1 || r2 || top < 1 || top > 50 || had > top) {
        /* Nothing to put back exactly: not touched. */
        out("# light: its level isn't known (%lx %lx, %lu of %lu), left alone", r1, r2, had, top);
        return;
    }
    out("INFO light as found: level %lu of 0 to %lu, %d of %lu counts", had, top, duty(), pwm[2] + 1);
    for (v = 0; v <= top; v++) {
        DWORD to = v;
        r1 = set(&to);
        pump(1000);
        d = duty();
        out("INFO light level %lu: said %lx, %d of %lu counts", v, r1, d, pwm[2] + 1);
        if (!r1 && d > 0 && d != last) {
            steps++;
            if (d < least)
                least = d;
        }
        last = d;
    }
    v = had;
    r1 = set(&v);
    pump(1000);
    if (steps < 2)
        out("# light: the levels didn't move it: no figure");
    else
        out("BENCH light_steps %d levels, the dimmest %d of %lu counts", steps, least, pwm[2] + 1);
    out("INFO light put back to level %lu: said %lx, %d counts", had, r1, duty());
}

/* ---- wake ------------------------------------------------------------- */

/* pm.h and notify.h, looked up at run time. */
typedef DWORD (*SetState)(LPCWSTR, DWORD, DWORD);
#define P_ON 0x00010000u
#define P_SUSPEND 0x00200000u
#define P_FORCE 0x00001000u
typedef struct {
    DWORD size, type, event;
    WCHAR *app, *args;
    SYSTEMTIME start, end;
} Trigger;
typedef HANDLE (*SetNote)(HANDLE, Trigger *, void *);
typedef BOOL (*ClearNote)(HANDLE);
#define ALARM L"RpWmRestAlarm"

static int cmp(const void *a, const void *b)
{
    DWORD x = *(const DWORD *)a, y = *(const DWORD *)b;
    return x < y ? -1 : x > y;
}

/* This program's every page brought in and held in memory: its file is on
 * the SD card, which Windows Mobile lets go of at a sleep. */
typedef BOOL (*Lock)(LPVOID, DWORD, DWORD *, int);

/* `exe` is this program's own file: its head says where its parts lie in
 * memory. That head is never looked for in memory, where Windows Mobile need
 * not have put it. */
static int hold_code(const WCHAR *exe)
{
    static union {
        BYTE b[4096];
        DWORD aligned;
    } head;
    Lock lock = (Lock)GetProcAddressW(GetModuleHandleW(L"coredll.dll"), L"LockPages");
    HANDLE f = CreateFileW(exe, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)head.b;
    IMAGE_SECTION_HEADER *sec;
    IMAGE_NT_HEADERS *nt;
    DWORD n = 0, base, here = (DWORD)hold_code;
    int k, parts, held_parts = 0, found = 0;
    out("INFO hold: this function at %lx, LockPages %s", here, lock ? "found" : "MISSING");
    if (!lock) {
        out("# hold: Windows Mobile has no LockPages");
        return 0;
    }
    if (f == INVALID_HANDLE_VALUE) {
        out("# hold: the program's own file won't open, error %lu", GetLastError());
        return 0;
    }
    if (!ReadFile(f, head.b, sizeof head.b, &n, NULL))
        n = 0;
    CloseHandle(f);
    if (n < sizeof *dos || dos->e_magic != IMAGE_DOS_SIGNATURE || dos->e_lfanew < 0 ||
        (dos->e_lfanew & 3) || (DWORD)dos->e_lfanew + sizeof *nt > n) {
        out("# hold: the file's head isn't a program's (%lu bytes read)", n);
        return 0;
    }
    nt = (IMAGE_NT_HEADERS *)(head.b + dos->e_lfanew);
    sec = IMAGE_FIRST_SECTION(nt);
    parts = nt->FileHeader.NumberOfSections;
    if (nt->Signature != IMAGE_NT_SIGNATURE || (BYTE *)(sec + parts) > head.b + n) {
        out("# hold: the file's list of parts can't be read (%d parts)", parts);
        return 0;
    }
    /* This very function must lie where the file says code lies. */
    base = nt->OptionalHeader.ImageBase;
    for (k = 0; k < parts; k++)
        found |= (sec[k].Characteristics & IMAGE_SCN_MEM_EXECUTE) && here >= base + sec[k].VirtualAddress &&
                 here < base + sec[k].VirtualAddress + sec[k].Misc.VirtualSize;
    if (!found) {
        out("# hold: the program isn't where its file says (%lx, a function at %lx)", base, here);
        return 0;
    }
    for (k = 0; k < parts; k++) {
        DWORD at = base + sec[k].VirtualAddress, size = sec[k].Misc.VirtualSize;
        if (!size || (sec[k].Characteristics & IMAGE_SCN_MEM_DISCARDABLE))
            continue;
        out("INFO hold: part %d, %lx, %lu bytes", k, at, size);
        SetLastError(0);
        if (!lock((void *)at, size, NULL, 4 /* LOCKFLAG_READ */)) {
            out("# hold: part %d (%lx, %lu bytes) refused, error %lu", k, at, size, GetLastError());
            return 0;
        }
        held_parts++;
    }
    out("INFO hold: the program is held in memory, %d parts from %lx", held_parts, base);
    return held_parts > 0;
}

static void wake(void)
{
    HMODULE core = GetModuleHandleW(L"coredll.dll");
    SetState set = (SetState)GetProcAddressW(core, L"SetSystemPowerState");
    SetNote note = (SetNote)GetProcAddressW(core, L"CeSetUserNotificationEx");
    ClearNote clear = (ClearNote)GetProcAddressW(core, L"CeClearUserNotification");
    HANDLE rang = CreateEventW(NULL, FALSE, FALSE, ALARM);
    DWORD ran[5], lit[5];
    WCHAR page[160] = L"";
    int k, n = 0;
    if (!set || !note || !clear || !rang) {
        out("# wake: no alarm or no sleep to call");
        return;
    }
    for (k = 0; k < 5; k++) {
        Trigger t;
        SYSTEMTIME st;
        FILETIME ft;
        ULARGE_INTEGER x;
        HANDLE h;
        unsigned long alarm, c;
        DWORD back, at, r, s0;
        HDC dc;
        out("INFO wake %d of 5: begins", k + 1);
        _snwprintf(page, 159, L"Sleep %d of 5. The screen goes dark and comes back by itself. If it stays dark for a "
                   L"minute, press the power button once.", k + 1);
        say(DOCKED, page);
        pump(3000);
        memset(&t, 0, sizeof t);
        t.size = sizeof t;
        t.type = 2; /* CNT_TIME */
        t.app = L"\\\\.\\Notifications\\NamedEvents\\" ALARM;
        GetLocalTime(&st);
        SystemTimeToFileTime(&st, &ft);
        x.LowPart = ft.dwLowDateTime; x.HighPart = ft.dwHighDateTime;
        x.QuadPart += 12ull * 10000000;
        ft.dwLowDateTime = x.LowPart; ft.dwHighDateTime = x.HighPart;
        FileTimeToSystemTime(&ft, &t.start);
        t.start.wMilliseconds = 0;
        ResetEvent(rang);
        out("INFO wake %d: setting the alarm", k + 1);
        h = note(NULL, &t, NULL);
        if (!h) {
            out("# wake: the alarm wasn't set, error %lu", GetLastError());
            break;
        }
        out("INFO wake %d: alarm set, reading the clock back", k + 1);
        Sleep(500);
        /* Never asleep without a way back that is really in the clock. */
        c = rtc[0];
        alarm = rtc[1];
        if (!(rtc[2] & 4) || alarm - c < 4 || alarm - c > 20) {
            out("# wake: the clock's alarm isn't armed for it (now %lu, alarm %lu, RTSR %lx): not asleep", c, alarm,
                rtc[2]);
            clear(h);
            break;
        }
        out("INFO wake %d: going to sleep", k + 1);
        log_close();
        s0 = GetTickCount();
        r = set(NULL, P_SUSPEND, P_FORCE);
        back = us();
        set(NULL, P_ON, P_FORCE);
        dc = GetDC(win);
        SetPixel(dc, 5, 5, RGB(0, 0, 255));
        (void)GetPixel(dc, 5, 5);
        ReleaseDC(win, dc);
        while (duty() <= 0 && us() - back < 10000000)
            ;
        lit[n] = us();
        c = tick(&at);
        /* From the alarm's second to the next tick, less what is left of it. */
        ran[n] = (DWORD)((c - alarm) * 1000000 - (at - back));
        lit[n] = (DWORD)((c - alarm) * 1000000 - (at - lit[n]));
        out("INFO wake %d: sleep said %lu, asleep and back in %lu ms of its own count; running %lu us after the "
            "alarm, lit and drawn on %lu us after it",
            k + 1, r, GetTickCount() - s0, ran[n], lit[n]);
        out("INFO wake %d: clearing the alarm, then the card's log again", k + 1);
        clear(h);
        if (!log_open(30000)) {
            out("# wake: the card wasn't back in 30 s after sleep %d", k + 1);
            break;
        }
        if (c - alarm < 1 || c - alarm > 15)
            out("# wake %d: not woken by the alarm (%ld s from it): not counted", k + 1, (long)(c - alarm));
        else
            n++;
    }
    CloseHandle(rang);
    if (n >= 3) {
        qsort(lit, n, sizeof lit[0], cmp);
        out("BENCH wake %lu us, the middle of %d, from the clock's alarm to lit and drawn on", lit[n / 2], n);
    } else
        out("# wake: %d good wakes of 5: no figure", n);
}

/* ---- the parts --------------------------------------------------------- */

typedef struct {
    BYTE ACLineStatus, BatteryFlag, BatteryLifePercent, Reserved1;
    DWORD BatteryLifeTime, BatteryFullLifeTime;
    BYTE Reserved2, BackupBatteryFlag, BackupBatteryLifePercent, Reserved3;
    DWORD BackupBatteryLifeTime, BackupBatteryFullLifeTime;
    DWORD BatteryVoltage;
    LONG BatteryCurrent;
    DWORD BatteryAverageCurrent, BatteryAverageInterval, BatterymAHourConsumed, BatteryTemperature;
    DWORD BackupBatteryVoltage;
    BYTE BatteryChemistry;
} Power;
typedef DWORD (*GetPower)(Power *, DWORD, BOOL);
static GetPower get_power;

/* READY 1, SKIP or ten minutes without a tap 0. When `low` the window is only
 * as high as its words and keys need and leaves the screen's last fifth and
 * all above it free, so the rest can be used. */
static int ask(const WCHAR *s, int low)
{
    DWORD t0 = GetTickCount();
    int w = area.right - area.left, h = area.bottom - area.top, y = area.top, tall = h;
    _snwprintf(says, 299, L"%s", s);
    keys = 1;
    tap = 0;
    if (low) {
        RECT r;
        HDC dc = GetDC(win);
        int foot = GetSystemMetrics(SM_CYSCREEN) * 4 / 5;
        SetRect(&r, 0, 0, w - 2 * EDGE, 0);
        DrawTextW(dc, says, -1, &r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        ReleaseDC(win, dc);
        tall = r.bottom + 2 * EDGE + KEYS_H;
        if (tall > foot - area.top)
            tall = foot - area.top;
        y = foot - tall;
    }
    MoveWindow(win, area.left, y, w, tall, TRUE);
    SetForegroundWindow(win);
    InvalidateRect(win, NULL, TRUE);
    while (!tap && GetTickCount() - t0 < 600000)
        pump(50);
    keys = 0;
    MoveWindow(win, area.left, area.top, w, h, TRUE);
    return tap == 1;
}

static int undocked(void)
{
    Power p;
    memset(&p, 0, sizeof p);
    return get_power && get_power(&p, sizeof p, TRUE) && p.ACLineStatus == 0;
}

/* The battery meter's average over 60 s, after 15 to settle. The light goes
 * off by itself on battery (2026-12-26), so its counts stand beside it. */
static int current(const char *what, long *mean)
{
    long sum = 0;
    int k, n = 0;
    Power p;
    pump(15000);
    for (k = 0; k < 60; k++) {
        memset(&p, 0, sizeof p);
        if (get_power(&p, sizeof p, TRUE) && p.ACLineStatus == 0) {
            sum += p.BatteryCurrent;
            n++;
        }
        pump(1000);
    }
    if (n < 50) {
        out("# bt_idle %s: only %d good readings of 60", what, n);
        return 0;
    }
    *mean = sum / n;
    out("INFO bt_idle %s: %ld mA, the mean of %d; the light at %d counts", what, *mean, n, duty());
    return 1;
}

static void bt_idle(void)
{
    long off, on;
    if (!ask(L"Bluetooth and Wi-Fi OFF?\n\nThe Axim out of the dock, no cable. Then READY, and leave it alone for "
             L"75 seconds.", 1) || !undocked()) {
        out("# bt_idle: passed over, or still on power");
        return;
    }
    say(UNDOCKED, L"Bluetooth off: 75 seconds.");
    if (!current("off", &off))
        return;
    if (!ask(L"Turn Bluetooth ON, connect nothing. Keep the Axim OUT of the dock, no cable.\n\nThen READY, and leave "
             L"it alone for 75 seconds.", 1) || !undocked()) {
        out("# bt_idle: passed over, or back on power");
        return;
    }
    say(UNDOCKED, L"Bluetooth on: 75 seconds.");
    if (current("on", &on))
        out("BENCH bt_idle %ld mA more with Bluetooth on (%ld off, %ld on)", on - off, off, on);
}

static int other(const WCHAR *folder, const WCHAR *name, const WCHAR *log);

/* Whether a program lies beside this one and has no log yet. */
static int due(const WCHAR *folder, const WCHAR *name, const WCHAR *log)
{
    WCHAR p[MAX_PATH];
    _snwprintf(p, MAX_PATH, L"%s\\%s", folder, log);
    if (GetFileAttributesW(p) != 0xFFFFFFFF)
        return 0;
    _snwprintf(p, MAX_PATH, L"%s\\%s", folder, name);
    return GetFileAttributesW(p) != 0xFFFFFFFF;
}

/* What this program's log held when it was opened: a part whose figure is in
 * it isn't measured, or asked of the user, again. */
static char before[32768];

static void read_before(void)
{
    HANDLE f = CreateFileW(logpath, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    DWORD n = 0;
    if (f == INVALID_HANDLE_VALUE)
        return;
    if (!ReadFile(f, before, sizeof before - 1, &n, NULL))
        n = 0;
    before[n] = 0;
    CloseHandle(f);
}

static int have(const char *line)
{
    int there = strstr(before, line) != NULL;
    if (there)
        out("INFO %s: its figure is in the log already", line);
    return there;
}

static int his(const WCHAR *path)
{
    HMODULE core = GetModuleHandleW(L"coredll.dll");
    get_power = (GetPower)GetProcAddressW(core, L"GetSystemPowerStatusEx2");
    if (!due(path, L"rp-wmstates.exe", L"rp-wm-states.txt"))
        out("INFO states: not on the card or done already");
    else if (!ask(L"The part without you is DONE.\n\nWi-Fi and Bluetooth off, the Axim out of the dock, no cable in "
             L"it. Then READY: 3 minutes, leave it alone. The light goes off, then full.", 1))
        out("# states: passed over");
    else if (!undocked())
        out("# states: still on power, passed over");
    else if (!other(path, L"rp-wmstates.exe", L"rp-wm-states.txt"))
        return 0;
    if (!have("BENCH bt_idle"))
        bt_idle();
    if (!due(path, L"rp-wmudp.exe", L"rp-wm-udp.txt"))
        return 1;
    if (ask(L"Next: Bluetooth off again, Wi-Fi on, joined to the guest network.\n\nThen READY (2 minutes, leave it "
            L"alone). No guest network open? SKIP.", 1))
        return other(path, L"rp-wmudp.exe", L"rp-wm-udp.txt");
    out("# wifi: passed over");
    return 1;
}

/* Another of our programs beside this one, run to its end, so that one tap
 * does for all. One whose log is there already has run, or stopped the X51v
 * trying: left alone. 0 when it hasn't ended in ten minutes. */
static int other(const WCHAR *folder, const WCHAR *name, const WCHAR *log)
{
    WCHAR p[MAX_PATH];
    PROCESS_INFORMATION i;
    DWORD t0 = GetTickCount(), r;
    char k[24];
    int n;
    for (n = 0; n < 23 && name[n]; n++)
        k[n] = (char)name[n];
    k[n] = 0;
    _snwprintf(p, MAX_PATH, L"%s\\%s", folder, log);
    if (GetFileAttributesW(p) != 0xFFFFFFFF) {
        out("INFO %s: its log is there already, not run again", k);
        return 1;
    }
    _snwprintf(p, MAX_PATH, L"%s\\%s", folder, name);
    if (GetFileAttributesW(p) == 0xFFFFFFFF) {
        out("INFO %s: not beside this program, left out", k);
        return 1;
    }
    if (!CreateProcessW(p, NULL, NULL, NULL, FALSE, 0, NULL, NULL, NULL, &i)) {
        out("# %s: didn't start, error %lu", k, GetLastError());
        return 1;
    }
    if (win)
        ShowWindow(win, SW_HIDE); /* ours is over every other */
    do {
        r = WaitForSingleObject(i.hProcess, 1000);
        if (name[5] == L'u') /* rp-wmudp doesn't hold the light itself */
            SystemIdleTimerReset();
    } while (r != WAIT_OBJECT_0 && GetTickCount() - t0 < 600000);
    if (win) {
        ShowWindow(win, SW_SHOW);
        SetForegroundWindow(win);
    }
    out("INFO %s: %s after %lu ms", k, r == WAIT_OBJECT_0 ? "done" : "STILL RUNNING", GetTickCount() - t0);
    CloseHandle(i.hThread);
    CloseHandle(i.hProcess);
    Sleep(1000);
    return r == WAIT_OBJECT_0;
}

/* One that hasn't ended is never stopped by force (it may be inside Dell's
 * 3D driver) and nothing is started beside it: the visit ends here. */
static int stuck(void)
{
    out("# a program didn't end in its time: the visit ends here");
    CloseHandle(logf_);
    MessageBoxW(NULL, L"One test didn't end. That isn't your doing.\n\nPlease stop here, leave the Axim as it is "
                      L"and say so in the chat.", L"rp-wmrest", MB_OK | MB_TOPMOST);
    return 1;
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int how)
{
    WCHAR path[MAX_PATH], exe[MAX_PATH], *slash;
    WNDCLASSW wc;
    SYSTEMTIME st;
    int stays;
    (void)prev; (void)cmd; (void)how;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t_zero);
    GetModuleFileNameW(inst, path, MAX_PATH);
    wcscpy(exe, path);
    slash = wcsrchr(path, L'\\');
    if (slash)
        *slash = 0;
    _snwprintf(logpath, MAX_PATH, L"%s\\rp-wm-rest.txt", path);
    read_before();
    if (!log_open(0)) {
        MessageBoxW(NULL, L"Can't write the log next to the program.", L"rp-wmrest", MB_OK);
        return 1;
    }
    GetLocalTime(&st);
    out("# rp-wmrest run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute,
        st.wSecond);
    rtc = map_phys(0x40900000, 0x1000);
    pwm = map_phys(0x40B00000, 0x1000);
    clk = map_phys(0x41300000, 0x1000);
    if (!rtc || !pwm || !clk) {
        out("# the registers can't be mapped, error %lu", GetLastError());
        CloseHandle(logf_);
        MessageBoxW(NULL, L"The registers can't be read.", L"rp-wmrest", MB_OK);
        return 1;
    }
    /* Known before the user is asked for anything: without it, no sleep. */
    stays = hold_code(exe);
    find_area();
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"rp-wmrest";
    RegisterClassW(&wc);
    win = CreateWindowExW(WS_EX_TOPMOST, L"rp-wmrest", L"rp-wmrest", WS_POPUP | WS_VISIBLE, area.left,
                          area.top, area.right - area.left, area.bottom - area.top, NULL, NULL, inst, NULL);
    SetForegroundWindow(win);
    /* First, on a freshly started Windows Mobile. */
    if (due(path, L"rp-wmtriangles.exe", L"rp-wmtriangles.txt")) {
        say(DOCKED, L"The 3D test is running: up to 2 minutes. The screen may show nothing or stand still meanwhile. "
            L"That is the test.");
        pump(4000);
    }
    if (!other(path, L"rp-wmtriangles.exe", L"rp-wmtriangles.txt"))
        return stuck();
    if (!have("BENCH light_steps")) {
        say(DOCKED, L"The light goes dim, then bright.");
        light();
    }
    out("# the part without him done");
    if (!his(path))
        return stuck();
    /* Last of all: a sleep that goes wrong costs nothing already measured. */
    if (!stays) {
        out("# wake: the program isn't held in memory, so no sleep is asked for");
    } else {
        out("INFO wake: his READY asked for");
        if (ask(L"Your part is DONE, thank you.\n\nLast: five short sleeps. Put the Axim back in the dock, then READY "
                L"and leave it alone for 2 minutes.", 0)) {
            out("INFO wake: READY tapped");
            wake();
        } else
            out("# wake: passed over");
    }
    if (logf_ == INVALID_HANDLE_VALUE)
        log_open(60000); /* the lines held while the card was away */
    out("# done");
    log_close();
    _snwprintf(says, 299, L"ALL DONE. Thank you.\n\nPut the Axim back in the dock. This closes itself in 4 minutes. You can start "
                          L"RetroPane's loader now.");
    InvalidateRect(win, NULL, TRUE);
    pump(240000);
    DestroyWindow(win);
    return 0;
}
