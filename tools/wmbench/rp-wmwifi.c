/*
 * rp-wmwifi: the ACX100's state while Windows Mobile's own Wi-Fi works, to
 * set beside RetroPane's (R652: our sends reach no access point while
 * receiving works; every setting our driver writes matches Windows
 * Mobile's driver, so what differs must be read from the chip itself).
 *
 * Under Windows Mobile, Wi-Fi on (the WLAN Utility listing networks), it
 * reads, three times a second apart:
 *
 *   - every register of the chip's direct window, 0x000-0x3FC (PC Card
 *     socket 0 common memory, 0x2C000000: docs/hw/acx100.md), except the
 *     indirect pair at 0x04-0x0C: a read of its data port steps the
 *     address Windows Mobile's driver may be using;
 *   - the radio's PHY registers 0x00-0x7F through 0x268/0x26C/0x270, the
 *     way Windows Mobile's driver reads them (address, control 2, wait,
 *     data);
 *   - the EEPROM's byte 3 (0x254 the address, 0x250 = 2, wait, 0x258).
 *
 * The PHY and EEPROM reads write the chip's address and control registers
 * for a moment, as Windows Mobile's own reads do; a clash with its driver
 * at that moment could upset Windows Mobile's Wi-Fi (a soft reset puts it
 * right). Nothing else is written. No code or data from Windows Mobile is
 * copied (docs/CLEANROOM.md). The log, rp-wm-wifi.txt, is written next to
 * the program (its own folder on the card: the card is shared).
 *
 * Built by `cargo xtask wmbench` (cegcc in WSL).
 */

#include <windows.h>
#include <string.h>
#include <stdio.h>


BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);


static HANDLE logf_ = INVALID_HANDLE_VALUE;
static volatile unsigned long *acx;
/* Windows Mobile's CPLD shadow (RAM, 0xA8001000 + 0x320: docs/hw/cpld.md)
 * and the CPU's GPIO registers (0x40E00000), both read only. */
static volatile unsigned long *shadow;
static volatile unsigned long *gpio;

static void out(const char *fmt, ...)
{
    char line[512];
    DWORD n;
    va_list ap;
    va_start(ap, fmt);
    n = (DWORD)_vsnprintf(line, sizeof line - 2, fmt, ap);
    va_end(ap);
    if (n > sizeof line - 2)
        n = sizeof line - 2;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(logf_, line, n, &n, NULL);
}

static volatile unsigned long *map_phys(DWORD phys, DWORD size)
{
    void *v = VirtualAlloc(NULL, size, MEM_RESERVE, PAGE_NOACCESS);
    if (!v)
        return NULL;
    if (!VirtualCopy(v, (void *)(phys >> 8), size, PAGE_READWRITE | PAGE_NOCACHE | PAGE_PHYSICAL)) {
        out("# map %08lx: VirtualCopy failed, error %lu", (unsigned long)phys,
            (unsigned long)GetLastError());
        VirtualFree(v, 0, MEM_RELEASE);
        return NULL;
    }
    return (volatile unsigned long *)v;
}

static unsigned long rd(unsigned off)
{
    return acx[off / 4];
}

static void wr(unsigned off, unsigned long v)
{
    acx[off / 4] = v;
}

/* A read through an address/control/data trio: the address, control =
 * `go`, wait for `go` to clear (at most `tries`), the data's low byte. */
static int trio(unsigned addr_reg, unsigned ctl_reg, unsigned data_reg, unsigned long addr,
                unsigned long go, unsigned long *v)
{
    int n;
    wr(addr_reg, addr);
    wr(ctl_reg, go);
    for (n = 0; n < 10000 && (rd(ctl_reg) & go); n++)
        ;
    if (n >= 10000)
        return 0;
    *v = rd(data_reg) & 0xFF;
    return 1;
}

static void snapshot(int k)
{
    char line[512];
    unsigned off, r;
    unsigned long v;
    int len;

    out("# snapshot %d at %lu ms", k, (unsigned long)GetTickCount());
    for (off = 0; off < 0x400; off += 0x20) {
        len = sprintf(line, "reg %03X:", off);
        for (r = off; r < off + 0x20; r += 4) {
            if (r >= 0x04 && r <= 0x0C)
                len += sprintf(line + len, " --------");
            else
                len += sprintf(line + len, " %08lX", rd(r));
        }
        out("%s", line);
    }
    for (off = 0; off < 0x80; off += 0x20) {
        len = sprintf(line, "phy %02X:", off);
        for (r = off; r < off + 0x20; r++) {
            if (trio(0x268, 0x270, 0x26C, r, 2, &v))
                len += sprintf(line + len, " %02lX", v);
            else
                len += sprintf(line + len, " ??");
        }
        out("%s", line);
    }
    if (shadow) {
        static const unsigned regs[10] = {0x02, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x08};
        len = sprintf(line, "cpld");
        for (r = 0; r < 10; r++)
            len += sprintf(line + len, " %02X=%04lX", regs[r], shadow[(0x320 + 4 * r) / 4] & 0xFFFF);
        out("%s", line);
    }
    if (gpio) {
        static const unsigned rows[6] = {0x00, 0x20, 0x40, 0x60, 0x100, 0x120};
        int i;
        for (i = 0; i < 6; i++) {
            len = sprintf(line, "gpio %03X:", rows[i]);
            for (r = rows[i]; r < rows[i] + 0x20; r += 4) {
                if (rows[i] >= 0x100 && r > 0x12C)
                    break;
                len += sprintf(line + len, " %08lX", gpio[r / 4]);
            }
            out("%s", line);
        }
    }
    if (trio(0x254, 0x250, 0x258, 3, 2, &v))
        out("eeprom 03: %02lX", v);
    else
        out("eeprom 03: no answer");
    FlushFileBuffers(logf_);
}

/* The chip's memory 0x0000-0xFFFF (the firmware's code, its settings and
 * state, the rings: R652's whole-state comparison with RetroPane's) through
 * the slave pair Windows Mobile's driver uses (0x14 address, 0x18 data,
 * 0x1C control: auto-increment 0x10000, 0x20 end control). In 1 KiB blocks
 * at the highest thread priority (0), so Windows Mobile's driver thread
 * cannot run in the middle of one; the pair's three registers are saved
 * before each block and put back after it, so a transfer of its own
 * resumes where it was. Written raw to rp-wm-mem.bin beside the program. */
static void dump_memory(const WCHAR *dir)
{
    WCHAR path[MAX_PATH];
    HANDLE f;
    static unsigned long block[256];
    unsigned long a, sa, sc, se;
    DWORD n;
    int i;

    wsprintfW(path, L"%s\\rp-wm-mem.bin", dir);
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        out("# memory: rp-wm-mem.bin not created");
        return;
    }
    /* (Run at priority 0 the first time, 2026-12-09, it never finished
     * and saved nothing: now at the program's own priority, the log and
     * the file flushed after every block, so a stop keeps what came.) */
    for (a = 0; a < 0x10000; a += sizeof block) {
        sa = rd(0x14);
        sc = rd(0x1C);
        se = rd(0x20);
        wr(0x20, 0);
        wr(0x1C, 0x10000);
        wr(0x14, a);
        for (i = 0; i < 256; i++)
            block[i] = rd(0x18);
        wr(0x1C, sc);
        wr(0x20, se);
        wr(0x14, sa);
        WriteFile(f, block, sizeof block, &n, NULL);
        FlushFileBuffers(f);
        if ((a & 0x1FFF) == 0) {
            out("# memory: 0x%04lX read", a);
            FlushFileBuffers(logf_);
        }
        Sleep(1);
    }
    CloseHandle(f);
    out("# memory: 0x0000-0xFFFF written to rp-wm-mem.bin");
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int show)
{
    WCHAR dir[MAX_PATH], logpath[MAX_PATH], *slash;
    SYSTEMTIME st;
    int k;
    (void)prev; (void)cmd; (void)show;

    GetModuleFileNameW(inst, dir, MAX_PATH);
    slash = wcsrchr(dir, L'\\');
    if (slash)
        *slash = 0;
    wsprintfW(logpath, L"%s\\rp-wm-wifi.txt", dir);
    logf_ = CreateFileW(logpath, GENERIC_WRITE, 0, NULL, OPEN_ALWAYS, 0, NULL);
    if (logf_ == INVALID_HANDLE_VALUE) {
        MessageBoxW(NULL, L"Can't write the log next to the program.", L"rp-wmwifi", MB_OK);
        return 1;
    }
    SetFilePointer(logf_, 0, NULL, FILE_END);
    GetLocalTime(&st);
    out("# rp-wmwifi run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour,
        st.wMinute, st.wSecond);
    FlushFileBuffers(logf_);
    if (MessageBoxW(NULL,
                    L"Step 1 of 1: Wi-Fi must be ON with the WLAN Utility listing networks. "
                    L"Tap OK to read the Wi-Fi chip (about 10 seconds); Cancel stops.",
                    L"rp-wmwifi", MB_OKCANCEL) != IDOK) {
        out("# stopped before reading");
        CloseHandle(logf_);
        return 0;
    }
    acx = map_phys(0x2C000000, 0x1000);
    shadow = map_phys(0xA8001000, 0x1000);
    gpio = map_phys(0x40E00000, 0x1000);
    if (!acx) {
        CloseHandle(logf_);
        MessageBoxW(NULL, L"The chip couldn't be mapped (the log says why).", L"rp-wmwifi", MB_OK);
        return 1;
    }
    for (k = 1; k <= 3; k++) {
        snapshot(k);
        if (k < 3)
            Sleep(1000);
    }
    dump_memory(dir);
    out("# done");
    CloseHandle(logf_);
    MessageBoxW(NULL, L"Done, thank you. Start HaRET for the RetroPane loader.", L"rp-wmwifi", MB_OK);
    return 0;
}
