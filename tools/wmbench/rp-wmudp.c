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

int WINAPI WinMain(HINSTANCE h, HINSTANCE p, LPWSTR cmd, int show)
{
    wchar_t wpath[MAX_PATH];
    char path[MAX_PATH];
    char *slash;
    HMODULE core;
    IP_ADAPTER_INFO info[8];
    ULONG len = sizeof info;
    PIP_ADAPTER_INFO a;
    unsigned long gw = 0;
    WSADATA wsa;
    SOCKET s;
    struct sockaddr_in to;
    static char data[1400];
    int i, round;
    long sum;
    (void)h; (void)p; (void)cmd; (void)show;

    GetModuleFileNameW(NULL, wpath, MAX_PATH);
    WideCharToMultiByte(CP_ACP, 0, wpath, -1, path, MAX_PATH, NULL, NULL);
    slash = strrchr(path, '\\');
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
            if (!gw && g && g != INADDR_NONE)
                gw = g;
        }
    }
    if (!gw) {
        out("# no gateway: join the access point in Windows Mobile first");
        fclose(logf_);
        return 1;
    }

    out("idle 20 s, joined (mA each second):");
    sum = 0;
    for (i = 0; i < 20; i++) {
        long ma = current_ma();
        sum += ma;
        out("  t=%2d mA=%ld", i, ma);
        Sleep(1000);
    }
    out("idle mean %ld mA", sum / 20);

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
    WSACleanup();
    out("# done");
    fclose(logf_);
    return 0;
}
