/*
 * rp-wmwake: the two of Dell's figures still missing from Windows Mobile
 * (docs/drivers/clocks.toml `wake`, battery.toml), and nothing measured
 * before (docs/reports/runs/2026-12-26-wmrest-2.md):
 *
 *   wake    five sleeps ended by the clock's alarm: from the alarm to the
 *           light back and the screen drawn on
 *   full    the battery's current, still, with the light at Dell's top level
 *
 * All of it out of the dock: one state from start to end, nothing for the
 * user to do in between, no PC on the cable to wake the Axim or hold it
 * awake, and the same state the other battery figures were read in.
 *
 * It never sleeps unprotected. Windows Mobile lets go of the SD card at a
 * sleep, and this program lies on it, so every page of it is held in memory
 * first (LockPages), before the user is asked for anything. If that is
 * refused the screen says so and the program ends. The log is closed over
 * each sleep, so nothing on the card is open.
 *
 * Two alarms a sleep: the one measured and a second 50 s after it. The chip has
 * one alarm register and it holds the first, so the second helps only when
 * Windows Mobile handles the first before it is asleep. An alarm that fails
 * during the sleep leaves only the power button. Any wake that isn't the first alarm's ends the
 * sleeps.
 *
 * Every step has a line on the card before it and one after it. While the
 * card is away the lines wait in memory and go to it as soon as it is back.
 *
 * Registers: read only, all of the PXA270's own and all read on this X51v
 * under Windows Mobile on 2026-12-26 by rp-wmrest and rp-wmstates without
 * harm: the RTC's 0x40900000-C, the PWM's 0x40B00000-8 (its clock on), CKEN
 * 0x41300004; and Windows Mobile's own copy of the board's switches, RAM at
 * 0xA8001320. None of the 2700G's. Settings: the brightness on battery is
 * raised and put back; stopped in that last minute it stays bright.
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL). Its log: rp-wm-wake.txt,
 * beside it.
 *
 * Built with RP_ASLEEP it is rp-wmasleep: what Windows Mobile draws asleep,
 * as rp-power's draw run measures our standby (images/power/src/draw.rs): two
 * marks of the voltage at one load, six sleeps of ten minutes, two marks
 * more. No chip here counts charge and nothing reads the current asleep, so
 * the voltage's fall over the sleeps, less what the marks' own load took, is
 * the figure. Its log: rp-wm-asleep.txt.
 */
#define _WIN32_WCE 0x0501
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include "rp-wmhold.h"

BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);
#ifndef PAGE_PHYSICAL
#define PAGE_PHYSICAL 0x400
#endif

#ifdef RP_ASLEEP
#define SLEEPS 6
#define AHEAD_S 600
#define LOGNAME L"rp-wm-asleep.txt"
#else
#define SLEEPS 5
#define AHEAD_S 20   /* the measured alarm, from its setting */
#define LOGNAME L"rp-wm-wake.txt"
#endif
#define SECOND_S 50  /* the second alarm, after the first */

static HANDLE logf_ = INVALID_HANDLE_VALUE;
static LARGE_INTEGER freq, t_zero;
static HWND win;
static HFONT big, text;
static RECT area;
static WCHAR head_[64], body[200], left_[24], right_[24];
static int keys, tap;
static WCHAR logpath[MAX_PATH];
static char held[8000];
static DWORD held_n;

/* ---- the log ----------------------------------------------------------- */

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

static volatile unsigned long *rtc; /* RCNR, RTAR, RTSR, RTTR */
static volatile unsigned long *pwm; /* PWMCR0, PWMDCR0, PWMPCR0 */
static volatile unsigned long *clk; /* CCCR, CKEN */
static volatile unsigned long *ram; /* Windows Mobile's copy of the board's switches at + 0x320 */

/* The light's counts of 216; -1 with its clock off (not read then). */
static int duty(void)
{
    return clk[1] & 1 ? (int)(pwm[1] & 0x7FF) : -1;
}

/* ---- the screen -------------------------------------------------------- */

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    RECT r;
    GetClientRect(h, &r);
    if (m == WM_LBUTTONUP) {
        if (keys && (short)HIWORD(l) > r.bottom - 120)
            tap = !right_[0] || (short)LOWORD(l) < r.right / 2 ? 1 : 2;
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
        if (keys) {
            RECT k;
            SelectObject(dc, big);
            SetRect(&k, 12, r.bottom - 112, right_[0] ? r.right / 2 - 6 : r.right - 12, r.bottom - 12);
            Rectangle(dc, k.left, k.top, k.right, k.bottom);
            DrawTextW(dc, left_, -1, &k, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            if (right_[0]) {
                SetRect(&k, r.right / 2 + 6, r.bottom - 112, r.right - 12, r.bottom - 12);
                Rectangle(dc, k.left, k.top, k.right, k.bottom);
                DrawTextW(dc, right_, -1, &k, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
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
        Sleep(20);
    } while (GetTickCount() - t0 < ms);
}

static void page(const WCHAR *h, const WCHAR *b)
{
    _snwprintf(head_, 63, L"%s", h);
    _snwprintf(body, 199, L"%s", b);
    keys = 0;
    InvalidateRect(win, NULL, TRUE);
    UpdateWindow(win);
    pump(200);
}

/* 1 the left key, 2 the right one, 0 none in ten minutes. */
static int ask(const WCHAR *h, const WCHAR *b, const WCHAR *l, const WCHAR *r)
{
    DWORD t0 = GetTickCount();
    page(h, b);
    _snwprintf(left_, 23, L"%s", l);
    _snwprintf(right_, 23, L"%s", r);
    tap = 0;
    keys = 1;
    SetForegroundWindow(win);
    InvalidateRect(win, NULL, TRUE);
    while (!tap && GetTickCount() - t0 < 600000)
        pump(50);
    keys = 0;
    return tap;
}

/* ---- held in memory ---------------------------------------------------- */

typedef BOOL (*Lock)(LPVOID, DWORD, DWORD *, int);

static int hold(const WCHAR *exe)
{
    static unsigned char b[HEAD_BYTES];
    static Part part[MOST_PARTS];
    const char *why = "";
    Lock lock = (Lock)GetProcAddressW(GetModuleHandleW(L"coredll.dll"), L"LockPages");
    HANDLE f;
    DWORD n = 0;
    int k, parts;
    out("INFO hold: begins, a function of the program at %lx", (DWORD)hold);
    if (!lock) {
        out("# hold: Windows Mobile has no LockPages");
        return 0;
    }
    f = CreateFileW(exe, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE || !ReadFile(f, b, sizeof b, &n, NULL)) {
        out("# hold: the program's own file can't be read, error %lu", GetLastError());
        if (f != INVALID_HANDLE_VALUE)
            CloseHandle(f);
        return 0;
    }
    CloseHandle(f);
    parts = parts_of(b, n, (DWORD)hold, part, &why);
    if (!parts) {
        out("# hold: %s (%lu bytes read)", why, n);
        return 0;
    }
    for (k = 0; k < parts; k++) {
        out("INFO hold: part %d of %d, %x, %u bytes", k + 1, parts, part[k].at, part[k].size);
        SetLastError(0);
        if (!lock((void *)part[k].at, part[k].size, NULL, 4 /* LOCKFLAG_READ */)) {
            out("# hold: part %d refused, error %lu", k + 1, GetLastError());
            return 0;
        }
    }
    out("INFO hold: done, the whole program is held in memory");
    return 1;
}

/* ---- the battery -------------------------------------------------------- */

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

static int power(Power *p)
{
    memset(p, 0, sizeof *p);
    return get_power && get_power(p, sizeof *p, TRUE);
}

/* pm.h, looked up at run time: the light held on by name (POWER_NAME 1). */
typedef HANDLE (*SetReq)(PVOID, int, ULONG, PVOID, ULONG);
typedef DWORD (*ReleaseReq)(HANDLE);
static SetReq set_req;
static ReleaseReq release_req;
static HANDLE light_held;

static void light_hold(void)
{
    if (!light_held && set_req)
        light_held = set_req(L"BKL1:", 0 /* D0, on */, 1, NULL, 0);
}

static void light_release(void)
{
    if (light_held && release_req)
        release_req(light_held);
    light_held = NULL;
}

/* ---- wake --------------------------------------------------------------- */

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
static SetState set_state;
static SetNote set_note;
static ClearNote clear_note;

static int cmp(const void *a, const void *b)
{
    DWORD x = *(const DWORD *)a, y = *(const DWORD *)b;
    return x < y ? -1 : x > y;
}

static HANDLE alarm_in(DWORD seconds, WCHAR *event)
{
    Trigger t;
    SYSTEMTIME st;
    FILETIME ft;
    ULARGE_INTEGER x;
    memset(&t, 0, sizeof t);
    t.size = sizeof t;
    t.type = 2; /* CNT_TIME */
    t.app = event;
    GetLocalTime(&st);
    SystemTimeToFileTime(&st, &ft);
    x.LowPart = ft.dwLowDateTime;
    x.HighPart = ft.dwHighDateTime;
    x.QuadPart += (ULONGLONG)seconds * 10000000;
    ft.dwLowDateTime = x.LowPart;
    ft.dwHighDateTime = x.HighPart;
    FileTimeToSystemTime(&ft, &t.start);
    t.start.wMilliseconds = 0;
    return set_note(NULL, &t, NULL);
}

/* The clock's next tick: its count then, *at the time it came. 0 when none
 * comes in three seconds. */
static int tick(unsigned long *count, DWORD *at)
{
    unsigned long was = rtc[0];
    DWORD t0 = GetTickCount();
    while ((*count = rtc[0]) == was)
        if (GetTickCount() - t0 > 3000)
            return 0;
    *at = us();
    return 1;
}

/* One sleep. 1: woken by its alarm, *ran and *lit in us from it. 0: none
 * made, or woken by something else: no more of them. */
static int one_sleep(int k, DWORD *ran, DWORD *lit)
{
    HANDLE first, second = NULL;
    unsigned long before, alarm, now, c = 0;
    DWORD said, back, light_at = 0, at = 0, t0, ticked;
    int lit_up = 0, by_alarm, slept, ticks, fits;
    HDC dc;
    out("INFO sleep %d: setting two alarms, %d s and %d s from now", k, AHEAD_S, AHEAD_S + SECOND_S);
    first = alarm_in(AHEAD_S, L"\\\\.\\Notifications\\NamedEvents\\RpWmWake1");
    if (first)
        second = alarm_in(AHEAD_S + SECOND_S, L"\\\\.\\Notifications\\NamedEvents\\RpWmWake2");
    out("INFO sleep %d: alarms %s and %s, error %lu", k, first ? "set" : "NOT set", second ? "set" : "NOT set",
        GetLastError());
    Sleep(500);
    /* Never asleep without a way back that is really in the clock. */
    before = rtc[0];
    alarm = rtc[1];
    fits = (rtc[2] & 4) && alarm - before >= AHEAD_S - 8 && alarm - before <= AHEAD_S + 2;
    out("INFO sleep %d: the clock reads %lu, its alarm %lu, RTSR %lx: %s", k, before, alarm, rtc[2],
        fits ? "armed" : "NOT armed");
    if (!first || !second || !fits) {
        out("# sleep %d: no sure way back, so not asleep", k);
        if (first)
            clear_note(first);
        if (second)
            clear_note(second);
        return 0;
    }
    light_release();
    out("INFO sleep %d: letting go of the card and going to sleep", k);
    log_close();
    t0 = GetTickCount();
    said = set_state(NULL, P_SUSPEND, P_FORCE);
    /* Should the call come back before the sleep, the sleep falls in here:
     * on to the alarm, or to a sleep that something else ended before it (the
     * clock then ran seconds that Windows Mobile didn't count). */
    while ((long)(rtc[0] - alarm) < 0 && (rtc[0] - before) * 1000 <= GetTickCount() - t0 + 3000 &&
           GetTickCount() - t0 < (AHEAD_S + 10) * 1000)
        ;
    back = us();
    now = rtc[0];
    ticked = GetTickCount() - t0;
    set_state(NULL, P_ON, P_FORCE);
    light_hold();
    dc = GetDC(win);
    SetPixel(dc, 5, 5, RGB(0, 0, 255));
    (void)GetPixel(dc, 5, 5);
    ReleaseDC(win, dc);
    while (!(lit_up = duty() > 0) && us() - back < 10000000)
        ;
    light_at = us();
    ticks = tick(&c, &at);
    slept = (now - before) * 1000 > ticked + 3000;
    by_alarm = (long)(now - alarm) >= 0 && now - alarm <= 15;
    out("INFO sleep %d: awake. The call said %lu; the clock at %lu, %ld s from the alarm; %lu ms counted awake; "
        "%s; the light %s", k, said, now, (long)(now - alarm), ticked, slept ? "slept" : "NOT SEEN TO SLEEP",
        lit_up ? "on" : "NOT on");
    if (ticks) {
        /* From the alarm's second to the tick, less what is left of it. */
        *ran = (DWORD)((c - alarm) * 1000000 - (at - back));
        *lit = (DWORD)((c - alarm) * 1000000 - (at - light_at));
        out("INFO sleep %d: running %lu us after the alarm, lit and drawn on %lu us after it", k, *ran, *lit);
    }
    clear_note(first);
    clear_note(second);
    out("INFO sleep %d: alarms cleared, the card's log opened again", k);
    if (!log_open(30000)) {
        out("# sleep %d: the card wasn't back in 30 s", k);
        return 0;
    }
    out("INFO sleep %d: the card is back, %lu ms after the wake", k, (us() - back) / 1000);
    if (!by_alarm || !ticks || !lit_up || !slept) {
        out("# sleep %d: not counted (%s)", k,
            !by_alarm ? "not its alarm's wake" : !slept ? "no sleep seen" : !lit_up ? "no light in 10 s" : "no tick");
        return 0;
    }
    return 1;
}

static void sleeps(void)
{
    DWORD ran[SLEEPS], lit[SLEEPS];
    WCHAR h[32];
    int n;
    for (n = 0; n < SLEEPS; n++) {
        _snwprintf(h, 31, L"Sleep %d of %d", n + 1, SLEEPS);
        page(h, L"Hands off.\n\nThe screen goes dark and comes back by itself.\n\nDark for 2 minutes? Press the power "
                L"button once.");
        pump(3000);
        if (!one_sleep(n + 1, &ran[n], &lit[n]))
            break;
    }
    if (n >= 3) {
        qsort(ran, n, sizeof ran[0], cmp);
        qsort(lit, n, sizeof lit[0], cmp);
        out("BENCH wake %lu us, the middle of %d (%lu to %lu), from the clock's alarm to lit and drawn on; the "
            "program ran at %lu", lit[n / 2], n, lit[0], lit[n - 1], ran[n / 2]);
    } else
        out("# wake: %d good sleeps of %d: no figure", n, SLEEPS);
}

#ifdef RP_ASLEEP
/* `secs` awake, lit and untouched, the current counted; the voltage's mean
 * over the last 40 s is the mark (the driver reads it every few seconds). */
static void mark(const char *name, DWORD secs)
{
    DWORD t0 = GetTickCount(), n = 0, vn = 0, mv = 0;
    long ma = 0, lo = 0x7FFFFFFF, hi = 0;
    unsigned long from = rtc[0];
    int on = duty();
    Power p;
    memset(&p, 0, sizeof p);
    while (GetTickCount() - t0 < secs * 1000) {
        pump(1000);
        if (!power(&p) || p.ACLineStatus != 0)
            continue;
        ma += p.BatteryCurrent < 0 ? -p.BatteryCurrent : p.BatteryCurrent;
        n++;
        if (GetTickCount() - t0 + 40000 >= secs * 1000) {
            long v = (long)p.BatteryVoltage;
            mv += v;
            vn++;
            lo = v < lo ? v : lo;
            hi = v > hi ? v : hi;
        }
    }
    out("MARK %s: %lu s by the clock, current sum %ld mA of %lu readings, voltage sum %lu mV of %lu (%ld to %ld), "
        "%ld tenths of a degree, the light at %d then %d counts", name, rtc[0] - from, ma, n, mv, vn, lo, hi,
        (long)p.BatteryTemperature, on, duty());
}

static void asleep(void)
{
    DWORD ran, lit;
    unsigned long from;
    int n, good = 0;
    page(L"Measuring", L"Hands off. Out of the dock.\n\nAbout 85 minutes in all. The screen goes dark for ten minutes "
         L"at a time, six times, and comes back by itself.");
    mark("A", 420);
    mark("B", 240);
    from = rtc[0];
    for (n = 0; n < SLEEPS; n++)
        if (one_sleep(n + 1, &ran, &lit))
            good++;
        else
            break;
    out("INFO asleep: %d good sleeps of %d, %lu s from B's end", good, SLEEPS, rtc[0] - from);
    light_hold();
    page(L"Nearly done", L"Hands off, 8 more minutes.");
    mark("C", 240);
    mark("D", 240);
}
#endif

/* ---- full light --------------------------------------------------------- */

typedef DWORD (*Sdk)(DWORD *); /* Dell's own, in the ROM; 0 is well */

static void full_light(void)
{
    HMODULE sdk = LoadLibraryW(L"AximSDK.dll");
    Sdk most = sdk ? (Sdk)GetProcAddressW(sdk, L"GetBrightnessMaxLevel") : NULL;
    Sdk get = sdk ? (Sdk)GetProcAddressW(sdk, L"GetBatteryBrightness") : NULL;
    Sdk set = sdk ? (Sdk)GetProcAddressW(sdk, L"SetBatteryBrightness") : NULL;
    DWORD had = 0, top = 0, v, r1, r2;
    long sum = 0, lo = 0x7FFFFFFF, hi = -0x7FFFFFFF;
    int k, n = 0, d, was;
    Power p;
    if (!most || !get || !set) {
        out("# full: Dell's AximSDK.dll or its calls aren't there, error %lu", GetLastError());
        return;
    }
    r1 = most(&top);
    r2 = get(&had);
    was = duty();
    out("INFO full: the light as found: level %lu of 0 to %lu, %d of %lu counts (%lx %lx)", had, top, was, pwm[2] + 1,
        r1, r2);
    if (r1 || r2 || top < 1 || top > 50 || had > top) {
        out("# full: its level isn't known, so it is left alone");
        return;
    }
    v = top;
    out("INFO full: asking for level %lu", top);
    r1 = set(&v);
    pump(20000); /* the gauge shows the state before for up to 14 s */
    d = duty();
    out("INFO full: said %lx, the light at %d counts", r1, d);
    for (k = 0; k < 30; k++) {
        if (power(&p) && p.ACLineStatus == 0) {
            long c = p.BatteryCurrent < 0 ? -p.BatteryCurrent : p.BatteryCurrent;
            sum += c;
            lo = c < lo ? c : lo;
            hi = c > hi ? c : hi;
            n++;
        }
        pump(1000);
    }
    out("INFO full: %d good readings, the light at %d counts after them", n, duty());
    if (n < 25)
        out("# full: too few readings: no figure");
    else if (r1 || d != duty() || d <= was)
        out("# full: %ld mA, but the light didn't rise and stay (%d counts before): no figure for full", sum / n, was);
    else
        out("BENCH full_light %ld mA still, low %ld, high %ld, the light at %d of %lu counts", sum / n, lo, hi, d,
            pwm[2] + 1);
    out("INFO full: putting the light back to level %lu", had);
    v = had;
    r1 = set(&v);
    pump(1000);
    out("INFO full: said %lx, the light at %d counts", r1, duty());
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

static void the_end(const WCHAR *h, const WCHAR *b)
{
    out("INFO end: the last page");
    if (logf_ == INVALID_HANDLE_VALUE)
        log_open(60000);
    out("# done");
    light_release();
    if (logf_ == INVALID_HANDLE_VALUE) {
        h = L"The card didn't come back";
        b = L"Not your doing. Leave the card in and the Axim as it is.\n\nPlease say so in the chat.";
    }
    log_close();
    ask(h, b, L"CLOSE", L"");
    DestroyWindow(win);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int how)
{
    WCHAR path[MAX_PATH], *slash;
    HMODULE core = GetModuleHandleW(L"coredll.dll");
    WNDCLASSW wc;
    SYSTEMTIME st;
    Power p;
    int k, got;
    (void)prev; (void)cmd; (void)how;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t_zero);
    GetModuleFileNameW(NULL, path, MAX_PATH);
    _snwprintf(logpath, MAX_PATH, L"%s", path);
    slash = wcsrchr(logpath, L'\\');
    if (slash && slash - logpath < MAX_PATH - 20)
        wcscpy(slash + 1, LOGNAME);
    looks();
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"rp-wmwake";
    RegisterClassW(&wc);
    win = CreateWindowExW(WS_EX_TOPMOST, L"rp-wmwake", L"rp-wmwake", WS_POPUP | WS_VISIBLE, area.left, area.top,
                          area.right - area.left, area.bottom - area.top, NULL, NULL, inst, NULL);
    SetForegroundWindow(win);
    page(L"Getting ready", L"A few seconds.");
    if (!log_open(0)) {
        ask(L"It can't start", L"The log can't be written to the card. Nothing was measured.\n\nPlease say so in the "
            L"chat.", L"CLOSE", L"");
        return 1;
    }
    GetLocalTime(&st);
    out("# rp-wmwake run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute,
        st.wSecond);
    get_power = (GetPower)GetProcAddressW(core, L"GetSystemPowerStatusEx2");
    set_state = (SetState)GetProcAddressW(core, L"SetSystemPowerState");
    set_note = (SetNote)(void *)GetProcAddressW(core, L"CeSetUserNotificationEx");
    clear_note = (ClearNote)GetProcAddressW(core, L"CeClearUserNotification");
    set_req = (SetReq)(void *)GetProcAddressW(core, L"SetPowerRequirement");
    release_req = (ReleaseReq)GetProcAddressW(core, L"ReleasePowerRequirement");
    rtc = map_page(0x40900000);
    pwm = map_page(0x40B00000);
    clk = map_page(0x41300000);
    ram = map_page(0xA8001000);
    if (!get_power || !set_state || !set_note || !clear_note || !set_req || !release_req || !rtc || !pwm || !clk ||
        !ram) {
        out("# a call or a register isn't there: nothing measured");
        the_end(L"It can't be measured", L"Nothing was done to the Axim.\n\nPlease say so in the chat.");
        return 1;
    }
    if (!hold(path)) {
        the_end(L"It can't be measured", L"The program couldn't be kept in memory, so it did NOT put the Axim to "
                L"sleep.\n\nPlease say so in the chat.");
        return 1;
    }
    for (k = 0;; k++) {
        out("INFO start: asked for, out of the dock");
        got = ask(k ? L"Still on power" : L"Take it out of the dock",
                  k ? L"Take the Axim out of the dock. No cable in it.\n\nThen tap START."
                    : L"No cable in it. It stays out until the end, about "
#ifdef RP_ASLEEP
                      L"85"
#else
                      L"4"
#endif
                      L" minutes.\n\nThen tap START and put it down.",
                  L"START", L"STOP");
        if (got != 1) {
            out("# start: %s", got ? "he tapped STOP" : "no tap in ten minutes");
            the_end(L"Stopped", L"Nothing was measured.");
            return 1;
        }
        if (power(&p) && p.ACLineStatus == 0)
            break;
        out("INFO start: still on power (%u)", p.ACLineStatus);
    }
    out("INFO start: START tapped; battery %u%%, %lu mV", p.BatteryLifePercent, p.BatteryVoltage);
    {
        volatile unsigned long *s = ram + 0x320 / 4;
        int radio = (s[1] & 0x2008) || (s[4] & 0xC);
        out("INFO start: board 10=%04lx 16=%04lx 18=%04lx 1c=%04lx: Wi-Fi %s, Bluetooth %s", s[1], s[4], s[5], s[7],
            (s[1] & 0x2008) || (s[4] & 4) ? "ON" : "off", s[4] & 8 ? "ON" : "off");
        if (radio) {
            the_end(L"Wi-Fi or Bluetooth is on", L"Turn both off, then open this program again.\n\nNothing was measured.");
            return 1;
        }
    }
#ifdef RP_ASLEEP
    if (p.BatteryLifePercent < 60)
        p.BatteryLifePercent = 0;
#endif
    if (p.BatteryLifePercent < 20 || p.BatteryLifePercent > 100) {
        out("# start: the battery is too low (under 20%%, 60%% for the long one) or not known: not asleep on it");
        the_end(L"Battery too low", L"Nothing was measured. Put the Axim in the dock to charge.");
        return 1;
    }
    light_hold();
#ifdef RP_ASLEEP
    (void)sleeps;
    (void)full_light;
    asleep();
    the_end(L"ALL DONE", L"Thank you.\n\nPut the Axim back in the dock.");
    return 0;
#endif
    out("INFO wake: begins");
    sleeps();
    out("INFO full: begins");
    light_hold();
    page(L"Last part: full light", L"Hands off, 1 minute.\n\nThe light goes to full, then back.");
    full_light();
    the_end(L"ALL DONE", L"Thank you.\n\nPut the Axim back in the dock.");
    return 0;
}
