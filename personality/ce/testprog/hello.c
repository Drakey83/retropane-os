/* RetroPane's own Windows CE program (ADR-0043): what the CE personality
 * runs first. Built by cegcc like any homebrew program of the day, so its
 * image, its start-up code and its imports (by name) are the real thing
 * and none of it is anyone else's. It uses what every title of the games'
 * ranking imports (docs/research/api-backlog-games.md) and answers 0x600D
 * and the number of checks that failed. */
#include <windows.h>
#include <stdlib.h>
#include <string.h>

static int fails;
static void check(int ok) { if (!ok) fails++; }

static int by_value(const void *a, const void *b)
{
    return *(const int *)a - *(const int *)b;
}

/* One imported call's cost: a million of the cheapest one, less the same
 * loop without it. */
static void call_cost(void)
{
    static WCHAR line[] = L"hello: a call costs 0000000 ns\r\n";
    volatile DWORD sink;
    LARGE_INTEGER a, b, c, hz;
    __int64 ns;
    int i;

    check(QueryPerformanceFrequency(&hz) && hz.QuadPart != 0);
    QueryPerformanceCounter(&a);
    for (i = 0; i < 1000000; i++)
        sink = GetLastError();
    QueryPerformanceCounter(&b);
    for (i = 0; i < 1000000; i++)
        sink = i;
    QueryPerformanceCounter(&c);
    (void)sink;
    ns = ((b.QuadPart - a.QuadPart) - (c.QuadPart - b.QuadPart)) * 1000000
        / hz.QuadPart / 1000;
    for (i = 26; i >= 20; i--, ns /= 10)
        line[i] = (WCHAR)('0' + (int)(ns % 10));
    OutputDebugStringW(line);
}

int WINAPI WinMain(HINSTANCE me, HINSTANCE prev, LPWSTR line, int show)
{
    static CRITICAL_SECTION cs;
    static char zeroed[70000]; /* .bss past a page and past 64 KiB */
    int n[8] = { 7, 3, 9, 1, 8, 2, 6, 4 };
    char *p;
    WCHAR w[32];
    DWORD t;
    int i;

    check(me != NULL && prev == NULL && line != NULL);
    for (i = 0; i < (int)sizeof zeroed; i += 997)
        check(zeroed[i] == 0);
    p = malloc(1000);
    check(p != NULL);
    memset(p, 0x5A, 1000);
    check(p[0] == 0x5A && p[999] == 0x5A);
    p = realloc(p, 5000);
    check(p != NULL && p[999] == 0x5A);
    strcpy(p, "RetroPane");
    check(strlen(p) == 9 && strcmp(p, "RetroPane") == 0);
    free(p);
    qsort(n, 8, sizeof n[0], by_value); /* called back from the system */
    for (i = 1; i < 8; i++)
        check(n[i - 1] < n[i]);
    InitializeCriticalSection(&cs);
    EnterCriticalSection(&cs);
    EnterCriticalSection(&cs);
    LeaveCriticalSection(&cs);
    LeaveCriticalSection(&cs);
    DeleteCriticalSection(&cs);
    t = GetTickCount();
    Sleep(20);
    check(GetTickCount() - t >= 20 && GetTickCount() - t < 500);
    SetLastError(1234);
    check(GetLastError() == 1234);
    wcscpy(w, L"hello from a Windows CE program\r\n");
    check(wcslen(w) == 33);
    OutputDebugStringW(L"hello from a Windows CE program\r\n");
    call_cost();
    return 0x600D0000 | fails;
}
