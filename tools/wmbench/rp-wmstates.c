/*
 * rp-wmstates: Windows Mobile's battery current in the states RetroPane's
 * rp-power measures (R659: battery life at least as good as Windows
 * Mobile's, state by state), on battery, untouched:
 *
 *   1. idle: the screen on and still, the backlight as Windows Mobile has
 *      it, this program in Sleep (Windows Mobile's kernel idles the core);
 *   2. busy: the same with this program spinning;
 *   3. the backlight off (SetPowerRequirement on BKL1: at D4), idle;
 *   4. the backlight full (D0), idle;
 *   5. as found again.
 *
 * Each state 30 s, the battery's current (GetSystemPowerStatusEx2, the
 * figure Windows Mobile's own gauge gives) read every second; per state
 * the mean of the last 15 readings, the low and the high. Wi-Fi, Bluetooth
 * and sound are as the owner left them (Wi-Fi off for the no Wi-Fi
 * figure). The backlight timer: the program holds the backlight's
 * requirement while it runs, and releases it at the end.
 *
 * At the end of each state, read only, what explains the figure: the
 * clocks (CCCR, CCSR, CKEN), the core voltage's pins, the light's PWM (while
 * its clock is on) and Windows Mobile's own copy of the board's switches
 * (ten slots, docs/hw/cpld.md): 2026-12-25, its 50 mA had none of them.
 *
 * And with every reading of the current, first thing after the wake: the
 * clock (CCSR, CCCR) and the voltage pins, counted per state. Dell's speed
 * control looks every ~250 ms and moves a step at a time, so one look at a
 * state's end says only where it was at that moment. The readings are
 * 1,040 ms apart, not 1,000: four of its periods exactly would look at the
 * same point of it each time.
 *
 * A state's lines stay in memory and are written once it is over, so the
 * card rests while the current is read (until 2026-12-25 every line went to
 * the card at once, the 50 mA reading too; the log says which way it is).
 *
 * How the owner runs it: out of the dock altogether. The USB link may hold
 * the speed up by itself, and the log can't tell.
 *
 * The window keeps below Windows Mobile's top bar, which until 2026-12-26 lay
 * over its first line, and every page says where the Axim has to be.
 *
 * Nothing is written to any hardware register. No code or data from
 * Windows Mobile is copied (docs/CLEANROOM.md). The log, rp-wm-states.txt,
 * is written next to the program (its own folder on the card: the card is
 * shared).
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 * */

#include <windows.h>
#include <stdio.h>
#include <string.h>

BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);

typedef struct {
    BYTE ACLineStatus, BatteryFlag, BatteryLifePercent, Reserved1;
    DWORD BatteryLifeTime, BatteryFullLifeTime;
    BYTE Reserved2, BackupBatteryFlag, BackupBatteryLifePercent, Reserved3;
    DWORD BackupBatteryLifeTime, BackupBatteryFullLifeTime;
    DWORD BatteryVoltage;          /* mV */
    LONG BatteryCurrent;           /* mA */
    DWORD BatteryAverageCurrent;   /* mA */
    DWORD BatteryAverageInterval;
    DWORD BatterymAHourConsumed;
    DWORD BatteryTemperature;
    DWORD BackupBatteryVoltage;
    BYTE BatteryChemistry;
} PowerEx2;
typedef DWORD (*GetPowerEx2)(PowerEx2 *, DWORD, BOOL);
/* pm.h's SetPowerRequirement / ReleasePowerRequirement, looked up at run
 * time (D0 = 0 full on, D4 = 4 off; POWER_NAME = 1). */
typedef HANDLE (*SetReq)(PVOID, int, ULONG, PVOID, ULONG);
typedef DWORD (*ReleaseReq)(HANDLE);

static FILE *logf_;
static GetPowerEx2 get_power;
static HWND win;
static wchar_t status[256] = L"rp-wmstates: starting";
static volatile unsigned long spin_sink;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        RECT r;
        HDC dc = BeginPaint(h, &ps);
        GetClientRect(h, &r);
        r.left += 8; r.top += 8; r.right -= 8;
        DrawTextW(dc, status, -1, &r, DT_WORDBREAK);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

#define ALONE L"\n\nOut of the dock, no cable in it. Leave the Axim alone."

static void show(const wchar_t *text)
{
    wcsncpy(status, text, 255);
    status[255] = 0;
    if (win) {
        InvalidateRect(win, NULL, TRUE);
        UpdateWindow(win);
    }
}

static void pump(void)
{
    MSG msg;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

/* The lines kept since the last flush_log. */
static char kept[16384];
static size_t kept_n;

/* The lines kept, onto the card. */
static void flush_log(void)
{
    fwrite(kept, 1, kept_n, logf_);
    fflush(logf_);
    kept_n = 0;
}

/* A line for the log, kept in memory until flush_log. */
static void out(const char *fmt, ...)
{
    char line[512];
    size_t n;
    va_list a;
    va_start(a, fmt);
    n = _vsnprintf(line, sizeof line - 1, fmt, a);
    va_end(a);
    if (n > sizeof line - 1) /* cut, or refused (negative) */
        n = sizeof line - 1;
    line[n] = '\n';
    n++;
    if (kept_n + n > sizeof kept)
        flush_log(); /* never lost; a state's lines take a third of it */
    memcpy(kept + kept_n, line, n);
    kept_n += n;
}

static long current_ma(void)
{
    PowerEx2 p;
    memset(&p, 0, sizeof p);
    if (!get_power || !get_power(&p, sizeof p, TRUE))
        return -1;
    return p.BatteryCurrent;
}

/* A page of physical memory, read-only and uncached; NULL if refused. */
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

static volatile unsigned long *clk, *gpio, *pwm, *ram;

/* The blocks read, mapped once, before the first state. */
static void map_all(void)
{
    clk = map_page(0x41300000UL);
    gpio = map_page(0x40E00000UL);
    pwm = map_page(0x40B00000UL);
    ram = map_page(0xA8001000UL);
    out("# clocks %s, pins %s", clk ? "mapped" : "REFUSED", gpio ? "mapped" : "REFUSED");
}

/* The clock and the voltage pins at one moment, and how many of a state's
 * readings found them so. */
typedef struct {
    unsigned long ccsr, cccr, pins;
    int n;
} Speed;
#define SPEEDS 30
static Speed speeds[SPEEDS];
static int speeds_n;

static void look_at_speed(void)
{
    Speed s;
    int i;
    if (!clk || !gpio)
        return;
    s.ccsr = clk[3];
    s.cccr = clk[0];
    /* GPIO38, 4, 3 as one number, as Dell's code has them */
    s.pins = (gpio[1] >> 6 & 1) << 2 | (gpio[0] >> 4 & 1) << 1 | (gpio[0] >> 3 & 1);
    s.n = 1;
    for (i = 0; i < speeds_n; i++) {
        if (speeds[i].ccsr == s.ccsr && speeds[i].cccr == s.cccr && speeds[i].pins == s.pins) {
            speeds[i].n++;
            return;
        }
    }
    if (speeds_n < SPEEDS)
        speeds[speeds_n++] = s;
}

/* The state's speeds, each with its count. CCSR says the PLL's settings in
 * use: L (bits 4-0) and 2N (bits 9-7). Whether turbo is on isn't in it, so
 * both speeds are given. */
static void say_speeds(const char *name)
{
    int i, all = 0;
    for (i = 0; i < speeds_n; i++)
        all += speeds[i].n;
    for (i = 0; i < speeds_n; i++) {
        unsigned long l = speeds[i].ccsr & 31, n2 = speeds[i].ccsr >> 7 & 7;
        out("SPEED %s: %d of %d readings: run %lu MHz, turbo %lu MHz, voltage pins %lu%lu%lu (CCSR %08lx CCCR %08lx)",
            name, speeds[i].n, all, 13 * l, 13 * l * n2 / 2, speeds[i].pins >> 2 & 1,
            speeds[i].pins >> 1 & 1, speeds[i].pins & 1, speeds[i].ccsr, speeds[i].cccr);
    }
}

/* The registers behind a state's figure. A block without its clock is not
 * read. */
static void registers(const char *name)
{
    if (clk)
        out("%s: CCCR %08lx CCSR %08lx CKEN %08lx", name, clk[0], clk[3], clk[1]);
    if (gpio)
        out("%s: voltage pins GPIO38 %lu GPIO4 %lu GPIO3 %lu; GPLR %08lx %08lx %08lx %08lx", name,
            gpio[1] >> 6 & 1, gpio[0] >> 4 & 1, gpio[0] >> 3 & 1, gpio[0], gpio[1], gpio[2],
            gpio[0x100 / 4]);
    if (clk && pwm && (clk[1] & 1))
        out("%s: light PWM control %lx duty %lx period %lx", name, pwm[0], pwm[1], pwm[2]);
    if (ram) {
        volatile unsigned long *s = ram + 0x320 / 4;
        out("%s: board 02=%04lx 10=%04lx 12=%04lx 14=%04lx 16=%04lx 18=%04lx 1a=%04lx 1c=%04lx 1e=%04lx 08=%04lx",
            name, s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9]);
    }
}

/* Between two readings (why not 1,000: the top of this file). */
#define STEP_MS 1040

/* One state, 31 s: a reading a second, idle (Sleep) or busy (a spin);
 * the mean, low and high of the last 15. The gauge updates about every
 * 10 s and its first update in a state still shows the state before
 * (the X51v's run, 2026-12-09), so the first 15 s are left out. The idle
 * timer is reset each second: without it Windows Mobile's battery
 * timeout put the device to sleep mid-run. */
static void state(const char *name, int busy)
{
    long r[30], sum = 0, lo = 0x7FFFFFFF, hi = -0x7FFFFFFF;
    int i, n = 0;
    speeds_n = 0;
    for (i = 0; i < 30; i++) {
        DWORD t0 = GetTickCount();
        SystemIdleTimerReset();
        pump();
        if (busy) {
            while (GetTickCount() - t0 < STEP_MS)
                spin_sink++;
        } else {
            Sleep(STEP_MS);
        }
        look_at_speed();
        r[i] = current_ma();
        out("%s %d: %ld mA", name, i + 1, r[i]);
    }
    for (i = 15; i < 30; i++) {
        long v = r[i] < 0 ? -r[i] : r[i];
        sum += v;
        if (v < lo) lo = v;
        if (v > hi) hi = v;
        n++;
    }
    registers(name);
    say_speeds(name);
    out("STATE %s: mean %ld mA, low %ld, high %ld (last %d readings)", name, sum / n, lo, hi, n);
    flush_log();
}

int WINAPI WinMain(HINSTANCE h, HINSTANCE p, LPWSTR cmd, int show_)
{
    wchar_t wpath[MAX_PATH];
    char path[MAX_PATH];
    char *slash;
    HMODULE core;
    SetReq set_req = NULL;
    ReleaseReq release_req = NULL;
    HANDLE req;
    WNDCLASSW wc;
    PowerEx2 pw;
    RECT area;
    int tall = GetSystemMetrics(SM_CYSCREEN);
    (void)p; (void)cmd;

    if (!SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0) || area.right <= area.left || area.bottom <= area.top)
        SetRect(&area, 0, 0, GetSystemMetrics(SM_CXSCREEN), tall);
    if (area.top < tall * 26 / 320) /* the top bar's height */
        area.top = tall * 26 / 320;

    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = h;
    wc.hbrBackground = (HBRUSH)GetStockObject(WHITE_BRUSH);
    wc.lpszClassName = L"rpwmstates";
    RegisterClassW(&wc);
    win = CreateWindowW(L"rpwmstates", L"rp-wmstates", WS_POPUP | WS_VISIBLE, area.left, area.top,
                        area.right - area.left, area.bottom - area.top,
                        NULL, NULL, h, NULL);
    ShowWindow(win, show_);

    GetModuleFileNameW(NULL, wpath, MAX_PATH);
    WideCharToMultiByte(CP_ACP, 0, wpath, -1, path, MAX_PATH, NULL, NULL);
    slash = strrchr(path, '\\');
    strcpy(slash ? slash + 1 : path, "rp-wm-states.txt");
    logf_ = fopen(path, "w");
    if (!logf_)
        return 1;
    out("# rp-wmstates (R659): Windows Mobile's battery current per state, beside rp-power's");
    out("# logging: each state's lines kept in memory and written after it (until 2026-12-25: every line to the card at once)");
    core = LoadLibraryW(L"coredll.dll");
    if (core) {
        get_power = (GetPowerEx2)GetProcAddressW(core, L"GetSystemPowerStatusEx2");
        set_req = (SetReq)GetProcAddressW(core, L"SetPowerRequirement");
        release_req = (ReleaseReq)GetProcAddressW(core, L"ReleasePowerRequirement");
    }
    out("# GetSystemPowerStatusEx2 %s, SetPowerRequirement %s", get_power ? "found" : "MISSING",
        set_req ? "found" : "MISSING");
    memset(&pw, 0, sizeof pw);
    if (get_power && get_power(&pw, sizeof pw, TRUE))
        out("# battery %u%%, %lu mV, AC %u", pw.BatteryLifePercent, pw.BatteryVoltage,
            pw.ACLineStatus);
    if (pw.ACLineStatus == 1) {
        show(L"rp-wmstates: STOPPED - on the dock's power.\n\nTake the Axim out of the dock, then run it again.");
        out("# on AC power: stopped");
        flush_log();
        fclose(logf_);
        Sleep(15000);
        return 1;
    }

    map_all();
    flush_log();

    /* the backlight held on as found while it runs (its timer would turn
     * it off mid-state) */
    req = set_req ? set_req(L"BKL1:", 1 /* D1: on, as found */, 1, NULL, 0) : NULL;
    show(L"rp-wmstates: step 1 of 5: idle, as found (30 s)" ALONE);
    state("idle", 0);
    show(L"rp-wmstates: step 2 of 5: busy, the processor flat out (30 s)" ALONE);
    state("busy", 1);
    if (set_req) {
        HANDLE off;
        if (req && release_req) release_req(req);
        off = set_req(L"BKL1:", 4 /* D4: off */, 1, NULL, 0);
        show(L"rp-wmstates: step 3 of 5: the backlight off (30 s)" ALONE);
        state("backlight-off", 0);
        if (off && release_req) release_req(off);
        req = set_req(L"BKL1:", 0 /* D0: full */, 1, NULL, 0);
        show(L"rp-wmstates: step 4 of 5: the backlight full (30 s)" ALONE);
        state("backlight-full", 0);
        if (req && release_req) release_req(req);
        req = set_req(L"BKL1:", 1, 1, NULL, 0);
    }
    show(L"rp-wmstates: step 5 of 5: as found again (30 s)" ALONE);
    state("idle-again", 0);
    if (req && release_req) release_req(req);
    out("# done");
    flush_log();
    fclose(logf_);
    show(L"rp-wmstates: DONE.\n\nYou can put the Axim back in the dock. The log is rp-wm-states.txt beside the program.");
    Sleep(10000);
    return 0;
}
