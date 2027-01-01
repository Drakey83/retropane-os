/*
 * rp-wmcard: the loader's card test (R1438, `card test w`) written by
 * Windows Mobile through Dell's own SD driver: the same file, the same
 * blocks, the same bytes, so the loader's `card test r <unit> <round>` reads
 * both drivers' work back in one way. Our driver, or the card and the slot?
 * If Dell's blocks go bad too, once 28 MB more is written, it isn't our
 * writing alone; if they stay right where ours went bad, it is.
 *
 *   rp-wmcard <first block of the file> <round> <first unit> <units>
 *
 * It opens \SD Card\RPSDTEST.BIN, which `card test make` made in one run, and
 * writes over it in place: 16 KiB a write, past Windows Mobile's cache. It
 * makes no file but its log, \SD Card\rp-wmcard.txt, refuses a file of
 * another size, never lengthens or deletes one, and touches no other card.
 *
 * Built with cegcc in WSL as the other programs here (`cargo xtask wmbench`).
 */
#define _WIN32_WCE 0x0501
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

#define UNITS 96
#define UNIT_BLOCKS 8192
#define RUN_BLOCKS 32
#define FILE_BYTES ((DWORD)UNITS * UNIT_BLOCKS * 512)

static HANDLE logf_ = INVALID_HANDLE_VALUE;

static void out(const char *fmt, ...)
{
    char line[300];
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
    WriteFile(logf_, line, k, &n, NULL);
    FlushFileBuffers(logf_);
}

/* The loader's `test_block`, word for word. */
static void test_block(DWORD lba, DWORD round, DWORD *w)
{
    DWORD x = (lba * 0x9E3779B9u) ^ (round * 0x85EBCA6Bu) ^ 0x5D7E57A1u;
    int i;
    for (i = 0; i < 128; i++) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        w[i] = x + lba;
    }
}

static DWORD number(const WCHAR **s)
{
    DWORD v = 0;
    while (**s == L' ')
        (*s)++;
    if (**s < L'0' || **s > L'9')
        return 0xFFFFFFFFu;
    while (**s >= L'0' && **s <= L'9')
        v = v * 10 + (*(*s)++ - L'0');
    return v;
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int show)
{
    const WCHAR *s = cmd;
    DWORD base = number(&s), round = number(&s), from = number(&s), units = number(&s);
    DWORD u, r, b, n, t, high = 0, size;
    HANDLE f;
    BYTE *buf;
    (void)inst;
    (void)prev;
    (void)show;

    logf_ = CreateFileW(L"\\SD Card\\rp-wmcard.txt", GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_ALWAYS, 0, NULL);
    if (logf_ == INVALID_HANDLE_VALUE)
        return 1;
    SetFilePointer(logf_, 0, NULL, FILE_END);
    out("rp-wmcard: file at %lu, round %lu, units %lu +%lu", base, round, from, units);
    if (base == 0xFFFFFFFFu || round == 0xFFFFFFFFu || from >= UNITS || units == 0 || units > UNITS - from) {
        out("STOP: bad numbers");
        return 2;
    }
    f = CreateFileW(L"\\SD Card\\RPSDTEST.BIN", GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING,
                    FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        out("STOP: no test file (%lu)", GetLastError());
        return 3;
    }
    size = GetFileSize(f, &high);
    if (size != FILE_BYTES || high) {
        out("STOP: that file is not the test's (%lu bytes)", size);
        return 4;
    }
    buf = VirtualAlloc(NULL, RUN_BLOCKS * 512, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!buf) {
        out("STOP: no memory");
        return 5;
    }
    for (u = from; u < from + units; u++) {
        SystemIdleTimerReset();
        if (SetFilePointer(f, u * UNIT_BLOCKS * 512, NULL, FILE_BEGIN) != u * UNIT_BLOCKS * 512) {
            out("STOP: unit %lu not reached (%lu)", u, GetLastError());
            return 6;
        }
        t = GetTickCount();
        for (r = 0; r < UNIT_BLOCKS; r += RUN_BLOCKS) {
            for (b = 0; b < RUN_BLOCKS; b++)
                test_block(base + u * UNIT_BLOCKS + r + b, round, (DWORD *)(buf + b * 512));
            if (!WriteFile(f, buf, RUN_BLOCKS * 512, &n, NULL) || n != RUN_BLOCKS * 512) {
                out("STOP: unit %lu block %lu refused (%lu)", u, r, GetLastError());
                return 7;
            }
        }
        out("unit %lu written, %lu ms", u, GetTickCount() - t);
    }
    if (!FlushFileBuffers(f))
        out("the last flush failed (%lu)", GetLastError());
    CloseHandle(f);
    out("# done");
    CloseHandle(logf_);
    return 0;
}
