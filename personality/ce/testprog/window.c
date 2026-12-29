/* RetroPane's own Windows CE program with a window (ADR-0043): what a game
 * of the day does to draw. It makes a window over the whole screen, draws in
 * a picture of its own (a DIB section), puts that on the screen in WM_PAINT,
 * follows the stylus and the buttons, times its own drawing and ends when it
 * is told to close, or by itself after a while. Answers 0x600D and the
 * number of checks that failed. */
#include <windows.h>

static int fails, painted, taps, keys, w, h;
static HDC mem;
static unsigned short *bits;

static void check_at(int ok, int line)
{
    WCHAR said[] = L"window: the check at line 0000 failed\r\n";
    int i;

    if (ok)
        return;
    fails++;
    for (i = 29; i >= 26; i--, line /= 10)
        said[i] = (WCHAR)('0' + line % 10);
    OutputDebugStringW(said);
}
#define check(ok) check_at(!!(ok), __LINE__)

static void say(const WCHAR *what, unsigned n)
{
    WCHAR line[96];

    wsprintfW(line, L"window: %s %u\r\n", what, n);
    OutputDebugStringW(line);
}

/* A picture as games make them: every pixel worked out, its rows one after
 * another. */
static void draw(int t)
{
    unsigned short *p = bits;
    int x, y;

    for (y = 0; y < h; y++)
        for (x = 0; x < w; x++)
            *p++ = (unsigned short)(((x + t) & 0xF8) << 8 | ((y + t) & 0xFC) << 3
                                    | ((x ^ y) & 0xF8) >> 3);
}

static LRESULT CALLBACK proc(HWND win, UINT m, WPARAM a, LPARAM b)
{
    PAINTSTRUCT ps;
    RECT r;
    HDC dc;

    switch (m) {
    case WM_CREATE:
        check(((CREATESTRUCTW *)b)->lpCreateParams == (void *)0x1234);
        return 0;
    case WM_PAINT:
        dc = BeginPaint(win, &ps);
        BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        GetClientRect(win, &r);
        r.bottom = r.top + h / 8;
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(255, 255, 255));
        DrawTextW(dc, L"An old program\nin its own window", -1, &r, DT_CENTER);
        SelectObject(dc, GetStockObject(WHITE_PEN));
        SelectObject(dc, GetStockObject(NULL_BRUSH));
        Rectangle(dc, 4, h / 2, w - 4, h - 4);
        EndPaint(win, &ps);
        painted++;
        return 0;
    case WM_LBUTTONDOWN:
        taps++;
        say(L"tap at x", LOWORD(b));
        say(L"tap at y", HIWORD(b));
        return 0;
    case WM_KEYDOWN:
        keys++;
        say(L"key", (unsigned)a);
        return 0;
    case WM_TIMER:
        DestroyWindow(win);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(win, m, a, b);
}

int WINAPI WinMain(HINSTANCE me, HINSTANCE was, LPWSTR args, int how)
{
    struct {
        BITMAPINFOHEADER h;
        DWORD masks[3];
    } info;
    WNDCLASSW wc;
    HWND win;
    HBITMAP dib;
    HDC dc;
    MSG m;
    DWORD from;
    int i;

    w = GetSystemMetrics(SM_CXSCREEN);
    h = GetSystemMetrics(SM_CYSCREEN);
    say(L"the screen's width", w);
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.hInstance = me;
    wc.hbrBackground = GetStockObject(BLACK_BRUSH);
    wc.lpszClassName = L"rp-window";
    check(RegisterClassW(&wc));

    memset(&info, 0, sizeof info);
    info.h.biSize = sizeof info.h;
    info.h.biWidth = w;
    info.h.biHeight = -h;
    info.h.biPlanes = 1;
    info.h.biBitCount = 16;
    info.h.biCompression = BI_BITFIELDS;
    info.masks[0] = 0xF800;
    info.masks[1] = 0x07E0;
    info.masks[2] = 0x001F;
    mem = CreateCompatibleDC(NULL);
    dib = CreateDIBSection(mem, (BITMAPINFO *)&info, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    check(dib && bits);
    SelectObject(mem, dib);
    draw(0);

    win = CreateWindowExW(0, L"rp-window", L"Window", WS_VISIBLE | WS_POPUP, 0, 0, w, h, NULL,
                          NULL, me, (void *)0x1234);
    check(win && IsWindowVisible(win) && GetFocus() == win);
    UpdateWindow(win);
    check(painted == 1);
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageW(&m);
    dc = GetDC(NULL);
    check(GetPixel(dc, w - 1, 4) == GetPixel(mem, w - 1, 4));

    /* What a frame costs: worked out, copied, and shown. */
    from = GetTickCount();
    for (i = 0; i < 100; i++) {
        BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        PeekMessageW(&m, NULL, WM_USER, WM_USER, PM_NOREMOVE);
    }
    say(L"us a frame put on the screen", (GetTickCount() - from) * 10);
    from = GetTickCount();
    for (i = 0; i < 200000; i++)
        GetFocus();
    say(L"ns a call of a window function", (GetTickCount() - from) * 5);
    ReleaseDC(NULL, dc);
    InvalidateRect(win, NULL, FALSE);

    SetTimer(win, 1, 8000, NULL);
    while (GetMessageW(&m, NULL, 0, 0)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    say(L"taps", taps);
    say(L"keys", keys);
    check(!IsWindow(win));
    return 0x600D0000 | fails;
}
