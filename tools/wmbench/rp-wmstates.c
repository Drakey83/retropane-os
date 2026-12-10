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
 * and sound are as the owner left them (Wi-Fi off for the "no Wi-Fi"
 * figure). The backlight timer: the program holds the backlight's
 * requirement while it runs, and releases it at the end.
 *
 * Nothing is written to any hardware register. No code or data from
 * Windows Mobile is copied (docs/CLEANROOM.md). The log, rp-wm-states.txt,
 * is written next to the program (its own folder on the card: the card is
 * shared).
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 */

#include <windows.h>
#include <stdio.h>
#include <string.h>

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

static void out(const char *fmt, ...)
{
    va_list a;
    va_start(a, fmt);
    vfprintf(logf_, fmt, a);
    va_end(a);
    fputc('\n', logf_);
    fflush(logf_);
}

static long current_ma(void)
{
    PowerEx2 p;
    memset(&p, 0, sizeof p);
    if (!get_power || !get_power(&p, sizeof p, TRUE))
        return -1;
    return p.BatteryCurrent;
}

/* One state, 30 s: a reading a second, idle (Sleep) or busy (a spin);
 * the mean, low and high of the last 15. The gauge updates about every
 * 10 s and its first update in a state still shows the state before
 * (the X51v's run, 2026-12-09), so the first 15 s are left out. The idle
 * timer is reset each second: without it Windows Mobile's battery
 * timeout put the device to sleep mid-run. */
static void state(const char *name, int busy)
{
    long r[30], sum = 0, lo = 0x7FFFFFFF, hi = -0x7FFFFFFF;
    int i, n = 0;
    for (i = 0; i < 30; i++) {
        DWORD t0 = GetTickCount();
        SystemIdleTimerReset();
        pump();
        if (busy) {
            while (GetTickCount() - t0 < 1000)
                spin_sink++;
        } else {
            Sleep(1000);
        }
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
    out("STATE %s: mean %ld mA, low %ld, high %ld (last %d readings)", name, sum / n, lo, hi, n);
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
    (void)p; (void)cmd;

    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = h;
    wc.hbrBackground = (HBRUSH)GetStockObject(WHITE_BRUSH);
    wc.lpszClassName = L"rpwmstates";
    RegisterClassW(&wc);
    win = CreateWindowW(L"rpwmstates", L"rp-wmstates", WS_VISIBLE, 0, 0,
                        GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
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
        show(L"rp-wmstates: STOPPED - on the dock's power.\n\nUnplug the dock's POWER cable (leave the USB in), then run it again.");
        out("# on AC power: stopped");
        fclose(logf_);
        Sleep(15000);
        return 1;
    }

    /* the backlight held on as found while it runs (its timer would turn
     * it off mid-state) */
    req = set_req ? set_req(L"BKL1:", 1 /* D1: on, as found */, 1, NULL, 0) : NULL;
    show(L"rp-wmstates: step 1 of 5: idle, as found (30 s). Don't touch the X51v.");
    state("idle", 0);
    show(L"rp-wmstates: step 2 of 5: busy, the processor flat out (30 s)");
    state("busy", 1);
    if (set_req) {
        HANDLE off;
        if (req && release_req) release_req(req);
        off = set_req(L"BKL1:", 4 /* D4: off */, 1, NULL, 0);
        show(L"rp-wmstates: step 3 of 5: the backlight off (30 s)");
        state("backlight-off", 0);
        if (off && release_req) release_req(off);
        req = set_req(L"BKL1:", 0 /* D0: full */, 1, NULL, 0);
        show(L"rp-wmstates: step 4 of 5: the backlight full (30 s)");
        state("backlight-full", 0);
        if (req && release_req) release_req(req);
        req = set_req(L"BKL1:", 1, 1, NULL, 0);
    }
    show(L"rp-wmstates: step 5 of 5: as found again (30 s)");
    state("idle-again", 0);
    if (req && release_req) release_req(req);
    out("# done");
    fclose(logf_);
    show(L"rp-wmstates: DONE.\n\nPlug the dock's power cable back in. The log is rp-wm-states.txt beside the program.");
    Sleep(10000);
    return 0;
}
