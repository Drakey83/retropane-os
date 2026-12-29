/*
 * rp-wmudp: Windows Mobile's Wi-Fi measured the way rp-wifistart measures
 * RetroPane's (R655 (3) and (6)), on the same access point, so the two sit
 * side by side:
 *
 *   1. 20 s idle while joined, the battery's current logged every second
 *      (GetSystemPowerStatusEx2: Dell's battdrvr reads the same sense line
 *      rp-wifistart's meter reads);
 *   2. three 2-second rounds of 1,400-byte UDP datagrams to the default
 *      gateway's discard port (9), as fast as sendto takes them: the
 *      datagrams taken and kbit/s, and the current during the rounds.
 *
 *   3. three 5-second rounds of the same datagrams from the PC
 *      (tools/wmbench/udp-send.py, started with the address this program
 *      shows): the arrivals, those lost, kbit/s;
 *   4. the Wi-Fi adapter put off and on three times (SetDevicePower, as the
 *      system's own power manager does): from the call to an address.
 *
 *      In the first of them, off for 20 s, the current is read again: the
 *      idle figure less this one is Wi-Fi's own share, the light and all
 *      else the same (R1151).
 *
 * sendto's count is what Windows Mobile's stack took; RetroPane's is what
 * the access point acknowledged. CE's UDP sendto waits for NDIS to take
 * the frame, so the two are close; the log says which it is.
 *
 * Read-only apart from the datagrams (nothing on the device is set). No
 * code or data from Windows Mobile is copied (docs/CLEANROOM.md). The log,
 * rp-wm-udp.txt, is written next to the program (its own folder on the
 * card: the card is shared) and flushed after each line.
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 */

#include <windows.h>
#include <winsock2.h>
#include <iphlpapi.h>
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

static FILE *logf_;
static GetPowerEx2 get_power;
static HWND win;
static wchar_t status[256] = L"rp-wmudp: starting";

/* The window shows which step runs (the rule: every program on the X51v
 * says on screen that it runs, and its step). */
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

/* Waits `ms`, the window kept answering. */
static void pump(DWORD ms)
{
    DWORD t0 = GetTickCount();
    MSG msg;
    while (GetTickCount() - t0 < ms) {
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Sleep(20);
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

#define RX_PORT 47151
#define RX_MS 5000

/* The brightness set for the battery (HKCU\ControlPanel\Backlight): what a
 * current means nothing without. */
static const char *light(void)
{
    static char text[64];
    HKEY k;
    DWORD v = 0, n = sizeof v, on = 0;
    strcpy(text, "an unknown level");
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"ControlPanel\\Backlight", 0, 0, &k) == ERROR_SUCCESS) {
        if (RegQueryValueExW(k, L"Brightness", NULL, NULL, (BYTE *)&v, &n) == ERROR_SUCCESS)
            sprintf(text, "Brightness %lu", (unsigned long)v);
        n = sizeof on;
        if (RegQueryValueExW(k, L"BatteryTimeout", NULL, NULL, (BYTE *)&on, &n) == ERROR_SUCCESS)
            sprintf(text + strlen(text), ", BatteryTimeout %lu s", (unsigned long)on);
        RegCloseKey(k);
    }
    return text;
}

/* The first adapter with an address: its address, or 0. */
static unsigned long address(void)
{
    IP_ADAPTER_INFO info[8];
    ULONG len = sizeof info;
    PIP_ADAPTER_INFO a;
    if (GetAdaptersInfo(info, &len) != ERROR_SUCCESS)
        return 0;
    for (a = info; a; a = a->Next) {
        unsigned long at = inet_addr(a->IpAddressList.IpAddress.String);
        unsigned long g = inet_addr(a->GatewayList.IpAddress.String);
        if (at && at != INADDR_NONE && g && g != INADDR_NONE)
            return at;
    }
    return 0;
}

/* Three rounds of what the PC sends, each from its first arrival; every
 * datagram starts with its number, low byte first. */
static void receive(void)
{
    static char data[1500];
    wchar_t text[256];
    struct sockaddr_in me;
    SOCKET s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    struct in_addr at;
    int round, room = 65536;
    at.s_addr = address();
    memset(&me, 0, sizeof me);
    me.sin_family = AF_INET;
    me.sin_port = htons(RX_PORT);
    if (s == INVALID_SOCKET || bind(s, (struct sockaddr *)&me, sizeof me) != 0) {
        out("# receive: no socket");
        return;
    }
    setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&room, sizeof room);
    wsprintfW(text, L"rp-wmudp: receiving. The PC now runs\n\npython tools/wmbench/udp-send.py %S",
              inet_ntoa(at));
    show(text);
    for (round = 0; round < 3; round++) {
        unsigned long got = 0, bytes = 0, first = 0, last = 0;
        DWORD t0 = 0, now = 0;
        for (;;) {
            struct timeval wait;
            fd_set f;
            int n;
            wait.tv_sec = t0 ? 1 : 120;
            wait.tv_usec = 0;
            FD_ZERO(&f);
            FD_SET(s, &f);
            if (select(0, &f, NULL, NULL, &wait) != 1)
                break;
            {
                struct sockaddr_in who;
                int len = sizeof who;
                n = recvfrom(s, data, sizeof data, 0, (struct sockaddr *)&who, &len);
                if (n == 3 && memcmp(data, "rp?", 3) == 0) {
                    /* the PC asks whether to begin, and what time it is here
                     * (udp-send.py) */
                    char say[7] = "rp!";
                    SYSTEMTIME st;
                    FILETIME ft;
                    ULARGE_INTEGER t;
                    DWORD secs;
                    GetSystemTime(&st);
                    SystemTimeToFileTime(&st, &ft);
                    t.LowPart = ft.dwLowDateTime;
                    t.HighPart = ft.dwHighDateTime;
                    secs = (DWORD)(t.QuadPart / 10000000 - 11644473600ull);
                    memcpy(say + 3, &secs, 4);
                    sendto(s, say, 7, 0, (struct sockaddr *)&who, len);
                    continue;
                }
            }
            if (n < 4)
                break;
            now = GetTickCount();
            last = (unsigned char)data[0] | (unsigned char)data[1] << 8 |
                   (unsigned char)data[2] << 16 | (unsigned long)(unsigned char)data[3] << 24;
            if (!t0) {
                t0 = now;
                first = last;
                continue; /* counted from here */
            }
            got++;
            bytes += n;
            if (now - t0 >= RX_MS)
                break;
        }
        if (!got) {
            out("# receive: nothing came from the PC");
            break;
        }
        out("receive %d: %lu datagrams, %lu lost, in %lu ms: %lu kbit/s", round + 1, got,
            last - first - got, (unsigned long)(now - t0),
            (unsigned long)((unsigned long long)bytes * 8 / (now - t0 ? now - t0 : 1)));
        /* the rest of this burst let go: the next starts after a silence */
        for (;;) {
            struct timeval wait = {1, 0};
            fd_set f;
            FD_ZERO(&f);
            FD_SET(s, &f);
            if (select(0, &f, NULL, NULL, &wait) != 1)
                break;
            recv(s, data, sizeof data, 0);
        }
    }
    closesocket(s);
}

typedef DWORD (*SetPower)(const wchar_t *, DWORD, int);

/* The adapter `name` off (D4), then on (D0) until it has an address. */
static void joins(HMODULE core, const char *name)
{
    SetPower set = core ? (SetPower)GetProcAddressW(core, L"SetDevicePower") : NULL;
    wchar_t dev[MAX_PATH];
    const char *bare = strrchr(name, '\\');
    int k;
    if (!set) {
        out("# joins: no SetDevicePower");
        return;
    }
    /* the network adapters' class, as CE names a miniport to its power
     * manager (PMCLASS_NDIS_MINIPORT) */
    /* (the miniport's own name: "ODIM\\TIACXWLN1" is the driver over it, and
     * the power manager knew none by that name, error 2, 2026-12-28) */
    wsprintfW(dev, L"{98C5250D-C29A-4985-AE5F-AFE5367E5006}\\%S", bare ? bare + 1 : name);
    show(L"rp-wmudp: Wi-Fi turned off and on, three times. Nothing to do.");
    for (k = 1; k <= 3; k++) {
        DWORD t0, off, on;
        off = set(dev, 1, 4);
        t0 = GetTickCount();
        while (address() && GetTickCount() - t0 < 10000)
            pump(100);
        if (address()) {
            out("# join %d: the address never went (off said %lu): not measured", k, off);
            set(dev, 1, -1);
            return;
        }
        pump(2000);
        if (k == 1) {
            long sum = 0;
            int i;
            show(L"rp-wmudp: Wi-Fi off for 25 s, the battery current read. Nothing to do.");
            /* the driver's average settles over a few seconds */
            pump(5000);
            for (i = 0; i < 20; i++) {
                long ma = current_ma();
                sum += ma;
                out("  off t=%2d mA=%ld", i, ma);
                pump(1000);
            }
            out("idle, Wi-Fi off: mean %ld mA; the light at %s", sum / 20, light());
            show(L"rp-wmudp: Wi-Fi turned off and on, three times. Nothing to do.");
        }
        t0 = GetTickCount();
        on = set(dev, 1, 0);
        while (!address() && GetTickCount() - t0 < 60000)
            pump(50);
        out("join %d: %lu ms from on to an address (off %lu, on %lu)%s", k,
            (unsigned long)(GetTickCount() - t0), off, on, address() ? "" : ": NONE");
        pump(1000);
    }
    /* back to the system's own choice */
    set(dev, 1, -1);
}

int WINAPI WinMain(HINSTANCE h, HINSTANCE p, LPWSTR cmd, int show_)
{
    wchar_t wpath[MAX_PATH];
    char path[MAX_PATH];
    char *slash;
    HMODULE core;
    IP_ADAPTER_INFO info[8];
    ULONG len = sizeof info;
    PIP_ADAPTER_INFO a;
    unsigned long gw = 0;
    static char name[MAX_ADAPTER_NAME_LENGTH + 4];
    WSADATA wsa;
    SOCKET s;
    struct sockaddr_in to;
    static char data[1400];
    int i, round, want_receive = 0;
    long sum;
    WNDCLASSW wc;
    (void)p;

    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = h;
    wc.hbrBackground = (HBRUSH)GetStockObject(WHITE_BRUSH);
    wc.lpszClassName = L"rpwmudp";
    RegisterClassW(&wc);
    win = CreateWindowW(L"rpwmudp", L"rp-wmudp", WS_VISIBLE, 0, 0,
                        GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
                        NULL, NULL, h, NULL);
    ShowWindow(win, show_);
    show(L"rp-wmudp: step 1 of 4: finding the network");
    pump(200);

    GetModuleFileNameW(NULL, wpath, MAX_PATH);
    WideCharToMultiByte(CP_ACP, 0, wpath, -1, path, MAX_PATH, NULL, NULL);
    slash = strrchr(path, '\\');
    strcpy(slash ? slash + 1 : path, "receive.txt");
    logf_ = fopen(path, "r");
    if (logf_) {
        want_receive = 1;
        fclose(logf_);
    }
    strcpy(slash ? slash + 1 : path, "rp-wm-udp.txt");
    logf_ = fopen(path, "w");
    if (!logf_)
        return 1;
    out("# rp-wmudp (R655): Windows Mobile's Wi-Fi beside rp-wifistart's");
    core = LoadLibraryW(L"coredll.dll");
    get_power = core ? (GetPowerEx2)GetProcAddressW(core, L"GetSystemPowerStatusEx2") : NULL;
    out("# GetSystemPowerStatusEx2: %s", get_power ? "found" : "MISSING");

    if (GetAdaptersInfo(info, &len) == ERROR_SUCCESS) {
        for (a = info; a; a = a->Next) {
            unsigned long g = inet_addr(a->GatewayList.IpAddress.String);
            out("# adapter %s: address %s, gateway %s", a->AdapterName,
                a->IpAddressList.IpAddress.String, a->GatewayList.IpAddress.String);
            if (!gw && g && g != INADDR_NONE) {
                gw = g;
                strncpy(name, a->AdapterName, sizeof name - 1);
            }
        }
    }
    if (!gw) {
        out("# no gateway: join the access point in Windows Mobile first");
        fclose(logf_);
        show(L"rp-wmudp: STOPPED - no network.\n\nJoin Axim in Windows Mobile first, then run it again.");
        pump(15000);
        return 1;
    }

    show(L"rp-wmudp: step 2 of 4: 20 s idle on the network (battery current read each second)");
    out("idle 20 s, joined (mA each second):");
    sum = 0;
    for (i = 0; i < 20; i++) {
        long ma = current_ma();
        sum += ma;
        out("  t=%2d mA=%ld", i, ma);
        pump(1000);
    }
    out("idle mean %ld mA; the light at %s", sum / 20, light());
    show(L"rp-wmudp: step 3 of 4: sending (3 rounds of 2 s)");

    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) {
        out("# WSAStartup failed");
        fclose(logf_);
        return 1;
    }
    s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    memset(&to, 0, sizeof to);
    to.sin_family = AF_INET;
    to.sin_port = htons(9);
    to.sin_addr.s_addr = gw;
    memset(data, 0x52, sizeof data);
    for (round = 0; round < 3; round++) {
        DWORD t0 = GetTickCount(), el;
        unsigned long taken = 0, refused = 0;
        long ma_sum = 0, ma_n = 0;
        DWORD next_ma = t0;
        while ((el = GetTickCount() - t0) < 2000) {
            if (sendto(s, data, sizeof data, 0, (struct sockaddr *)&to, sizeof to) == sizeof data)
                taken++;
            else
                refused++;
            if (GetTickCount() >= next_ma) {
                ma_sum += current_ma();
                ma_n++;
                next_ma += 500;
            }
        }
        out("round %d: %lu datagrams of 1400 bytes taken by sendto (%lu refused) in %lu ms: %lu kbit/s; mA mean %ld",
            round + 1, taken, refused, (unsigned long)el,
            (unsigned long)((unsigned long long)taken * 1400 * 8 / (el ? el : 1)),
            ma_n ? ma_sum / ma_n : -1);
    }
    closesocket(s);
    /* only when asked, by a file named receive.txt beside this program: a
     * guest network that keeps its guests apart lets nothing in from the PC */
    if (want_receive)
        receive();
    joins(core, name);
    WSACleanup();
    out("# done");
    fclose(logf_);
    if (cmd && *cmd) /* begun by rp-wmgroup, which goes on */
        return 0;
    show(L"rp-wmudp: step 4 of 4: DONE.\n\nPlug the dock's power cable back in, then start HaRET.\n\n(This window closes in 60 s.)");
    pump(60000);
    return 0;
}
