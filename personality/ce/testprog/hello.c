/* RetroPane's own Windows CE program (ADR-0043): what the CE personality
 * runs first. Built by cegcc like any homebrew program of the day, so its
 * image, its start-up code and its imports (by name) are the real thing
 * and none of it is anyone else's. It uses what every title of the games'
 * ranking imports (docs/research/api-backlog-games.md) and answers 0x600D
 * and the number of checks that failed. */
#include <windows.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>

BOOL VirtualCopy(LPVOID, LPVOID, DWORD, DWORD); /* (not in CeGCC's headers) */
#pragma GCC diagnostic ignored "-Wformat" /* (it reads `I64` as glibc does) */

static int fails;
static void check_at(int ok, int line)
{
    WCHAR said[] = L"hello: the check at line 0000 failed\r\n";
    int i;

    if (ok)
        return;
    fails++;
    for (i = 28; i >= 25; i--, line /= 10)
        said[i] = (WCHAR)('0' + line % 10);
    OutputDebugStringW(said);
}
#define check(ok) check_at(!!(ok), __LINE__)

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

/* Code that changes itself, as packed programs do: it answers 1, is
 * written over to answer 42, and the system is told. */
__asm__(".text\n.align 2\n.global changed\nchanged:\n"
        ".word 0xE3A00001\n.word 0xE12FFF1E\n");
extern int changed(void);

static void changes_itself(void)
{
    volatile DWORD *code = (volatile DWORD *)changed;

    check(changed() == 1);
    code[0] = 0xE3A0002A;
    check(FlushInstructionCache(GetCurrentProcess(), (void *)code, 8));
    check(changed() == 42);
}

/* Careful reads: good memory, none at all, code that can't be written,
 * and a range that starts well and ends badly. */
static void careful(void)
{
    static const char fixed[] = "constant";
    char here[8];

    check(!IsBadReadPtr(here, sizeof here) && !IsBadWritePtr(here, sizeof here));
    check(IsBadReadPtr(NULL, 1) && IsBadWritePtr(NULL, 1));
    check(!IsBadReadPtr(NULL, 0));
    check(!IsBadReadPtr(fixed, sizeof fixed) && IsBadWritePtr((void *)fixed, 1));
    check(IsBadReadPtr(here, 0x01000000) && IsBadReadPtr(here, 0xFFFFFFFF));
    check(!IsBadCodePtr((FARPROC)careful) && IsBadCodePtr((FARPROC)0xF0000000));
}

/* What games do to learn what the device has: a miss is a null, never an
 * end. And a thread's own words. */
static void asks(void)
{
    HMODULE core = LoadLibraryW(L"\\Windows\\CoreDLL.dll");
    DWORD (*ticks)(void) = (DWORD (*)(void))GetProcAddressW(core, L"GetTickCount");
    DWORD a, b;

    check(core != NULL && ticks != NULL && GetTickCount() - ticks() + 1000 < 2000);
    check((void *)GetProcAddressA(core, "GetTickCount") == (void *)ticks);
    check((void *)GetProcAddressA(core, (LPCSTR)535) == (void *)ticks);
    check(GetProcAddressW(core, L"NoSuchFunction") == NULL && GetLastError() == 127);
    check(LoadLibraryW(L"GamesSDK.dll") == NULL && GetLastError() == 126);
    check(GetModuleHandleW(NULL) == (HMODULE)0x10000 && FreeLibrary(core));
    a = TlsCall(0, 0);
    b = TlsCall(0, 0);
    check(a < 64 && b < 64 && a != b && TlsGetValue(a) == NULL);
    check(TlsSetValue(a, (void *)77) && TlsSetValue(b, (void *)88));
    check(TlsGetValue(a) == (void *)77 && TlsGetValue(b) == (void *)88);
    check(TlsCall(1, a) && !TlsCall(1, a) && !TlsSetValue(64, NULL));
}

/* Threads (up to eight, this one included), and all they wait for. */
static CRITICAL_SECTION gate;
static HANDLE go, done, turns[2];
static volatile int count, inside, order;
static DWORD word;

static DWORD WINAPI worker(LPVOID p)
{
    int i, seen;

    /* its own error, words and number, whatever the others do */
    check(TlsGetValue(word) == NULL && TlsSetValue(word, p));
    SetLastError((DWORD)p);
    check(WaitForSingleObject(go, 5000) == WAIT_OBJECT_0);
    for (i = 0; i < 20; i++) {
        EnterCriticalSection(&gate);
        check(inside++ == 0); /* never two in here */
        seen = count;
        if (i % 5 == 0)
            Sleep(1); /* the others run into the gate */
        count = seen + 1;
        inside--;
        LeaveCriticalSection(&gate);
    }
    check(GetLastError() == (DWORD)p && TlsGetValue(word) == p);
    ReleaseSemaphore(done, 1, NULL);
    return 100 + (DWORD)p;
}

/* Two threads, turn about: each step waits for the other. */
static DWORD WINAPI other(LPVOID p)
{
    volatile char deep[100000]; /* past 64 KiB, as CE's own stacks allow */
    int i;

    deep[0] = 1;
    for (i = 0; i < 1000; i++) {
        WaitForSingleObject(turns[1], INFINITE);
        check(order++ == 2 * i + 1);
        SetEvent(turns[0]);
    }
    ExitThread(deep[0] + 6);
    return 0;
}

static DWORD WINAPI holds(LPVOID mutex)
{
    check(!ReleaseMutex(mutex)); /* not its own to give */
    check(WaitForSingleObject(mutex, 10) == WAIT_TIMEOUT);
    SetEvent(go);
    check(WaitForSingleObject(mutex, 5000) == WAIT_OBJECT_0);
    return GetCurrentThreadId();
}

static DWORD WINAPI quick(LPVOID p)
{
    return (DWORD)p;
}

static void threads(void)
{
    static WCHAR line[] = L"hello: a switch costs 0000000 ns\r\n";
    HANDLE t[8], pair[2];
    LARGE_INTEGER a, b, hz;
    DWORD id, code, at;
    int i;

    InitializeCriticalSection(&gate);
    word = TlsCall(0, 0);
    go = CreateEventW(NULL, TRUE, FALSE, NULL);
    done = CreateSemaphoreW(NULL, 0, 7, NULL);
    check(go && done);
    for (i = 0; i < 7; i++) {
        t[i] = CreateThread(NULL, 0, worker, (LPVOID)(i + 1), 0, &id);
        check(t[i] != NULL && id != GetCurrentThreadId());
    }
    check(CreateThread(NULL, 0, quick, NULL, 0, NULL) == NULL); /* a ninth */
    check(GetExitCodeThread(t[0], &code) && code == STILL_ACTIVE);
    SetEvent(go);
    for (i = 0; i < 7; i++) {
        check(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0);
        check(WaitForSingleObject(t[i], 5000) == WAIT_OBJECT_0);
        check(GetExitCodeThread(t[i], &code) && code == 101 + i);
        check(CloseHandle(t[i]) && !CloseHandle(t[i]));
    }
    check(count == 140);
    check(WaitForSingleObject(done, 0) == WAIT_TIMEOUT);

    /* two that take turns, and what one turn costs */
    turns[0] = CreateEventW(NULL, FALSE, FALSE, NULL);
    turns[1] = CreateEventW(NULL, FALSE, FALSE, NULL);
    t[0] = CreateThread(NULL, 0, other, NULL, CREATE_SUSPENDED, NULL);
    Sleep(5);
    check(ResumeThread(t[0]) == 1);
    QueryPerformanceFrequency(&hz);
    QueryPerformanceCounter(&a);
    for (i = 0; i < 1000; i++) {
        check(order++ == 2 * i);
        SetEvent(turns[1]);
        WaitForSingleObject(turns[0], INFINITE);
    }
    QueryPerformanceCounter(&b);
    at = (DWORD)((b.QuadPart - a.QuadPart) * 1000000 / hz.QuadPart / 2);
    for (i = 28; i >= 22; i--, at /= 10)
        line[i] = (WCHAR)('0' + (int)(at % 10));
    OutputDebugStringW(line);
    check(WaitForSingleObject(t[0], 5000) == WAIT_OBJECT_0);
    check(GetExitCodeThread(t[0], &code) && code == 7);
    CloseHandle(t[0]);

    /* a mutex has an owner; whichever of several is ready first */
    ResetEvent(go);
    pair[0] = CreateMutexW(NULL, TRUE, L"hello");
    check(CreateMutexW(NULL, FALSE, L"hello") == pair[0]
        && GetLastError() == ERROR_ALREADY_EXISTS);
    pair[1] = go;
    t[0] = CreateThread(NULL, 0, holds, pair[0], 0, &id);
    check(SetThreadPriority(t[0], THREAD_PRIORITY_HIGHEST)
        && GetThreadPriority(t[0]) == THREAD_PRIORITY_HIGHEST);
    check(WaitForSingleObject(go, 5000) == WAIT_OBJECT_0);
    check(ReleaseMutex(pair[0]));
    check(WaitForSingleObject(t[0], 5000) == WAIT_OBJECT_0);
    check(GetExitCodeThread(t[0], &code) && code == id);
    CloseHandle(t[0]);
    ResetEvent(go);
    check(WaitForMultipleObjects(2, pair, FALSE, 5000) == WAIT_OBJECT_0);
    check(ReleaseMutex(pair[0]) && !ReleaseMutex(pair[0]));
    SetEvent(go);
    WaitForSingleObject(pair[0], 0);
    check(WaitForSingleObject((HANDLE)12345, 0) == WAIT_FAILED
        && GetLastError() == ERROR_INVALID_HANDLE);

    /* a wait's time, and many threads one after another */
    at = GetTickCount();
    check(WaitForSingleObject(turns[0], 30) == WAIT_TIMEOUT);
    check(GetTickCount() - at >= 30 && GetTickCount() - at < 500);
    for (i = 0; i < 100; i++) {
        t[0] = CreateThread(NULL, 0, quick, (LPVOID)i, 0, NULL);
        check(t[0] && WaitForSingleObject(t[0], 5000) == WAIT_OBJECT_0);
        check(GetExitCodeThread(t[0], &code) && code == (DWORD)i);
        CloseHandle(t[0]);
    }
}

/* The least urgent holds the gate and works; one more urgent does nothing
 * but keep busy; the most urgent waits for the gate, and must get it long
 * before the busy one is done. */
static volatile int busy;

static DWORD WINAPI low(LPVOID as_mutex)
{
    DWORD from;

    if (as_mutex)
        WaitForSingleObject(as_mutex, INFINITE);
    else
        EnterCriticalSection(&gate);
    SetEvent(turns[0]);
    for (from = GetTickCount(); GetTickCount() - from < 10;)
        ;
    if (as_mutex)
        ReleaseMutex(as_mutex);
    else
        LeaveCriticalSection(&gate);
    return 0;
}

static DWORD WINAPI middle(LPVOID p)
{
    DWORD from = GetTickCount();

    while (busy && GetTickCount() - from < 1000)
        ;
    return busy;
}

static void urgent(HANDLE mutex)
{
    HANDLE t[2];
    DWORD code;

    t[0] = CreateThread(NULL, 0, low, mutex, CREATE_SUSPENDED, NULL);
    t[1] = CreateThread(NULL, 0, middle, NULL, CREATE_SUSPENDED, NULL);
    SetThreadPriority(t[0], THREAD_PRIORITY_LOWEST);
    SetThreadPriority(t[1], THREAD_PRIORITY_BELOW_NORMAL);
    ResumeThread(t[0]);
    WaitForSingleObject(turns[0], INFINITE); /* it has the gate */
    busy = 1; /* here: the middle one may first run after all this */
    ResumeThread(t[1]);
    if (mutex) {
        check(WaitForSingleObject(mutex, 5000) == WAIT_OBJECT_0);
        ReleaseMutex(mutex);
    } else {
        EnterCriticalSection(&gate);
        LeaveCriticalSection(&gate);
    }
    busy = 0;
    WaitForSingleObject(t[0], 5000);
    WaitForSingleObject(t[1], 5000);
    check(GetExitCodeThread(t[1], &code) && code == 0);
    CloseHandle(t[0]);
    CloseHandle(t[1]);
}

/* The page at the end of a thread's stack is nobody's. */
static DWORD WINAPI edge(LPVOID p)
{
    char here, *end = (char *)((DWORD)&here & ~0x7FFFFu);

    check(IsBadReadPtr(end, 1) && IsBadWritePtr(end + 4095, 1));
    check(!IsBadWritePtr(end + 4096, 1));
    return 0;
}

/* A pulse lets go who waits now, and nobody after. */
static DWORD WINAPI pulsed(LPVOID e)
{
    return WaitForSingleObject(e, 5000);
}

static void pulses(void)
{
    HANDLE e = CreateEventW(NULL, TRUE, FALSE, NULL), t[2];
    DWORD code;
    int i;

    for (i = 0; i < 2; i++)
        t[i] = CreateThread(NULL, 0, pulsed, e, 0, NULL);
    Sleep(20);
    check(PulseEvent(e) && WaitForSingleObject(e, 0) == WAIT_TIMEOUT);
    for (i = 0; i < 2; i++) {
        check(WaitForSingleObject(t[i], 1000) == WAIT_OBJECT_0);
        check(GetExitCodeThread(t[i], &code) && code == WAIT_OBJECT_0);
        CloseHandle(t[i]);
    }
    CloseHandle(e);
}

/* A real fault, only when the emulator's check has written the letter over
 * (xtask emu/game.rs, `--ce-crash`): nothing may catch it. */
static volatile char crash[] = "hello: crash n";

/* The end every program built with Microsoft's tools makes: a jump to a
 * reserved address, "end the process" with this one's handle. */
static void ends(DWORD code)
{
    ((void (*)(DWORD, DWORD))0xF000F7F8)(0x42, code);
}

/* `to`: the file `name` of the folder this program is in. */
static WCHAR *beside(WCHAR *to, const WCHAR *name)
{
    DWORD n = GetModuleFileNameW(NULL, to, MAX_PATH);
    WCHAR *end;

    check(n != 0 && wcslen(to) == n);
    end = wcsrchr(to, L'\\');
    check(to[0] == L'\\' && end != NULL);
    wcscpy(end != NULL ? end + 1 : to, name);
    return to;
}

/* big.bin's byte at i (cargo xtask emu-game writes the same). */
static BYTE big_byte(DWORD i) { return (BYTE)(i * 7 + (i >> 8)); }

static int big_right(const BYTE *p, DWORD at, DWORD n)
{
    DWORD i;
    for (i = 0; i < n; i++)
        if (p[i] != big_byte(at + i))
            return 0;
    return 1;
}

#define BIG 100003

/* The files `saves` leaves; this start finds the last one's. */
#define SAVED 4
static int again;

static DWORD WINAPI reads_big(void *h)
{
    /* the same handle in two threads: each read whole, none torn */
    BYTE b[600];
    DWORD got, all = 0;
    while (ReadFile((HANDLE)h, b, sizeof b, &got, NULL) && got != 0) {
        DWORD i, first = 0;
        for (i = 1; i < got; i++)
            first += (BYTE)(b[i] - b[i - 1] - 7) > 1; /* 7 on, or 8 */
        check(first == 0);
        all += got;
    }
    return all;
}

/* The kernel's own call for a file's bytes, as a hostile program would make
 * it, past our libraries: `k` its place on the list. */
static DWORD raw_read(DWORD k, DWORD at, void *to, DWORD len)
{
    register DWORD r0 __asm__("r0") = k << 8 | 15;
    register DWORD r1 __asm__("r1") = at;
    register void *r2 __asm__("r2") = to;
    register DWORD r3 __asm__("r3") = len;
    register DWORD r7 __asm__("r7") = 22;
    __asm__ volatile("swi #0" : "+r"(r0)
                     : "r"(r1), "r"(r2), "r"(r3), "r"(r7) : "memory");
    return r0;
}

#define REFUSED(r) ((r) >= 0xFFFFFF00)

static void raw_reads(void)
{
    static DWORD b[8192 + 1];
    BYTE *p = (BYTE *)b;
    DWORD k, i, r, big = 0, found = 0, refused = 0;

    for (k = 0; k < 40; k++) {
        memset(b, 0xEE, 1024);
        r = raw_read(k, BIG & ~511, b, 512);
        refused += REFUSED(r);
        if (r == (BIG & 511)) {
            found++;
            big = k;
            check(big_right(p, BIG & ~511, r));
            /* what the block holds past the file's end isn't told */
            for (i = r; i < 512; i++)
                check(p[i] == 0);
            check(p[512] == 0xEE);
        }
    }
    /* six on the list, two of them folders; past it, nothing. (What an
     * earlier start saved is on it by now.) */
    check(found == 1 && refused == 40 - 4 - (again ? SAVED : 0));
    check(raw_read(big, 0, b, 32768) == 32768 && big_right(p, 0, 32768));
    check(REFUSED(raw_read(big, 0, b, 32772)));
    check(REFUSED(raw_read(big, 100, b, 512)));
    check(REFUSED(raw_read(big, 0, p + 1, 512)));
    check(REFUSED(raw_read(big, 0, b, 0)));
    check(REFUSED(raw_read(big, 0, (void *)0xFFFFFE00, 1024)));
    check(REFUSED(raw_read(big, 0, (void *)0xA0000000, 512)));
    check(raw_read(big, 0xFFFFFE00, b, 512) == 0);
}

/* Its own folder's files (the shell's list, the kernel's reads). */
static void files(void)
{
    WCHAR path[MAX_PATH];
    char narrow[MAX_PATH], line[40];
    WIN32_FIND_DATAW f;
    HANDLE h, t;
    DWORD got, high, n, code;
    BYTE *p = malloc(BIG + 8);
    LONG up;
    FILE *s;

    beside(path, L"DATA\\big.bin");
    h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    check(h != INVALID_HANDLE_VALUE && p != NULL);
    check(GetFileSize(h, &high) == BIG && high == 0);
    /* whole: straight from the card; no byte past the end written */
    memset(p, 0xEE, BIG + 8);
    check(ReadFile(h, p, BIG + 8, &got, NULL) && got == BIG);
    check(big_right(p, 0, BIG) && p[BIG] == 0xEE && p[BIG + 7] == 0xEE);
    check(ReadFile(h, p, 9, &got, NULL) && got == 0); /* the end is no error */
    /* crooked in the file and in memory */
    check(SetFilePointer(h, 777, NULL, FILE_BEGIN) == 777);
    memset(p, 0xEE, BIG + 8);
    check(ReadFile(h, p + 1, 70001, &got, NULL) && got == 70001);
    check(p[0] == 0xEE && big_right(p + 1, 777, 70001) && p[70002] == 0xEE);
    check(SetFilePointer(h, -3, NULL, FILE_END) == BIG - 3);
    check(ReadFile(h, p, 100, &got, NULL) && got == 3 && big_right(p, BIG - 3, 3));
    check(SetFilePointer(h, -1, NULL, FILE_BEGIN) == 0xFFFFFFFF
          && GetLastError() == ERROR_NEGATIVE_SEEK);
    up = 0;
    check(SetFilePointer(h, -BIG, (up = -1, &up), FILE_END) == 0 && up == 0);
    /* memory that isn't this program's to write: refused, and it lives */
    check(!ReadFile(h, (void *)0x100, 8192, &got, NULL) && got == 0);
    check(!ReadFile(h, (void *)0x78000000, 8192, &got, NULL));
    check(!ReadFile(h, (void *)0xC0000000, 8192, &got, NULL));
    /* one handle, two threads */
    check(SetFilePointer(h, 0, NULL, FILE_BEGIN) == 0);
    t = CreateThread(NULL, 0, reads_big, h, 0, NULL);
    n = reads_big(h);
    check(WaitForSingleObject(t, INFINITE) == WAIT_OBJECT_0);
    check(GetExitCodeThread(t, &code) && n + code == BIG);
    check(CloseHandle(t) && CloseHandle(h) && !CloseHandle(h));
    /* what isn't there, or isn't its to have */
    check(GetFileAttributesW(beside(path, L"none")) == 0xFFFFFFFF
          && GetLastError() == ERROR_FILE_NOT_FOUND);
    check(GetFileAttributesW(beside(path, L"data")) == FILE_ATTRIBUTE_DIRECTORY);
    beside(path, L"");
    path[wcslen(path) - 1] = 0;
    wcscpy(wcsrchr(path, L'\\') + 1, L"secret.txt");
    check(CreateFileW(path, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL)
          == INVALID_HANDLE_VALUE);
    check(CreateFileW(L"\\SD Card\\RPSYS\\SYSTEM.RPS", GENERIC_READ, 0, NULL,
                      OPEN_EXISTING, 0, NULL) == INVALID_HANDLE_VALUE);
    /* a search */
    h = FindFirstFileW(beside(path, L"data\\*.*"), &f);
    check(h != INVALID_HANDLE_VALUE);
    n = 0;
    do {
        if (wcscmp(f.cFileName, L"big.bin") == 0)
            n += f.nFileSizeLow == BIG;
        else if (wcscmp(f.cFileName, L"lines.txt") == 0)
            n += 10;
        else if (wcscmp(f.cFileName, L"empty") == 0)
            n += 100 * (f.nFileSizeLow == 0);
        else
            n += 1000;
    } while (FindNextFileW(h, &f));
    check(n == 111 && GetLastError() == ERROR_NO_MORE_FILES && FindClose(h));
    /* C's streams: text unless asked otherwise */
    beside(path, L"data\\lines.txt");
    for (n = 0; (narrow[n] = (char)path[n]) != 0; n++)
        ;
    s = fopen(narrow, "r");
    check(s != NULL && fgets(line, sizeof line, s) && strcmp(line, "one\n") == 0);
    check(fgets(line, 3, s) && strcmp(line, "tw") == 0 && !feof(s));
    check(fgetc(s) == 'o' && fgetc(s) == '\n' && fgetc(s) == '3');
    check(fgetc(s) == EOF && feof(s) && fclose(s) == 0);
    s = _wfopen(path, L"rb");
    check(s != NULL && fread(line, 2, 20, s) == 5 && feof(s));
    check(memcmp(line, "one\r\ntwo\r\n3", 11) == 0);
    check(fseek(s, 5, SEEK_SET) == 0 && !feof(s) && ftell(s) == 5 && fgetc(s) == 't');
    check(fclose(s) == 0);
    free(p);
}

/* The space set aside, asked for as a hostile program would. */
static DWORD raw_space(DWORD op, DWORD block, void *p, DWORD len)
{
    register DWORD r0 __asm__("r0") = op;
    register DWORD r1 __asm__("r1") = block;
    register void *r2 __asm__("r2") = p;
    register DWORD r3 __asm__("r3") = len;
    register DWORD r7 __asm__("r7") = 22;
    __asm__ volatile("swi #0" : "+r"(r0)
                     : "r"(r1), "r"(r2), "r"(r3), "r"(r7) : "memory");
    return r0;
}

static void raw_spaces(void)
{
    static DWORD b[8192], c[128];
    DWORD last = raw_space(18, 0, NULL, 0) * 8 - 1, op, i;

    check(last > 1000 && last < 100000);
    for (i = 0; i < 128; i++)
        c[i] = i * 0x01010101;
    /* (the last block: no file of these checks is there) */
    check(raw_space(17, last, c, 512) == 0 && raw_space(16, last, b, 512) == 0);
    check(memcmp(b, c, 512) == 0);
    for (op = 16; op <= 17; op++) {
        check(REFUSED(raw_space(op, last, b, 1024)));
        check(REFUSED(raw_space(op, last + 1, b, 512)));
        check(REFUSED(raw_space(op, 0xFFFFFFFF, b, 512)));
        check(REFUSED(raw_space(op, 0xFFFFFFF8, b, 8192)));
        check(REFUSED(raw_space(op, last, b, 100)));
        check(REFUSED(raw_space(op, 100, b, 32768 + 512)));
        check(REFUSED(raw_space(op, last, (BYTE *)b + 2, 512)));
        check(REFUSED(raw_space(op, last, (void *)0xC0000000, 512)));
        check(REFUSED(raw_space(op, last, (void *)0xA0000000, 512)));
    }
}

static HANDLE open_file(const WCHAR *name, DWORD access, DWORD how)
{
    WCHAR path[MAX_PATH];
    return CreateFileW(beside(path, name), access, 0, NULL, how, 0, NULL);
}

static DWORD all_of(const WCHAR *name, BYTE *to, DWORD room)
{
    DWORD got = 0;
    HANDLE h = open_file(name, GENERIC_READ, OPEN_EXISTING);
    if (h == INVALID_HANDLE_VALUE)
        return 0xFFFFFFFF;
    check(ReadFile(h, to, room, &got, NULL) && CloseHandle(h));
    return got;
}

/* slot.sav as `saves` leaves it: 9000 bytes, the last 3000 zeros. */
static int slot_right(const BYTE *p, DWORD n)
{
    DWORD i;
    if (n != 9000 || !big_right(p, 0, 5000) || memcmp(p + 5000, "new", 3) != 0
        || !big_right(p + 5003, 5003, 6000 - 5003))
        return 0;
    for (i = 6000; i < n; i++)
        if (p[i] != 0)
            return 0;
    return 1;
}

/* Files written, changed, renamed and taken away; the last start's found. */
static void saves(void)
{
    WCHAR path[MAX_PATH], to[MAX_PATH];
    char log[MAX_PATH];
    BYTE *p = malloc(BIG + 8), *q = malloc(BIG + 8);
    HANDLE h;
    DWORD n, i;
    FILE *s;

    check(p != NULL && q != NULL);
    for (i = 0; i < BIG; i++)
        p[i + 1] = big_byte(i);
    again = GetFileAttributesW(beside(path, L"saves")) != 0xFFFFFFFF;
    if (again) {
        /* put in place after the last start, the open one with them */
        check(slot_right(q, all_of(L"SAVES\\slot.sav", q, BIG)));
        check(all_of(L"saves\\open.sav", q, BIG) == 5 && memcmp(q, "still", 5) == 0);
        check(all_of(L"saves\\turn", q, BIG) == 2 && memcmp(q, "ab", 2) == 0);
        check(DeleteFileW(beside(path, L"saves\\slot.sav")));
    }
    check(CreateDirectoryW(beside(path, L"saves"), NULL) == !again);
    check(!CreateDirectoryW(path, NULL) && GetLastError() == ERROR_ALREADY_EXISTS);
    check(open_file(L"none\\x", GENERIC_WRITE, CREATE_ALWAYS) == INVALID_HANDLE_VALUE
          && GetLastError() == ERROR_PATH_NOT_FOUND);
    check(open_file(L"saves\\slot.sav", GENERIC_WRITE, OPEN_EXISTING)
              == INVALID_HANDLE_VALUE
          && GetLastError() == ERROR_FILE_NOT_FOUND);
    /* whole, from a crooked place; read back through the same handle */
    h = open_file(L"saves\\slot.sav", GENERIC_READ | GENERIC_WRITE, CREATE_NEW);
    check(h != INVALID_HANDLE_VALUE);
    check(WriteFile(h, p + 1, 777, &n, NULL) && n == 777);
    check(WriteFile(h, p + 778, BIG - 777, &n, NULL) && n == BIG - 777);
    check(GetFileSize(h, NULL) == BIG);
    check(SetFilePointer(h, 0, NULL, FILE_BEGIN) == 0);
    check(ReadFile(h, q, BIG + 8, &n, NULL) && n == BIG && big_right(q, 0, BIG));
    check(open_file(L"saves\\slot.sav", GENERIC_WRITE, OPEN_EXISTING)
              == INVALID_HANDLE_VALUE
          && GetLastError() == ERROR_SHARING_VIOLATION);
    check(FlushFileBuffers(h) && CloseHandle(h));
    check(open_file(L"saves\\slot.sav", GENERIC_WRITE, CREATE_NEW)
              == INVALID_HANDLE_VALUE
          && GetLastError() == ERROR_FILE_EXISTS);
    /* three bytes of it changed, cut short, made longer again */
    h = open_file(L"saves\\slot.sav", GENERIC_READ | GENERIC_WRITE, OPEN_EXISTING);
    check(SetFilePointer(h, 5000, NULL, FILE_BEGIN) == 5000);
    check(WriteFile(h, "new", 3, &n, NULL) && n == 3 && GetFileSize(h, NULL) == BIG);
    check(SetFilePointer(h, 6000, NULL, FILE_BEGIN) == 6000 && SetEndOfFile(h));
    check(SetFilePointer(h, 9000, NULL, FILE_BEGIN) == 9000 && SetEndOfFile(h));
    check(CloseHandle(h));
    check(slot_right(q, all_of(L"saves\\slot.sav", q, BIG)));
    /* written aside, then renamed over: as careful games save */
    h = open_file(L"saves\\turn.tmp", GENERIC_WRITE, CREATE_ALWAYS);
    check(WriteFile(h, "ab", 2, &n, NULL) && CloseHandle(h));
    beside(path, L"saves\\turn.tmp");
    beside(to, L"saves\\turn");
    if (again)
        check(!MoveFileW(path, to) && GetLastError() == ERROR_ALREADY_EXISTS
              && DeleteFileW(to));
    check(MoveFileW(path, to) && GetFileAttributesW(path) == 0xFFFFFFFF);
    check(all_of(L"saves\\turn", q, BIG) == 2 && memcmp(q, "ab", 2) == 0);
    /* one of the card's own, there and back */
    beside(path, L"data\\big.bin");
    beside(to, L"saves\\big.bin");
    check(MoveFileW(path, to) && !DeleteFileW(path));
    check(all_of(L"saves\\big.bin", q, BIG + 8) == BIG && big_right(q, 0, BIG));
    check(MoveFileW(to, path));
    check(all_of(L"data\\big.bin", q, BIG + 8) == BIG && big_right(q, 0, BIG));
    /* C's, in text: a line more each start */
    beside(path, L"saves\\log.txt");
    for (n = 0; (log[n] = (char)path[n]) != 0; n++)
        ;
    s = fopen(log, "a");
    check(s != NULL && fputs("li", s) >= 0 && fputc('n', s) == 'n');
    check(fwrite("e\n", 1, 2, s) == 2 && fflush(s) == 0 && fclose(s) == 0);
    n = all_of(L"saves\\log.txt", q, BIG);
    check(n == (again ? 12 : 6) && memcmp(q + n - 6, "line\r\n", 6) == 0);
    /* not its to write */
    h = open_file(L"data\\big.bin", GENERIC_READ, OPEN_EXISTING);
    check(!WriteFile(h, "x", 1, &n, NULL) && n == 0
          && GetLastError() == ERROR_ACCESS_DENIED && CloseHandle(h));
    beside(path, L"");
    path[wcslen(path) - 1] = 0;
    wcscpy(wcsrchr(path, L'\\') + 1, L"secret.txt");
    /* outside its folder: made inside it, and the one there is as it was
     * (whoever runs this looks) */
    h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
    check(h != INVALID_HANDLE_VALUE && WriteFile(h, "mine", 4, &n, NULL)
          && CloseHandle(h));
    check(all_of(L"secret.txt", q, BIG) == 4 && memcmp(q, "mine", 4) == 0);
    check(DeleteFileW(beside(path, L"secret.txt"))
          && GetFileAttributesW(path) == 0xFFFFFFFF);
    /* never closed: Windows closes it as the program ends */
    h = open_file(L"saves\\open.sav", GENERIC_WRITE, CREATE_ALWAYS);
    check(WriteFile(h, "still", 5, &n, NULL) && n == 5);
    free(p);
    free(q);
}

/* How Microsoft's older compilers cross into the system and back: moves into
 * the program counter, which only work between ARM code (the processor
 * switches to Thumb on `bx` and on loads). */
extern int old_by_value(const void *a, const void *b);
extern unsigned old_strlen(unsigned (*f)(const char *), const char *s);
__asm__(".text\n .align 2\n .arm\n"
        ".globl old_by_value\n"
        "old_by_value: ldr r0, [r0]\n ldr r1, [r1]\n sub r0, r0, r1\n mov pc, lr\n"
        ".globl old_strlen\n"
        "old_strlen: str lr, [sp, #-4]!\n mov r3, r0\n mov r0, r1\n"
        " mov lr, pc\n mov pc, r3\n ldr lr, [sp], #4\n mov pc, lr\n");

static int listed(char *to, size_t n, const char *f, ...)
{
    va_list a;
    int r;
    va_start(a, f);
    r = _vsnprintf(to, n, f, a);
    va_end(a);
    return r;
}

static void prints(void)
{
    char s[128];
    WCHAR w[64], path[MAX_PATH];
    int n[5] = { 5, 1, 4, 2, 3 };
    unsigned (*volatile len)(const char *) = (void *)
        GetProcAddressW(GetModuleHandleW(L"coredll.dll"), L"strlen");
    FILE *f;

    check(sprintf(s, "%d %s %08lX %c", -5, "five", 0xABCUL, 'x') == 18);
    check(strcmp(s, "-5 five 00000ABC x") == 0);
    /* (an eight-byte argument after one word: no gap in Windows CE) */
    sprintf(s, "%d %.2f %I64d %d", 1, 2.345, -3000000000LL, 4);
    check(strcmp(s, "1 2.35 -3000000000 4") == 0);
    memset(s, 'z', sizeof s);
    check(_snprintf(s, 4, "%s", "abcdef") < 0 && memcmp(s, "abcdz", 5) == 0);
    check(listed(s, sizeof s, "%s-%S", "a", L"b") == 3 && strcmp(s, "a-b") == 0);
    check(wsprintfW(w, L"%s %d%%", L"wide", 9) == 7);
    check(wcscmp(w, L"wide 9%") == 0);
    beside(path, L"print.txt");
    f = _wfopen(path, L"w+b");
    check(f != NULL);
    if (f) {
        check(fprintf(f, "%05d\n", 42) == 6);
        check(fseek(f, 0, SEEK_SET) == 0 && fgets(s, sizeof s, f) != NULL);
        check(strcmp(s, "00042\n") == 0);
        fclose(f);
        check(DeleteFileW(path));
    }
    check(len != NULL && old_strlen(len, "seven..") == 7);
    qsort(n, 5, sizeof n[0], old_by_value);
    check(n[0] == 1 && n[4] == 5);
}

static void own_pages(void)
{
    BYTE *p = VirtualAlloc(NULL, 200000, MEM_RESERVE, PAGE_NOACCESS), *q;
    SYSTEMTIME a, b;

    check(p != NULL);
    q = VirtualAlloc(p + 5000, 100, MEM_COMMIT, PAGE_READWRITE);
    check(q == p + 4096 && q[0] == 0 && q[4095] == 0);
    q[0] = 1;
    check(VirtualAlloc(p, 8192, MEM_COMMIT, PAGE_READWRITE) == p && q[0] == 1);
    SetLastError(0);
    check(!VirtualCopy(p, (void *)(0x40E00000 >> 8), 4096,
                       PAGE_READWRITE | PAGE_NOCACHE | PAGE_PHYSICAL));
    check(GetLastError() == ERROR_ACCESS_DENIED);
    check(VirtualFree(p, 0, MEM_RELEASE) && !VirtualFree(p, 0, MEM_RELEASE));
    GetLocalTime(&a);
    Sleep(20);
    GetLocalTime(&b);
    check(a.wYear >= 2020 && a.wMonth >= 1 && a.wMonth <= 12 && a.wDay >= 1);
    check(memcmp(&a, &b, sizeof a) != 0);
}

/* More of everything at once than a table of 16, 32 or 64 has: Windows CE
 * has no such ends, and Warcraft II asks for a mapping for every picture. */
static void many(void)
{
    enum { N = 200 };
    static HANDLE map[N], set[N], file[N];
    static DWORD *view[N];
    WCHAR path[MAX_PATH];
    int i, j, good = 0;

    GetModuleFileNameW(NULL, path, MAX_PATH);
    for (i = 0; i < N; i++) {
        map[i] = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE,
                                    0, 8192, NULL);
        view[i] = MapViewOfFile(map[i], FILE_MAP_ALL_ACCESS, 0, 0, 0);
        if (view[i])
            view[i][2047] = i;
        set[i] = CreateEventW(NULL, TRUE, i % 3 == 0, NULL);
        file[i] = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL,
                              OPEN_EXISTING, 0, NULL);
        for (j = 0; j < i; j += 37)
            good += set[i] != set[j] && file[i] != file[j] && map[i] != map[j];
    }
    for (i = 0; i < N; i++)
        good -= i / 37 + (i % 37 != 0);
    check(good == 0);
    for (i = 0; i < N; i++) {
        DWORD mz = 0, n = 0;

        good += view[i] && view[i][2047] == (DWORD)i;
        good += WaitForSingleObject(set[i], 0)
            == (i % 3 == 0 ? WAIT_OBJECT_0 : WAIT_TIMEOUT);
        good += ReadFile(file[i], &mz, 2, &n, NULL) && mz == 0x5A4D;
    }
    check(good == 3 * N);
    for (good = i = 0; i < N; i++)
        good += UnmapViewOfFile(view[i]) && CloseHandle(map[i])
            && CloseHandle(set[i]) && CloseHandle(file[i])
            && !CloseHandle(set[i]) && !CloseHandle(file[i]);
    check(good == N);
    set[0] = CreateEventW(NULL, TRUE, TRUE, NULL); /* a place used again */
    check(set[0] && WaitForSingleObject(set[0], 0) == WAIT_OBJECT_0
          && CloseHandle(set[0]));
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
    files();
    saves();
    raw_reads();
    raw_spaces();
    prints();
    many();
    own_pages();
    changes_itself();
    call_cost();
    careful();
    asks();
    threads();
    pulses();
    urgent(NULL);
    urgent(CreateMutexW(NULL, FALSE, NULL));
    WaitForSingleObject(CreateThread(NULL, 0, edge, NULL, 0, NULL), 5000);
    if (crash[13] == 'y')
        *(volatile DWORD *)4 = 1;
    ends(0x600D0000 | fails);
    return 0x0BAD0000; /* it came back */
}
