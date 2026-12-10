/*
 * rp-wmrssi: Windows Mobile's own received signal, in dBm, for every access
 * point its driver hears (R648: RetroPane reads the ACX100's level byte,
 * the receive descriptor's +0x2C, and turns it into dBm on a provisional
 * scale; this is the calibration, from the same chip in the same place).
 *
 * Under Windows Mobile, Wi-Fi on (joined or not), it asks the driver for a
 * scan and then its network list (NDISUIO: OID_802_11_BSSID_LIST_SCAN,
 * then OID_802_11_BSSID_LIST), ten rounds 2 s apart, and logs each
 * entry's BSSID and its Rssi (dBm, as the driver reports it). The Rssi
 * query (OID_802_11_RSSI) is logged too: Windows Mobile's driver rounds it
 * to five steps (-50, -70, -80, -90, -100: `FUN_024d8c30`), so it is the
 * joined network's check, not the calibration.
 *
 * Network names are not logged (the neighbors' are theirs); the owner's
 * access point is known by its BSSID. Nothing is written to the chip. No
 * code or data from Windows Mobile is copied (docs/CLEANROOM.md). The log,
 * rp-wm-rssi.txt, is written next to the program (its own folder on the
 * card: the card is shared).
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 */

#include <windows.h>
#include <winsock2.h>
#include <iphlpapi.h>
#include <stdio.h>
#include <string.h>

/* NDISUIO's requests (the CE SDK's nuiouser.h, under our own names). */
#define RP_FILE_DEVICE_NETWORK 0x12
#define RP_CTL(fn) ((RP_FILE_DEVICE_NETWORK << 16) | ((fn) << 2))
#define RP_QUERY_OID RP_CTL(0x201)
#define RP_SET_OID RP_CTL(0x205)
#define RP_OID_BSSID_LIST_SCAN 0x0D01011A
#define RP_OID_BSSID_LIST 0x0D010217
#define RP_OID_RSSI 0x0D010206

typedef struct {
    ULONG oid;
    wchar_t *device;
    UCHAR data[sizeof(ULONG)];
} OidHead;

static FILE *logf_;
static HWND win;
static wchar_t status[256] = L"rp-wmrssi: starting";
static UCHAR big[16384];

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

/* `oid` queried on `dev` into `big` after the head; its data's length, or
 * -1 with the error logged. */
static long query(HANDLE uio, wchar_t *dev, ULONG oid)
{
    OidHead *q = (OidHead *)big;
    DWORD got = 0;
    memset(big, 0, sizeof big);
    q->oid = oid;
    q->device = dev;
    if (!DeviceIoControl(uio, RP_QUERY_OID, big, sizeof big, big, sizeof big, &got, NULL)) {
        out("# query %08lX: error %lu", oid, GetLastError());
        return -1;
    }
    return (long)got - (long)offsetof(OidHead, data);
}

int WINAPI WinMain(HINSTANCE h, HINSTANCE p, LPWSTR cmd, int show_)
{
    wchar_t wpath[MAX_PATH], dev[64];
    char path[MAX_PATH];
    char *slash;
    IP_ADAPTER_INFO info[8];
    ULONG len = sizeof info;
    PIP_ADAPTER_INFO a;
    HANDLE uio;
    WNDCLASSW wc;
    int round;
    (void)p; (void)cmd;

    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = h;
    wc.hbrBackground = (HBRUSH)GetStockObject(WHITE_BRUSH);
    wc.lpszClassName = L"rpwmrssi";
    RegisterClassW(&wc);
    win = CreateWindowW(L"rpwmrssi", L"rp-wmrssi", WS_VISIBLE, 0, 0,
                        GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
                        NULL, NULL, h, NULL);
    ShowWindow(win, show_);
    show(L"rp-wmrssi: step 1 of 2: finding the Wi-Fi adapter");
    pump(200);

    GetModuleFileNameW(NULL, wpath, MAX_PATH);
    WideCharToMultiByte(CP_ACP, 0, wpath, -1, path, MAX_PATH, NULL, NULL);
    slash = strrchr(path, '\\');
    strcpy(slash ? slash + 1 : path, "rp-wm-rssi.txt");
    logf_ = fopen(path, "w");
    if (!logf_)
        return 1;
    out("# rp-wmrssi (R648): Windows Mobile's dBm per access point, beside rp-wifistart's level byte");

    dev[0] = 0;
    if (GetAdaptersInfo(info, &len) == ERROR_SUCCESS) {
        for (a = info; a; a = a->Next) {
            out("# adapter %s (type %u)", a->AdapterName, a->Type);
            if (!dev[0] && strstr(a->AdapterName, "ACX"))
                MultiByteToWideChar(CP_ACP, 0, a->AdapterName, -1, dev, 64);
        }
        if (!dev[0] && info[0].AdapterName[0])
            MultiByteToWideChar(CP_ACP, 0, info[0].AdapterName, -1, dev, 64);
    }
    uio = CreateFileW(L"UIO1:", GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING,
                      FILE_ATTRIBUTE_NORMAL, NULL);
    if (!dev[0] || uio == INVALID_HANDLE_VALUE) {
        out("# no Wi-Fi adapter or no NDISUIO (error %lu): turn Wi-Fi on first", GetLastError());
        fclose(logf_);
        show(L"rp-wmrssi: STOPPED - no Wi-Fi.\n\nTurn Wi-Fi on in Windows Mobile, then run it again.");
        pump(15000);
        return 1;
    }

    for (round = 1; round <= 10; round++) {
        wchar_t msg[96];
        OidHead *q = (OidHead *)big;
        DWORD got = 0;
        long n;
        swprintf(msg, L"rp-wmrssi: step 2 of 2: scan %d of 10 (about 2 s each)", round);
        show(msg);
        memset(big, 0, sizeof big);
        q->oid = RP_OID_BSSID_LIST_SCAN;
        q->device = dev;
        if (!DeviceIoControl(uio, RP_SET_OID, big, sizeof(OidHead), NULL, 0, &got, NULL))
            out("# round %d: scan request error %lu", round, GetLastError());
        pump(2000);
        n = query(uio, dev, RP_OID_RSSI);
        if (n >= 4)
            out("round %d joined rssi %ld (rounded by the driver)", round, *(LONG *)q->data);
        n = query(uio, dev, RP_OID_BSSID_LIST);
        if (n >= 4) {
            UCHAR *at = q->data + 4;
            ULONG items = *(ULONG *)q->data, i;
            for (i = 0; i < items && at + 56 <= q->data + n; i++) {
                ULONG length = *(ULONG *)at;
                UCHAR *m = at + 4;
                out("round %d bssid %02x:%02x:%02x:%02x:%02x:%02x rssi %ld privacy %lu",
                    round, m[0], m[1], m[2], m[3], m[4], m[5], *(LONG *)(at + 52),
                    *(ULONG *)(at + 48));
                if (length < 56)
                    break;
                at += length;
            }
        }
    }
    CloseHandle(uio);
    out("# done");
    fclose(logf_);
    show(L"rp-wmrssi: DONE.\n\nThe log is rp-wm-rssi.txt beside the program.");
    pump(10000);
    return 0;
}
