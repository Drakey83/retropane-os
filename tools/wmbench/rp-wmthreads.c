/*
 * rp-wmthreads: thread switches and late sleeps, as an ordinary program.
 *
 * ONE program file for both systems: it runs under the X51v's own Windows
 * Mobile and, through RetroPane's personality for old programs (ADR-0043),
 * under RetroPane. So the test, its compiler and its calls are the same and
 * only the system differs. `measure` is rp-wmbench's `threads` (the 6,117 ns
 * and 1,921 us of 2026-10-23) with its lines unchanged but for the figures
 * going back to the caller; five rounds instead of one, so the spread shows.
 *
 * Appends "BENCH <name> <value> <unit>" rows to rp-wmthreads.txt beside
 * itself. About 8 s.
 *
 * Written for RetroPane (GPL-2.0-or-later); public Win32/CE API only,
 * built with cegcc (personality/ce/testprog/build.sh). No Microsoft code.
 */
#include <windows.h>
#include <string.h>
#include <stdio.h>
#include <stdarg.h>

#define ROUNDS 5

static LARGE_INTEGER freq;
static HANDLE logf_ = INVALID_HANDLE_VALUE;
static int fails;

static unsigned long long now_ticks(void)
{
    LARGE_INTEGER c;
    QueryPerformanceCounter(&c);
    return (unsigned long long)c.QuadPart;
}

static unsigned long ns_per(unsigned long long t0, unsigned long long t1, unsigned long ops)
{
    unsigned long long ns = (t1 - t0) * 1000000000ULL / (unsigned long long)freq.QuadPart;
    return (unsigned long)(ns / (ops ? ops : 1));
}

/* To the file, and to the debug output (RetroPane's run log). */
static void out(const char *fmt, ...)
{
    char line[160];
    WCHAR wide[160];
    DWORD n;
    int i;
    va_list ap;

    va_start(ap, fmt);
    _vsnprintf(line, sizeof line - 3, fmt, ap);
    va_end(ap);
    line[sizeof line - 4] = 0;
    strcat(line, "\r\n");
    for (i = 0; (wide[i] = (WCHAR)line[i]) != 0; i++)
        ;
    OutputDebugStringW(wide);
    if (logf_ == INVALID_HANDLE_VALUE || !WriteFile(logf_, line, strlen(line), &n, NULL)
        || n != strlen(line))
        fails++;
}

static HANDLE ping, pong;
static volatile LONG rounds_left;

static DWORD WINAPI ponger(LPVOID unused)
{
    (void)unused;
    for (;;) {
        WaitForSingleObject(ping, INFINITE);
        if (rounds_left <= 0) {
            SetEvent(pong);
            return 0;
        }
        SetEvent(pong);
    }
}

static void measure(unsigned long *a_switch, unsigned long *latest)
{
    unsigned long n = 5000, i, worst = 0;
    unsigned long long t0, t1;
    HANDLE th;

    ping = CreateEvent(NULL, FALSE, FALSE, NULL);
    pong = CreateEvent(NULL, FALSE, FALSE, NULL);
    rounds_left = (LONG)n;
    th = CreateThread(NULL, 0, ponger, NULL, 0, NULL);
    if (!ping || !pong || !th) {
        fails++;
        *a_switch = *latest = 0;
        return;
    }
    t0 = now_ticks();
    for (i = 0; i < n; i++) {
        rounds_left--;
        SetEvent(ping);
        WaitForSingleObject(pong, INFINITE);
    }
    t1 = now_ticks();
    rounds_left = 0;
    SetEvent(ping);
    if (WaitForSingleObject(th, 2000) != WAIT_OBJECT_0)
        fails++;
    CloseHandle(th);
    /* Two switches per round trip. */
    *a_switch = ns_per(t0, t1, 2 * n);
    for (i = 0; i < 20; i++) {
        unsigned long long a = now_ticks(), b;
        unsigned long late_us;
        Sleep(10);
        b = now_ticks();
        late_us = ns_per(a, b, 1) / 1000;
        if (late_us < 10000)
            fails++; /* it came back early */
        late_us = late_us > 10000 ? late_us - 10000 : 0;
        if (late_us > worst)
            worst = late_us;
    }
    *latest = worst;
    CloseHandle(ping);
    CloseHandle(pong);
}

int WINAPI WinMain(HINSTANCE me, HINSTANCE prev, LPWSTR line, int show)
{
    WCHAR path[MAX_PATH], *slash;
    unsigned long sw[ROUNDS], late[ROUNDS], i, j;
    DWORD until;

    (void)me, (void)prev, (void)line, (void)show;
    QueryPerformanceFrequency(&freq);
    GetModuleFileNameW(NULL, path, MAX_PATH - 20);
    slash = wcsrchr(path, L'\\');
    wcscpy(slash ? slash + 1 : path, L"rp-wmthreads.txt");
    logf_ = CreateFileW(path, GENERIC_WRITE, 0, NULL, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (logf_ != INVALID_HANDLE_VALUE)
        SetFilePointer(logf_, 0, NULL, FILE_END);
    out("rp-wmthreads: 5000 round trips and 20 sleeps of 10 ms, %d rounds", ROUNDS);
    out("INFO performance_counter_hz %lu", (unsigned long)freq.QuadPart);
    /* Windows Mobile raises the clock only after 2 s of work (rp-wmbench). */
    until = GetTickCount() + 2000;
    while ((LONG)(GetTickCount() - until) < 0)
        ;
    for (i = 0; i < ROUNDS; i++)
        measure(&sw[i], &late[i]);
    for (i = 0; i < ROUNDS; i++) {
        out("BENCH thread_switch %lu ns", sw[i]);
        out("BENCH sleep_lateness_max %lu us", late[i]);
    }
    /* The medians: sorted in place. */
    for (i = 0; i < ROUNDS; i++)
        for (j = i + 1; j < ROUNDS; j++) {
            unsigned long t;
            if (sw[j] < sw[i])
                t = sw[i], sw[i] = sw[j], sw[j] = t;
            if (late[j] < late[i])
                t = late[i], late[i] = late[j], late[j] = t;
        }
    out("BENCH thread_switch_median %lu ns", sw[ROUNDS / 2]);
    out("BENCH sleep_lateness_worst_of_100 %lu us", late[ROUNDS - 1]);
    out("rp-wmthreads: done, %d faults", fails);
    if (logf_ != INVALID_HANDLE_VALUE)
        CloseHandle(logf_);
    return 0x600D0000 | fails;
}
