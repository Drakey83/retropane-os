/*
 * rp-wmprobe: the Windows Mobile probe and baseline suite (2026-10-23:
 * one program on the card, run from Windows Mobile, one log: every
 * baseline the gate's lines want from Windows Mobile, and probes of how
 * Windows Mobile sets the hardware up).
 *
 * v2, every launch, in order (each module's lines start with its name):
 *   env     Windows Mobile's version, memory, uptime, the running programs
 *           (a shell such as SPB shows here);
 *   pxa     the PXA270's clock, memory-timing, power, LCD and GPIO
 *           registers as Windows Mobile leaves them, the core-voltage pins
 *           (GPIO3, 4, 38) decoded;
 *   2700g   all 146 named 2700G registers below the MBX block;
 *   reg     every value of Dell's display driver key;
 *   hop     the 4 KiB page hop (gate line CPU V7): a random walk over 8 MiB,
 *           one word a page, against the same walk over 32 KiB and 256 KiB;
 *   vram    CPU reads of 2700G memory (256 KiB, the best of three);
 *   gl      3D through Dell's libGLES_CL: clear, flat, Gouraud, RGB565
 *           texture nearest and bilinear, ARGB8888 texture, translucent,
 *           two translucent textured layers, 2,000 small triangles; each 20
 *           frames timed (glFinish), the first and last read back and
 *           compared; glReadPixels and eglSwapBuffers timed;
 *   bench   rp-wmbench run beside it ("suite": no questions, its own folder
 *           only): CPU, memory, threads, SHA-256, 2D drawing, the card;
 *           its rows copied into this log;
 *   div1    module 1 below, last.
 * A second launch (after module 1's soft reset) repeats everything at Dell's
 * divide-1 setting.
 *
 * v3 (2026-10-23): after module 1's draws, in both runs, the chip's
 * complete register state as Dell's driver leaves it (log_state: the
 * system block's named registers, the unnamed ones Dell writes, the MBX
 * block's reset, status, interrupt, render and tile-accelerator
 * registers), for test G5 to copy under RetroPane's loader.
 *
 * v4 (2026-10-23): then the 2700G's whole 16 MiB local memory to the card
 * (rp-wmprobe-div2-vram.bin in run 1, -div1- in run 2), Dell's frame in it,
 * for test G7 to replay (capture()).
 *
 * v5 (2026-10-23): first every word of both 2700G register blocks and the
 * PXA27x's clock, memory and GPIO registers (log_full), for test G9's diff
 * with the loader's.
 *
 * v6 (2026-10-23, test W1): then Dell's frame rendered again in place the way
 * RetroPane's loader starts a render (rerender: the target blanked, 0x680
 * written, the chip left alone, the picture held to the user's). The probe's
 * only writes to the chip besides Dell's own registry value: the target (put
 * back after) and the start register.
 *
 * v7 (2026-10-24, test W2): then RetroPane's set-up steps applied to Dell's
 * chip one at a time before the same re-render (w2: the 3D clock off and on;
 * the parameter memory set up our way; the core reset our way and set up),
 * each held to the picture. These write the MBX core's registers and the
 * page table: the probe asks for a soft reset after either run anyway.
 *
 * v8 (2026-10-24, test H1): then HaRET's hardware writes before its jump
 * applied one at a time the same way (haret_steps).
 *
 * v9 (2026-10-24, test W3): H1 done (right after every HaRET write); then
 * every page of local memory Dell's render doesn't read overwritten, zeros
 * then 0x5A5A5A5A, before the re-render (w3).
 *
 * Module 1, divide 1 under Dell's own driver. Intel's datasheet lists the
 * 2700G's graphics clock divider as 1, 2 or 4 (graphics clock 13-75 MHz),
 * and Dell's driver picks divide 1 itself when its CoreClock setting is at
 * or under 75 MHz (docs/hw/2700g.md: the divider choice at 0x021204f8,
 * the 75,000,000 threshold at 0x02120724; CoreClock in Hz, Dell's default
 * 133,000,000 clamped to the X51v memory's 100 MHz). RetroPane's own
 * renderer draws Gouraud wrong at divide 1 at every speed (runs GC2D-GC2W);
 * this asks whether Dell's driver does too.
 *
 * Two runs, a soft reset between:
 *   run 1 (CoreClock absent: Windows Mobile's 99.67 MHz, divide 2): the
 *     clock registers logged; a smooth-shaded quad drawn 20 times through
 *     Dell's libGLES_CL and read back (glReadPixels), each timed and
 *     compared with the first; the first saved as the reference; then
 *     CoreClock set to 75,000,000.
 *   run 2 (CoreClock 75,000,000): the value deleted first (the next reset
 *     is back to normal whatever happens), the registers logged (is it
 *     divide 1?), the same 20 draws compared with each other and with run
 *     1's reference, the render-table registers logged.
 *
 * Observation only otherwise (docs/CLEANROOM.md): registers mapped
 * read-only and uncached; the one write is Dell's documented registry value.
 * The log is rp-wmprobe.txt next to the program; the pictures
 * rp-wmprobe-ref.bin and rp-wmprobe-div1.bin (480 x 640 RGBA). Built by
 * `cargo xtask wmbench`.
 * */

#define _WIN32_WCE 0x0501
#include <windows.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include <tlhelp32.h>

#include "rp-2700g-regs.h"

/* Windows CE's flag for a process list without heap lists (tlhelp32.h on
 * CE; cegcc's header lacks it). */
#ifndef TH32CS_SNAPNOHEAPS
#define TH32CS_SNAPNOHEAPS 0x40000000
#endif

BOOL VirtualCopy(LPVOID dest, LPVOID src, DWORD size, DWORD protect);

#define SYS_PHYS 0x0FFE0000UL
#define MBX_PHYS 0x0FFE4000UL
#define RENDERS 20
#define CORECLOCK_DIV1 75000000UL
#define KEY L"Drivers\\Display\\PowerVR"

static LARGE_INTEGER freq;
static HANDLE logf_ = INVALID_HANDLE_VALUE;
static WCHAR dir[MAX_PATH];
static HWND win;
static int w, h;

static void out(const char *fmt, ...)
{
    char line[400];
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
    FlushFileBuffers(logf_);
}

static unsigned long us_since(unsigned long long t0)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (unsigned long)(((unsigned long long)t.QuadPart - t0) * 1000000ULL /
                           (unsigned long long)freq.QuadPart);
}

static unsigned long long ticks(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (unsigned long long)t.QuadPart;
}

/* Physical memory mapped read-only and uncached. */
static volatile unsigned long *map_phys(DWORD phys, DWORD size)
{
    void *v = VirtualAlloc(NULL, size, MEM_RESERVE, PAGE_NOACCESS);
    if (!v)
        return NULL;
    if (!VirtualCopy(v, (void *)(phys >> 8), size, PAGE_READONLY | PAGE_NOCACHE | PAGE_PHYSICAL)) {
        out("# map %08lx: VirtualCopy failed, error %lu", (unsigned long)phys,
            (unsigned long)GetLastError());
        VirtualFree(v, 0, MEM_RELEASE);
        return NULL;
    }
    return (volatile unsigned long *)v;
}

/* v6: physical memory mapped read-write and uncached (the re-render's
 * target and start register only). */
static volatile unsigned long *map_phys_rw(DWORD phys, DWORD size)
{
    void *v = VirtualAlloc(NULL, size, MEM_RESERVE, PAGE_NOACCESS);
    if (!v)
        return NULL;
    if (!VirtualCopy(v, (void *)(phys >> 8), size, PAGE_READWRITE | PAGE_NOCACHE | PAGE_PHYSICAL)) {
        out("# map rw %08lx: VirtualCopy failed, error %lu", (unsigned long)phys,
            (unsigned long)GetLastError());
        VirtualFree(v, 0, MEM_RELEASE);
        return NULL;
    }
    return (volatile unsigned long *)v;
}

/* ---- the registers -------------------------------------------------- */

static volatile unsigned long *sys, *mbx;

static const struct { const char *name; unsigned long off; } clock_regs[] = {
    {"SYSCFG", 0x000}, {"SYSCLKSRC", 0x02C}, {"COREPLL", 0x038}, {"DISPPLL", 0x03C},
    {"PLLSTAT", 0x040}, {"MEMCLK", 0x04C}, {"M24CLK", 0x050}, {"MBXCLK", 0x054},
    {"SDCLK", 0x058}, {"LMTYPE", 0x1014}, {"LMTIM", 0x1018}, {"LMREFRESH", 0x101C},
};

/* The render table's words (each read safely under RetroPane's loader,
 * run GC2R), 0x6D0 left out (never read). */
static const unsigned long table_regs[] = {
    0x608, 0x60C, 0x610, 0x614, 0x618, 0x61C, 0x644, 0x648, 0x64C,
    0x650, 0x654, 0x658, 0x65C, 0x660, 0x674, 0x6D8, 0x6DC,
};

static void log_clocks(const char *when)
{
    unsigned i;
    unsigned long pll, m, n, p, div;
    if (!sys) {
        out("%s: the 2700G's registers not mapped", when);
        return;
    }
    for (i = 0; i < sizeof clock_regs / sizeof clock_regs[0]; i++)
        out("%s: %s (0x%03lx) 0x%08lx", when, clock_regs[i].name, clock_regs[i].off,
            sys[clock_regs[i].off / 4]);
    pll = sys[0x038 / 4];
    m = pll >> 7 & 63;
    n = pll >> 4 & 7;
    p = pll >> 1 & 7;
    div = (sys[0x054 / 4] >> 2 & 3) + 1;
    if (n)
        out("%s: the system clock %lu kHz, the MBX cores at divide %lu = %lu kHz", when,
            13000UL * m / (n << p), div, 13000UL * m / (n << p) / div);
}

static void log_table(const char *when)
{
    unsigned i;
    if (!mbx)
        return;
    for (i = 0; i < sizeof table_regs / sizeof table_regs[0]; i++)
        out("%s: MBX 0x%03lx 0x%08lx", when, table_regs[i], mbx[table_regs[i] / 4]);
}

/* v3 (2026-10-23, the method, step 2): the chip's complete state as
 * Dell's driver leaves it after its draws, for test G5 to copy under
 * RetroPane's loader. Every named system-block register (the display
 * block left out: reading it froze Windows Mobile), the system-block
 * registers Dell's driver writes that have no Linux name (0x300, 0x304,
 * the resets 0xC0-0xC8), and the MBX core's block: the reset 0x080, the
 * status and interrupt registers, the whole render block 0x600-0x6FC
 * (read under the loader by run GC3T) and the tile accelerator's
 * 0x800-0x87C. Each line is written and flushed before the next read, so
 * a read that freezes the device names itself in the log. The registers
 * are read, never written. */
static void log_state(const char *when)
{
    static const unsigned long sys_extra[] = {0x0C0, 0x0C4, 0x0C8, 0x300, 0x304};
    static const unsigned long mbx_single[] = {0x080, 0x12C, 0x130, 0x134};
    unsigned i;
    unsigned long off;
    if (!sys || !mbx) {
        out("%s: state not read (registers not mapped)", when);
        return;
    }
    out("%s: state follows (SYS = the system block at 0x0FFE0000, MBX = the core's at 0x0FFE4000)", when);
    for (i = 0; i < sizeof named_2700g / sizeof named_2700g[0]; i++) {
        if (named_2700g[i].off >= 0x2000)
            continue;
        out("%s: SYS %s (0x%04lx) 0x%08lx", when, named_2700g[i].name, named_2700g[i].off,
            sys[named_2700g[i].off / 4]);
    }
    for (i = 0; i < sizeof sys_extra / sizeof sys_extra[0]; i++)
        out("%s: SYS (0x%04lx) 0x%08lx", when, sys_extra[i], sys[sys_extra[i] / 4]);
    for (i = 0; i < sizeof mbx_single / sizeof mbx_single[0]; i++)
        out("%s: MBX 0x%03lx 0x%08lx", when, mbx_single[i], mbx[mbx_single[i] / 4]);
    for (off = 0x600; off <= 0x6FC; off += 4)
        out("%s: MBX 0x%03lx 0x%08lx", when, off, mbx[off / 4]);
    for (off = 0x800; off <= 0x87C; off += 4)
        out("%s: MBX 0x%03lx 0x%08lx", when, off, mbx[off / 4]);
    out("%s: state end", when);
}

/* v4 (2026-10-23, test G7): the 2700G's whole 16 MiB local memory copied to
 * the card right after Dell's draws, the frame still in it (objects, lists,
 * region array, target), for the PC to take the frame out and G7 to replay
 * it word for word under RetroPane's loader. Read-only and uncached, a 1
 * MiB slice at a time into RAM and then to the file (the card's driver
 * never reads the chip's memory itself), as rp-wm3d copied DoomGLES's. The
 * registers saying where the frame lies are in log_state's lines. */
static void capture(const WCHAR *name)
{
    WCHAR path[MAX_PATH];
    HANDLE f;
    DWORD n = 0, total = 0;
    unsigned long off;
    unsigned long long t0 = ticks();
    unsigned char *buf = (unsigned char *)malloc(1UL << 20);
    char aname[64];
    int k;
    for (k = 0; name[k] && k < 63; k++)
        aname[k] = (char)name[k];
    aname[k] = 0;
    if (!buf) {
        out("capture: no 1 MiB of RAM: not captured");
        return;
    }
    _snwprintf(path, MAX_PATH, L"%s\\%s", dir, name);
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        out("capture: %s not created, error %lu", aname, (unsigned long)GetLastError());
        free(buf);
        return;
    }
    for (off = 0; off < (16UL << 20); off += 1UL << 20) {
        volatile unsigned long *m = map_phys(0x0C000000UL + off, 1UL << 20);
        unsigned long i;
        if (!m)
            break;
        for (i = 0; i < (1UL << 20) / 4; i++)
            ((unsigned long *)buf)[i] = m[i];
        VirtualFree((void *)m, 0, MEM_RELEASE);
        if (!WriteFile(f, buf, 1UL << 20, &n, NULL) || n != (1UL << 20))
            break;
        total += n;
    }
    CloseHandle(f);
    free(buf);
    out("capture: %s, %lu bytes of the 2700G's 16 MiB local memory in %lu ms%s", aname,
        (unsigned long)total, us_since(t0) / 1000, total == (16UL << 20) ? "" : ": INCOMPLETE");
}

/* v5 (2026-10-23, test G9): every word of the MBX core's block (0x000-
 * 0xFFC) and the system block's known registers (sys_words), then the
 * PXA27x's clock, memory, PC Card, interrupt, power, PWM/LCD and GPIO
 * registers (rp_hal_pxa27x:diag's list), after Dell's draws: the same
 * lines `rp-glesfeat` G9 writes under the loader, to diff. Each value is
 * written and flushed before the next read, so a read that freezes the
 * device is the one after the last line. Reads only. */
/* The system block's words read: its known registers, 0x080-0x088, Dell's
 * 0x0C0-0x0C8 and 0x300/0x304 (rp-glesfeat's SYS_WORDS, the same); not the
 * holes: v5's first run froze reading 0x08C, the emulator stalled at 0x9C0. */
static const unsigned long sys_words[] = {
    0x000, 0x004, 0x008, 0x00C, 0x014, 0x018, 0x01C, 0x020, 0x024, 0x02C, 0x030, 0x034, 0x038, 0x03C, 0x040, 0x044, 0x048, 0x04C, 0x050, 0x054, 0x058, 0x05C, 0x060, 0x064, 0x068, 0x06C, 0x070, 0x074, 0x078, 0x080, 0x084, 0x088, 0x0C0, 0x0C4, 0x0C8, 0x204, 0x210, 0x214, 0x218, 0x220, 0x224, 0x228, 0x300, 0x304, 0xFF0, 0x1004, 0x1008, 0x100C, 0x1010, 0x1014, 0x1018, 0x101C, 0x1020, 0x1024, 0x1028, 0x102C,
};
static const unsigned long pxa_regs[] = {
    0x41300000, 0x41300004, 0x41300008, 0x4130000C,
    0x48000000, 0x48000004, 0x48000008, 0x4800000C, 0x48000010, 0x48000014,
    0x4800001C, 0x48000040, 0x48000058, 0x48000044, 0x48000048, 0x48000064,
    0x48000028, 0x4800002C, 0x48000030, 0x48000034, 0x48000038, 0x4800003C,
    0x40D00004, 0x40D00008, 0x40D00014, 0x40D00010, 0x40D000A0, 0x40D000A4, 0x40D000AC,
    0x40F00030, 0x40F00004, 0x40F0001C, 0x40F0000C,
    0x40B00000, 0x40B00004, 0x40B00008, 0x40C00000, 0x40C00004, 0x40C00008,
    0x44000000, 0x4400000C, 0x58000000,
    0x40E00000, 0x40E00004, 0x40E00008, 0x40E00100, 0x40E0000C, 0x40E00010,
    0x40E00014, 0x40E0010C,
    0x40E00054, 0x40E00058, 0x40E0005C, 0x40E00060, 0x40E00064, 0x40E00068,
    0x40E0006C, 0x40E00070,
};

static void log_full(const char *tag)
{
    unsigned long off;
    unsigned i;
    if (!sys || !mbx) {
        out("full %s: registers not mapped", tag);
        return;
    }
    out("full %s: begins (MBX, SYS, PXA)", tag);
    for (off = 0; off < 0x1000; off += 4)
        out("full %s: MBX 0x%03lx 0x%08lx", tag, off, mbx[off / 4]);
    for (i = 0; i < sizeof sys_words / sizeof sys_words[0]; i++)
        out("full %s: SYS 0x%04lx 0x%08lx", tag, sys_words[i], sys[sys_words[i] / 4]);
    for (i = 0; i < sizeof pxa_regs / sizeof pxa_regs[0]; i++) {
        volatile unsigned long *r = map_phys(pxa_regs[i] & ~0xFFFUL, 0x1000);
        if (!r)
            continue;
        out("full %s: PXA 0x%08lx 0x%08lx", tag, pxa_regs[i], r[(pxa_regs[i] & 0xFFF) / 4]);
        VirtualFree((void *)r, 0, MEM_RELEASE);
    }
    out("full %s: ends", tag);
}

/* v6 (2026-10-23, test W1): Dell's last frame rendered again in place,
 * under Windows Mobile, the way RetroPane's loader starts a render: the 3D
 * stage's start register (0x680) written with every other register and all
 * of local memory exactly as Dell's driver left them after the draws (the
 * region array, lists, objects, render table), nothing else written but the
 * target blanked first. RetroPane's G7-G11 found Dell's frame, replayed
 * word for word under the loader, wrong at divide 1 where the driver draws
 * it right: if this re-render is right at divide 1 here, the cause is in
 * what the loader's environment changes; if wrong here too, it is in how
 * Dell's driver starts a render (the tile accelerator run before every
 * one). The target is put back after (the picture), the context still open.
 * Writes: the target and 0x680 only; Dell's interrupt thread sees the
 * render-done interrupt as for the own. */
#define W1_RENDERS 20

/* W1_RENDERS renders of the frame in place, each held word for word to
 * Dell's picture `want`: the target blanked by the CPU, 0x680 written, the
 * chip left alone 60 ms (as Dell's driver: the interrupt thread clears the
 * status meanwhile). One summary line, `which` naming the test. */
static unsigned long w_renders(const char *tag, const char *which, const char *what,
                               volatile unsigned long *m, volatile unsigned long *t,
                               unsigned long words, const unsigned long *want)
{
    unsigned long i, k, right = 0, wrong_total = 0, never = 0;
    for (k = 0; k < W1_RENDERS; k++) {
        unsigned long wrong = 0, unwritten = 0;
        MSG msg;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&msg);
        SystemIdleTimerReset();
        for (i = 0; i < words; i++)
            t[i] = 0x5A5A5A5AUL;
        m[0x680 / 4] = 1;
        Sleep(60);
        for (i = 0; i < words; i++) {
            unsigned long v = t[i];
            if (v != want[i]) {
                if (wrong_total + wrong < 2)
                    out("%s %s: %s: render %lu: word %lu (x %lu, y %lu) 0x%08lx, Dell's 0x%08lx", which,
                        tag, what, k + 1, i, (i * 2) % 480, (i * 2) / 480, v, want[i]);
                wrong++;
                unwritten += v == 0x5A5A5A5AUL;
            }
        }
        right += wrong == 0;
        wrong_total += wrong;
        never += unwritten;
    }
    out("%s %s: %s: %lu of %d renders equal to Dell's own picture; %lu wrong words in all (%lu never written)",
        which, tag, what, right, W1_RENDERS, wrong_total, never);
    return right;
}

/* w_renders without a line: the renders right of W1_RENDERS. */
static unsigned long w_renders_quiet(volatile unsigned long *m, volatile unsigned long *t,
                                     unsigned long words, const unsigned long *want)
{
    unsigned long i, k, right = 0;
    for (k = 0; k < W1_RENDERS; k++) {
        unsigned long wrong = 0;
        for (i = 0; i < words; i++)
            t[i] = 0x5A5A5A5AUL;
        m[0x680 / 4] = 1;
        Sleep(60);
        for (i = 0; i < words; i++)
            wrong += t[i] != want[i];
        right += wrong == 0;
    }
    return right;
}

/* W2's registers put back after a step: Dell's interrupt enables, the
 * render block (its start aside) and the TA's (0x840-0x87C), as RetroPane's
 * G7 replay writes them; never the parameter memory manager's (0x820-0x83C,
 * set up by the step's own sequence) or a start. */
static unsigned long w_saved[1024];

static void w_save(volatile unsigned long *m)
{
    unsigned long off;
    for (off = 0; off < 0x1000; off += 4)
        w_saved[off / 4] = m[off / 4];
}

static void w_put_back(volatile unsigned long *m)
{
    unsigned long off;
    m[0x130 / 4] = w_saved[0x130 / 4];
    for (off = 0x600; off <= 0x6FC; off += 4)
        if (off != 0x680)
            m[off / 4] = w_saved[off / 4];
    for (off = 0x840; off <= 0x87C; off += 4)
        m[off / 4] = w_saved[off / 4];
}

/* RetroPane's parameter memory set-up (rp_drv_mbx3d:pm_init_table), with
 * Dell's own values: the page table (0x824) cleared, 16 KiB, then 0x824,
 * 0x828, 0x82C, 0x83C, 0x6D8 = 0x09000000 and 0x838 = 1. PM_READY isn't
 * waited for (Dell's interrupt handler clears it: 0x130 holds bit 6): 50 ms,
 * then the status logged. */
static void w_pm_init(const char *tag, volatile unsigned long *m)
{
    unsigned long table = w_saved[0x824 / 4] & 0x01FFFFFCUL, k;
    volatile unsigned long *pt = map_phys_rw(0x0C000000UL + table, 0x4000);
    if (pt) {
        for (k = 0; k < 0x4000 / 4; k++)
            pt[k] = 0;
        VirtualFree((void *)pt, 0, MEM_RELEASE);
    } else
        out("w2 %s: the page table at 0x%lx not mapped: not cleared", tag, table);
    m[0x824 / 4] = w_saved[0x824 / 4];
    m[0x828 / 4] = w_saved[0x828 / 4];
    m[0x82C / 4] = w_saved[0x82C / 4];
    m[0x83C / 4] = w_saved[0x83C / 4];
    m[0x6D8 / 4] = 0x09000000UL;
    m[0x838 / 4] = 1;
    Sleep(50);
    out("w2 %s: parameter memory set up our way (table 0x%lx, pages 0x%lx-0x%lx, base 0x%lx); status 0x%08lx",
        tag, table, w_saved[0x828 / 4], w_saved[0x82C / 4], w_saved[0x83C / 4], m[0x12C / 4]);
}

/* W2 (2026-10-24): RetroPane's set-up steps applied to Dell's chip one at a
 * time, in the loader's order, before W1's re-render, each held to the
 * picture; the first that turns it wrong is the cause. 1: the 3D clock off
 * then on (the loader finds Windows Mobile's off, MBXCLK 0x1, and turns it
 * on); 2: the parameter memory set up our way, no reset; 3: the core reset
 * our way (blit2d:reset_core: 0x080 = 0x111, 2 ms, 0x130's low half masked,
 * 0x080 = 0, 2 ms, 0x134 = 0xFFFF), then step 2's set-up. Dell's registers
 * put back after each. Step 3 resets the 2D engine too, under Windows
 * Mobile's own drawing: last, every line logged before it. The loader's
 * clock change is left out: G5's way on Dell's chip as found had none and
 * was wrong. */
static void w2(const char *tag, volatile unsigned long *m, volatile unsigned long *t,
               unsigned long words, const unsigned long *want)
{
    volatile unsigned long *s = map_phys_rw(SYS_PHYS, 0x1000);
    unsigned long clk;
    if (!s) {
        out("w2 %s: the system block not mapped: not run", tag);
        return;
    }
    w_save(m);
    clk = s[0x054 / 4];
    out("w2 %s: step 1: the 3D clock off then on (MBXCLK 0x%lx -> 0x%lx -> 0x%lx), Dell's registers back",
        tag, clk, clk & ~2UL, clk);
    s[0x054 / 4] = clk & ~2UL;
    Sleep(1);
    s[0x054 / 4] = clk;
    Sleep(1);
    w_put_back(m);
    w_renders(tag, "w2", "step 1, the 3D clock off and on", m, t, words, want);
    out("w2 %s: step 2: the parameter memory set up our way, no reset", tag);
    w_pm_init(tag, m);
    w_put_back(m);
    w_renders(tag, "w2", "step 2, our parameter memory set-up", m, t, words, want);
    out("w2 %s: step 3: the core reset our way, then the set-up (the 2D engine is reset too: if the screen freezes now, soft-reset)",
        tag);
    m[0x080 / 4] = 0x111;
    Sleep(2);
    m[0x130 / 4] = m[0x130 / 4] & ~0xFFFFUL;
    m[0x080 / 4] = 0;
    Sleep(2);
    m[0x134 / 4] = 0xFFFF;
    w_pm_init(tag, m);
    w_put_back(m);
    w_renders(tag, "w2", "step 3, our core reset and set-up", m, t, words, want);
    VirtualFree((void *)s, 0, MEM_RELEASE);
}

/* v8 (2026-10-24, test H1): HaRET's hardware writes before it jumps to
 * RetroPane's loader (KevinOConnor/haret, src/linboot.cpp launchKernel,
 * src/mach/arch-pxa.cpp and arch-pxa27x.cpp hardwareShutdown, the Axim
 * X50/X51 entry: PXA27x), each applied under Windows Mobile to Dell's chip
 * before W1's re-render, held to the picture: the USB client off (UDCCR 0),
 * the USB host reset (UHCCOMS 1), the seven clocks off (CKEN bits 10, 11,
 * 12, 13, 19, 23, 24: put back right after the renders, before any line is
 * written, the card's clock among them), then every DMA channel stopped
 * (DCSR NODESC | ENDINTR | STARTINTR | BUSERR, each awaited: last, it may
 * stop Windows Mobile's own drivers; its result on the screen as well). Not
 * applied: interrupts off and the MMU off (they end Windows Mobile). */
static unsigned long w_status_right;

static void w_show(const WCHAR *what);

static void __attribute__((unused)) haret_steps(const char *tag, volatile unsigned long *m, volatile unsigned long *t,
                        unsigned long words, const unsigned long *want)
{
    volatile unsigned long *udc = map_phys_rw(0x40600000UL, 0x1000);
    volatile unsigned long *uhc = map_phys_rw(0x4C000000UL, 0x1000);
    volatile unsigned long *clk = map_phys_rw(0x41300000UL, 0x1000);
    volatile unsigned long *dma = map_phys_rw(0x40000000UL, 0x1000);
    unsigned long cken, i, r;
    WCHAR line[128];
    if (!udc || !uhc || !clk || !dma) {
        out("h1 %s: a block not mapped: not run", tag);
        return;
    }
    out("h1 %s: HaRET's writes one at a time before the re-render (UDCCR 0x%08lx, UHCCOMS 0x%08lx, CKEN 0x%08lx)",
        tag, udc[0], uhc[0x08 / 4], clk[0x04 / 4]);
    udc[0] = 0;
    w_renders(tag, "h1", "after UDCCR = 0 (the USB client off)", m, t, words, want);
    uhc[0x08 / 4] = 1;
    Sleep(1);
    w_renders(tag, "h1", "after UHCCOMS = 1 (the USB host reset)", m, t, words, want);
    /* The clocks off, the renders, the clocks back: no line written
     * meanwhile (the card's clock is among them). */
    cken = clk[0x04 / 4];
    clk[0x04 / 4] = cken & ~(1UL << 10 | 1UL << 11 | 1UL << 12 | 1UL << 13 | 1UL << 19 | 1UL << 23 | 1UL << 24);
    r = w_renders_quiet(m, t, words, want);
    clk[0x04 / 4] = cken;
    Sleep(10);
    out("h1 %s: after CKEN = 0x%08lx (the seven clocks off), put back to 0x%08lx: %lu of %d renders equal to Dell's own picture",
        tag, cken & ~(1UL << 10 | 1UL << 11 | 1UL << 12 | 1UL << 13 | 1UL << 19 | 1UL << 23 | 1UL << 24), cken, r,
        W1_RENDERS);
    out("h1 %s: next, every DMA channel stopped (it may stop Windows Mobile's drivers: the result is on the screen too)", tag);
    for (i = 0; i < 32; i++)
        dma[i] = 0x40000007UL;
    for (i = 0; i < 32; i++) {
        int timeout = 100000;
        while ((dma[i] & 8) == 0 && timeout--)
            ;
    }
    r = w_renders_quiet(m, t, words, want);
    w_status_right = r;
    _snwprintf(line, 128, L"HaRET's DMA stop: %lu of %d right (%hs). Soft-reset when done.", r, W1_RENDERS, tag);
    w_show(line);
    out("h1 %s: after every DMA channel stopped: %lu of %d renders equal to Dell's own picture", tag, r, W1_RENDERS);
    VirtualFree((void *)dma, 0, MEM_RELEASE);
    VirtualFree((void *)clk, 0, MEM_RELEASE);
    VirtualFree((void *)uhc, 0, MEM_RELEASE);
    VirtualFree((void *)udc, 0, MEM_RELEASE);
}

/* v9 (2026-10-24, test W3): the rest of local memory replaced. Under the
 * loader, Dell's frame replayed (its 44 pages) draws wrong at divide 1;
 * under Windows Mobile, re-rendered in place with everything else of local
 * memory Dell's, right (W1-H1). Here every 4 KiB page of the 2700G's 16 MiB
 * that the render doesn't read is overwritten (zeros, then 0x5A5A5A5A),
 * keeping only the pages a render of the frame touches: the region array
 * (0x608, to its last entry), every list it points to, every object those
 * point to (from 0x60C) with the page after, the target (0x65C), the page
 * table (0x824, 16 KiB): the same walk `cargo xtask g7-frame` makes. Then
 * the re-render, held to the picture. Windows Mobile's screen is among the
 * pages overwritten: it shows garbage until a soft reset. */
static unsigned char w3_keep[4096 / 8];

static void w3_mark(unsigned long addr)
{
    unsigned long pg = (addr & 0x00FFFFFFUL) >> 12;
    w3_keep[pg / 8] |= (unsigned char)(1u << (pg % 8));
}

static int w3_kept(unsigned long pg)
{
    return w3_keep[pg / 8] >> (pg % 8) & 1;
}

/* One word of local memory, through a 1 MiB read-only mapping kept until
 * the next slice is needed (a 16 MiB one may not fit the process). */
static volatile unsigned long *w3_slice;
static unsigned long w3_slice_mb = 0xFFFFFFFFUL;

static unsigned long w3_rd(unsigned long addr)
{
    unsigned long mb = addr >> 20;
    if (mb != w3_slice_mb) {
        if (w3_slice)
            VirtualFree((void *)w3_slice, 0, MEM_RELEASE);
        w3_slice = map_phys(0x0C000000UL + (mb << 20), 1UL << 20);
        w3_slice_mb = w3_slice ? mb : 0xFFFFFFFFUL;
        if (!w3_slice)
            return 0;
    }
    return w3_slice[(addr & 0xFFFFFUL) / 4];
}

/* The pages Dell's render reads, marked from the live registers and memory
 * (read-only mappings); the count marked, or 0 if the walk failed. */
static unsigned long w3_walk(const char *tag)
{
    unsigned long r, p, t, k, j, n = 0, lists = 0, objs = 0, words;
    memset(w3_keep, 0, sizeof w3_keep);
    r = mbx[0x608 / 4] & 0x01FFFFFCUL;
    p = mbx[0x60C / 4] & 0x01FFF000UL;
    t = mbx[0x65C / 4] & 0x01FFFFFCUL;
    for (k = 0; k < 8192; k++) {
        unsigned long w0 = w3_rd(r + 8 * k), w1 = w3_rd(r + 8 * k + 4);
        unsigned long l = w1 & 0x01FFFFFCUL;
        w3_mark(r + 8 * k);
        w3_mark(r + 8 * k + 4);
        if (l && l < (16UL << 20)) {
            lists++;
            for (j = 0; j < 256; j++) {
                unsigned long a = l + 4 * j, w;
                if (a >= (16UL << 20))
                    break;
                w3_mark(a);
                w = w3_rd(a);
                if (w == 0xF0000000UL)
                    break;
                {
                    unsigned long o = p + 4 * (w & 0x001FFFFFUL);
                    if (o < (16UL << 20)) {
                        w3_mark(o);
                        if (o + 4096 < (16UL << 20))
                            w3_mark(o + 4096);
                        objs++;
                    }
                }
            }
        }
        if (w0 & 0x80000000UL)
            break;
    }
    words = (((mbx[0x654 / 4] >> 16) + 1) * ((mbx[0x658 / 4] >> 16) + 1)) / (mbx[0x650 / 4] == 1 ? 2 : 1);
    for (j = 0; j < words * 4; j += 4096)
        w3_mark(t + j);
    for (j = 0; j < 0x4000; j += 4096)
        w3_mark((mbx[0x824 / 4] & 0x01FFFFFCUL) + j);
    for (j = 0; j < 4096; j++)
        n += w3_kept(j);
    out("w3 %s: Dell's render reads %lu pages: region array 0x%lx (%lu entries), %lu list words with objects, target 0x%lx, page table 0x%lx",
        tag, n, r, k + 1, objs, t, mbx[0x824 / 4]);
    if (w3_slice)
        VirtualFree((void *)w3_slice, 0, MEM_RELEASE);
    w3_slice = NULL;
    w3_slice_mb = 0xFFFFFFFFUL;
    return lists ? n : 0;
}

/* Every page not kept, written with `fill`, a 1 MiB mapping at a time. */
static void w3_fill(unsigned long fill)
{
    unsigned long mb, pg, i;
    for (mb = 0; mb < 16; mb++) {
        volatile unsigned long *v = map_phys_rw(0x0C000000UL + (mb << 20), 1UL << 20);
        if (!v)
            continue;
        for (pg = 0; pg < 256; pg++)
            if (!w3_kept(mb * 256 + pg))
                for (i = 0; i < 1024; i++)
                    v[pg * 1024 + i] = fill;
        VirtualFree((void *)v, 0, MEM_RELEASE);
    }
}

static void w3(const char *tag, volatile unsigned long *m, volatile unsigned long *t,
               unsigned long words, const unsigned long *want)
{
    if (w3_walk(tag) == 0) {
        out("w3 %s: the walk failed: not run", tag);
        return;
    }
    out("w3 %s: every other page of local memory zeroed (Windows Mobile's screen too)", tag);
    w3_fill(0);
    w_renders(tag, "w3", "the rest of local memory zero", m, t, words, want);
    out("w3 %s: every other page written 0x5a5a5a5a", tag);
    w3_fill(0x5A5A5A5AUL);
    w_renders(tag, "w3", "the rest of local memory 0x5a5a5a5a", m, t, words, want);
}

static void rerender(const char *tag)
{
    volatile unsigned long *m, *t;
    unsigned long target, words, i, bytes, *want;
    if (!mbx) {
        out("w1 %s: registers not mapped", tag);
        return;
    }
    target = mbx[0x65C / 4] & 0x01FFFFFCUL;
    words = (((mbx[0x654 / 4] >> 16) + 1) * ((mbx[0x658 / 4] >> 16) + 1)) /
            (mbx[0x650 / 4] == 1 ? 2 : 1);
    bytes = (words * 4 + 0xFFFUL) & ~0xFFFUL;
    out("w1 %s: Dell's frame again in place: target 0x%lx (%lu words), region array 0x%lx, parameters 0x%lx, 0x650 %lu",
        tag, target, words, mbx[0x608 / 4], mbx[0x60C / 4], mbx[0x650 / 4]);
    if (words == 0 || words > 480UL * 640UL || target + bytes > (16UL << 20)) {
        out("w1 %s: the target's size or place is out of range: not run", tag);
        return;
    }
    m = map_phys_rw(MBX_PHYS, 0x1000);
    t = map_phys_rw(0x0C000000UL + target, bytes);
    want = (unsigned long *)malloc(words * 4);
    if (!m || !t || !want) {
        out("w1 %s: no mapping or memory: not run", tag);
        if (m)
            VirtualFree((void *)m, 0, MEM_RELEASE);
        if (t)
            VirtualFree((void *)t, 0, MEM_RELEASE);
        free(want);
        return;
    }
    for (i = 0; i < words; i++)
        want[i] = t[i];
    w_renders(tag, "w1", "as Dell left it", m, t, words, want);
    w2(tag, m, t, words, want);
    /* v9: H1 done (2026-10-24: every HaRET write right); W3 instead. */
    w3(tag, m, t, words, want);
    /* His picture back, whatever the steps did. */
    for (i = 0; i < words; i++)
        t[i] = want[i];
    free(want);
    VirtualFree((void *)t, 0, MEM_RELEASE);
    VirtualFree((void *)m, 0, MEM_RELEASE);
}

/* ---- Dell's OpenGL ES (libGLES_CL, by name) ------------------------- */

typedef void *EGLDisplay, *EGLConfig, *EGLSurface, *EGLContext;
typedef int EGLint;
typedef unsigned int GLenum, GLbitfield;
typedef int GLint, GLsizei, GLfixed;

static EGLDisplay (*eglGetDisplay)(void *);
static int (*eglInitialize)(EGLDisplay, EGLint *, EGLint *);
static int (*eglChooseConfig)(EGLDisplay, const EGLint *, EGLConfig *, EGLint, EGLint *);
static EGLSurface (*eglCreateWindowSurface)(EGLDisplay, EGLConfig, HWND, const EGLint *);
static EGLContext (*eglCreateContext)(EGLDisplay, EGLConfig, EGLContext, const EGLint *);
static int (*eglMakeCurrent)(EGLDisplay, EGLSurface, EGLSurface, EGLContext);
static int (*eglSwapBuffers)(EGLDisplay, EGLSurface);
static int (*eglDestroyContext)(EGLDisplay, EGLContext);
static int (*eglDestroySurface)(EGLDisplay, EGLSurface);
static int (*eglTerminate)(EGLDisplay);
static EGLint (*eglGetError)(void);
static void (*glViewport)(GLint, GLint, GLsizei, GLsizei);
static void (*glClearColorx)(GLfixed, GLfixed, GLfixed, GLfixed);
static void (*glClear)(GLbitfield);
static void (*glMatrixMode)(GLenum);
static void (*glLoadIdentity)(void);
static void (*glOrthox)(GLfixed, GLfixed, GLfixed, GLfixed, GLfixed, GLfixed);
static void (*glShadeModel)(GLenum);
static void (*glDisable)(GLenum);
static void (*glEnableClientState)(GLenum);
static void (*glVertexPointer)(GLint, GLenum, GLsizei, const void *);
static void (*glColorPointer)(GLint, GLenum, GLsizei, const void *);
static void (*glDrawArrays)(GLenum, GLint, GLsizei);
static void (*glFinish)(void);
static void (*glReadPixels)(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, void *);
static GLenum (*glGetError)(void);
static void (*glGenTextures)(GLsizei, unsigned int *);
static void (*glBindTexture)(GLenum, unsigned int);
static void (*glTexImage2D)(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum,
                            const void *);
static void (*glTexParameterx)(GLenum, GLenum, GLfixed);
static void (*glEnable)(GLenum);
static void (*glDisableClientState)(GLenum);
static void (*glTexCoordPointer)(GLint, GLenum, GLsizei, const void *);
static void (*glTexEnvx)(GLenum, GLenum, GLfixed);
static void (*glBlendFunc)(GLenum, GLenum);
static void (*glColor4x)(GLfixed, GLfixed, GLfixed, GLfixed);

static int load_gles(void)
{
    HMODULE m = LoadLibraryW(L"libGLES_CL.dll");
    int missing = 0;
    if (!m) {
        out("libGLES_CL.dll: not loaded, error %lu", (unsigned long)GetLastError());
        return 0;
    }
#define GET(f)                                                  \
    do {                                                        \
        FARPROC a_ = GetProcAddressW(m, L## #f);                \
        memcpy(&f, &a_, sizeof f);                              \
        if (!f) {                                               \
            out("libGLES_CL.dll: no %s", #f);                   \
            missing++;                                          \
        }                                                       \
    } while (0)
    GET(eglGetDisplay); GET(eglInitialize); GET(eglChooseConfig);
    GET(eglCreateWindowSurface); GET(eglCreateContext); GET(eglMakeCurrent);
    GET(eglSwapBuffers); GET(eglDestroyContext); GET(eglDestroySurface);
    GET(eglTerminate); GET(eglGetError);
    GET(glViewport); GET(glClearColorx); GET(glClear); GET(glMatrixMode);
    GET(glLoadIdentity); GET(glOrthox); GET(glShadeModel); GET(glDisable);
    GET(glEnableClientState); GET(glVertexPointer); GET(glColorPointer);
    GET(glDrawArrays); GET(glFinish); GET(glReadPixels); GET(glGetError);
    GET(glGenTextures); GET(glBindTexture); GET(glTexImage2D); GET(glTexParameterx);
    GET(glEnable); GET(glDisableClientState); GET(glTexCoordPointer); GET(glTexEnvx);
    GET(glBlendFunc); GET(glColor4x);
#undef GET
    return missing == 0;
}

/* ---- the drawing ---------------------------------------------------- */

/* The quad RetroPane's run GC2 draws first ("RGB565 Gouraud"): black, white,
 * yellow, blue at the top left, top right, bottom left, bottom right
 * (a strip's order), the colours of gc2.rs's CORNERS. */
static const GLfixed quad_xy[8] = {
    0, 0, 480 << 16, 0, 0, 640 << 16, 480 << 16, 640 << 16,
};
static const unsigned char quad_rgba[16] = {
    0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xE0, 0x00, 0xFF, 0x10, 0x20, 0xA0, 0xFF,
};

static EGLDisplay dpy;
static EGLSurface surf;
static EGLContext ctx;

static int gl_start(void)
{
    static const EGLint attrs[] = {0x3024, 5, 0x3023, 6, 0x3022, 5, 0x3033, 4, 0x3038};
    EGLConfig cfg;
    EGLint maj, min, num = 0;
    dpy = eglGetDisplay(NULL);
    if (!eglInitialize(dpy, &maj, &min)) {
        out("eglInitialize failed, 0x%x", eglGetError());
        return 0;
    }
    out("EGL %d.%d", maj, min);
    if (!eglChooseConfig(dpy, attrs, &cfg, 1, &num) || num < 1) {
        out("eglChooseConfig: none, 0x%x", eglGetError());
        return 0;
    }
    surf = eglCreateWindowSurface(dpy, cfg, win, NULL);
    ctx = eglCreateContext(dpy, cfg, NULL, NULL);
    if (!surf || !ctx || !eglMakeCurrent(dpy, surf, surf, ctx)) {
        out("EGL surface or context failed, 0x%x", eglGetError());
        return 0;
    }
    glViewport(0, 0, w, h);
    glMatrixMode(0x1701);
    glLoadIdentity();
    glOrthox(0, 480 << 16, 640 << 16, 0, -65536, 65536);
    glMatrixMode(0x1700);
    glLoadIdentity();
    glShadeModel(0x1D01);
    glDisable(0x0BD0);
    glEnableClientState(0x8074);
    glEnableClientState(0x8076);
    glVertexPointer(2, 0x140C, 0, quad_xy);
    glColorPointer(4, 0x1401, 0, quad_rgba);
    return 1;
}

static void gl_stop(void)
{
    eglMakeCurrent(dpy, NULL, NULL, NULL);
    eglDestroyContext(dpy, ctx);
    eglDestroySurface(dpy, surf);
    eglTerminate(dpy);
}

/* One draw read back into pic; its time in us (the draw and glFinish). */
static unsigned long draw(unsigned long *pic)
{
    unsigned long long t0;
    unsigned long us;
    glClearColorx(0, 0, 0, 65536);
    glClear(0x4000);
    t0 = ticks();
    glDrawArrays(5, 0, 4);
    glFinish();
    us = us_since(t0);
    glReadPixels(0, 0, w, h, 0x1908, 0x1401, pic);
    eglSwapBuffers(dpy, surf);
    return us;
}

/* Pixels of a differing from b; the first three logged. */
static unsigned long differ(const unsigned long *a, const unsigned long *b, const char *what)
{
    unsigned long i, n = 0, words = (unsigned long)w * (unsigned long)h;
    for (i = 0; i < words; i++)
        if (a[i] != b[i]) {
            if (n < 3)
                out("  %s: (%lu,%lu) 0x%08lx, not 0x%08lx", what, i % (unsigned long)w,
                    i / (unsigned long)w, a[i], b[i]);
            n++;
        }
    return n;
}

static int save(const WCHAR *name, const unsigned long *pic)
{
    WCHAR path[MAX_PATH];
    DWORD n = 0;
    HANDLE f;
    _snwprintf(path, MAX_PATH, L"%s\\%s", dir, name);
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE)
        return 0;
    WriteFile(f, pic, (DWORD)(w * h * 4), &n, NULL);
    CloseHandle(f);
    return n == (DWORD)(w * h * 4);
}

static int load(const WCHAR *name, unsigned long *pic)
{
    WCHAR path[MAX_PATH];
    DWORD n = 0;
    HANDLE f;
    _snwprintf(path, MAX_PATH, L"%s\\%s", dir, name);
    f = CreateFileW(path, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE)
        return 0;
    ReadFile(f, pic, (DWORD)(w * h * 4), &n, NULL);
    CloseHandle(f);
    return n == (DWORD)(w * h * 4);
}

/* RENDERS draws: each timed, each compared with the first (and with ref,
 * if given). The first is left in first. */
static void draws(unsigned long *first, unsigned long *pic, const unsigned long *ref)
{
    unsigned i;
    unsigned long best = 0xFFFFFFFFUL, worst = 0, us, d, wrong = 0, wrong_ref = 0, total = 0;
    for (i = 0; i < RENDERS; i++) {
        MSG msg;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&msg);
        us = draw(i ? pic : first);
        if (us < best)
            best = us;
        if (us > worst)
            worst = us;
        if (i) {
            d = differ(pic, first, "differs from draw 1");
            wrong += d != 0;
            total += d;
        }
        if (ref) {
            d = differ(i ? pic : first, ref, "differs from run 1's reference");
            wrong_ref += d != 0;
            if (d)
                out("  draw %u: %lu pixels differ from run 1's reference", i + 1, d);
        }
    }
    out("%d draws: %lu to %lu us each; %lu of %d differ from draw 1 (%lu pixels in all)%s",
        RENDERS, best, worst, wrong, RENDERS - 1, total, ref ? "" : "");
    if (ref)
        out("against run 1's reference (divide 2): %lu of %d draws differ", wrong_ref, RENDERS);
    out("GL error 0x%x", glGetError());
}

/* ---- env: Windows Mobile itself ------------------------------------- */

/* toolhelp.dll looked up, not linked: a Windows Mobile build without it
 * refused to start v2 at all (2026-10-23). */
static HANDLE (*th_snapshot)(DWORD, DWORD);
static BOOL (*th_first)(HANDLE, PROCESSENTRY32 *);
static BOOL (*th_next)(HANDLE, PROCESSENTRY32 *);
static BOOL (*th_close)(HANDLE);
static const char *th_why = "toolhelp.dll not looked up";

/* The process functions, once; false (and `th_why`) without them. */
static int toolhelp_load(void)
{
    static HMODULE th;
    FARPROC a;
    if (th_snapshot && th_first && th_next)
        return 1;
    if (!th)
        th = LoadLibraryW(L"toolhelp.dll");
    if (!th) {
        th_why = "no toolhelp.dll";
        return 0;
    }
    a = GetProcAddressW(th, L"CreateToolhelp32Snapshot");
    memcpy(&th_snapshot, &a, sizeof a);
    a = GetProcAddressW(th, L"Process32First");
    memcpy(&th_first, &a, sizeof a);
    a = GetProcAddressW(th, L"Process32Next");
    memcpy(&th_next, &a, sizeof a);
    a = GetProcAddressW(th, L"CloseToolhelp32Snapshot");
    memcpy(&th_close, &a, sizeof a);
    if (!th_snapshot || !th_first || !th_next) {
        th_why = "toolhelp.dll lacks the process functions";
        return 0;
    }
    return 1;
}

static void module_env(void)
{
    OSVERSIONINFO ver;
    MEMORYSTATUS ms;
    SYSTEMTIME st;
    HANDLE snap;
    PROCESSENTRY32 pe;
    ver.dwOSVersionInfoSize = sizeof ver;
    GetVersionEx(&ver);
    ms.dwLength = sizeof ms;
    GlobalMemoryStatus(&ms);
    GetLocalTime(&st);
    out("env: run %04d-%02d-%02d %02d:%02d:%02d", st.wYear, st.wMonth, st.wDay, st.wHour,
        st.wMinute, st.wSecond);
    out("env: Windows CE %lu.%lu build %lu", (unsigned long)ver.dwMajorVersion,
        (unsigned long)ver.dwMinorVersion, (unsigned long)ver.dwBuildNumber);
    out("env: memory %lu KB, %lu KB free; uptime %lu ms", (unsigned long)(ms.dwTotalPhys / 1024),
        (unsigned long)(ms.dwAvailPhys / 1024), (unsigned long)GetTickCount());
    if (!toolhelp_load()) {
        out("env: %s: no process list", th_why);
        return;
    }
    snap = th_snapshot(TH32CS_SNAPPROCESS | TH32CS_SNAPNOHEAPS, 0);
    if (snap == INVALID_HANDLE_VALUE) {
        out("env: no process list, error %lu", (unsigned long)GetLastError());
        return;
    }
    pe.dwSize = sizeof pe;
    if (th_first(snap, &pe))
        do {
            char name[64];
            int k;
            for (k = 0; pe.szExeFile[k] && k < 63; k++)
                name[k] = (char)pe.szExeFile[k];
            name[k] = 0;
            out("env: process %s (%lu threads)", name, (unsigned long)pe.cntThreads);
        } while (th_next(snap, &pe));
    if (th_close)
        th_close(snap);
}

/* Another rp-wmprobe or rp-wmbench running (not this process): its name,
 * or NULL. 2026-10-23: a copy of rp-wmbench started by hand held its log,
 * and the suite's own copy then failed behind the probe's window. */
static const WCHAR *another_copy(void)
{
    static WCHAR found[MAX_PATH];
    HANDLE snap;
    PROCESSENTRY32 pe;
    const WCHAR *hit = NULL;
    if (!toolhelp_load())
        return NULL;
    snap = th_snapshot(TH32CS_SNAPPROCESS | TH32CS_SNAPNOHEAPS, 0);
    if (snap == INVALID_HANDLE_VALUE)
        return NULL;
    pe.dwSize = sizeof pe;
    if (th_first(snap, &pe))
        do {
            if (pe.th32ProcessID != GetCurrentProcessId() &&
                (_wcsicmp(pe.szExeFile, L"rp-wmbench.exe") == 0 ||
                 _wcsicmp(pe.szExeFile, L"rp-wmprobe.exe") == 0)) {
                wcsncpy(found, pe.szExeFile, MAX_PATH - 1);
                found[MAX_PATH - 1] = 0;
                hit = found;
                break;
            }
        } while (th_next(snap, &pe));
    if (th_close)
        th_close(snap);
    return hit;
}

/* ---- pxa: the processor's registers as Windows Mobile leaves them ---- */

static void dump_block(const char *what, DWORD phys, const unsigned long *offs, const char *const *names,
                       unsigned n, DWORD size)
{
    volatile unsigned long *r = map_phys(phys, size);
    unsigned i;
    if (!r)
        return;
    for (i = 0; i < n; i++)
        out("pxa: %s %s (0x%08lx) 0x%08lx", what, names[i], (unsigned long)(phys + offs[i]),
            r[offs[i] / 4]);
    VirtualFree((void *)r, 0, MEM_RELEASE);
}

static void module_pxa(void)
{
    static const unsigned long clk_o[] = {0x0, 0x4, 0x8, 0xC};
    static const char *const clk_n[] = {"CCCR", "CKEN", "OSCC", "CCSR"};
    static const unsigned long mem_o[] = {0x0, 0x4, 0x8, 0xC, 0x10, 0x14, 0x1C, 0x40, 0x58};
    static const char *const mem_n[] = {"MDCNFG", "MDREFR", "MSC0", "MSC1", "MSC2",
                                        "MECR", "SXCNFG", "MDMRS", "MDMRSLP"};
    static const unsigned long pm_o[] = {0x0, 0x4, 0x8, 0x1C, 0x30};
    static const char *const pm_n[] = {"PMCR", "PSSR", "PSPR", "PCFR", "RCSR"};
    static const unsigned long lcd_o[] = {0x0, 0x4, 0x8, 0xC, 0x10};
    static const char *const lcd_n[] = {"LCCR0", "LCCR1", "LCCR2", "LCCR3", "LCCR4"};
    static const unsigned long gp_o[] = {0x0, 0x4, 0x8, 0x100, 0xC, 0x10, 0x14, 0x10C};
    static const char *const gp_n[] = {"GPLR0", "GPLR1", "GPLR2", "GPLR3",
                                       "GPDR0", "GPDR1", "GPDR2", "GPDR3"};
    volatile unsigned long *gp;
    dump_block("clocks", 0x41300000UL, clk_o, clk_n, 4, 0x1000);
    dump_block("memory", 0x48000000UL, mem_o, mem_n, 9, 0x1000);
    dump_block("power", 0x40F00000UL, pm_o, pm_n, 5, 0x1000);
    dump_block("lcd", 0x44000000UL, lcd_o, lcd_n, 5, 0x1000);
    dump_block("gpio", 0x40E00000UL, gp_o, gp_n, 8, 0x1000);
    /* The core-voltage pins (docs/hw/clocks.md: GPIO38, GPIO4, GPIO3). */
    gp = map_phys(0x40E00000UL, 0x1000);
    if (gp) {
        out("pxa: core voltage pins GPIO38 %lu, GPIO4 %lu, GPIO3 %lu (Dell's 1,1,1 = its 1467/1574 mV)",
            gp[1] >> 6 & 1, gp[0] >> 4 & 1, gp[0] >> 3 & 1);
        VirtualFree((void *)gp, 0, MEM_RELEASE);
    }
}

/* ---- 2700g: every named register ------------------------------------- */

static void module_2700g(void)
{
    unsigned i, skipped = 0;
    if (!sys)
        return;
    for (i = 0; i < sizeof named_2700g / sizeof named_2700g[0]; i++) {
        /* The display block (0x2000 up) froze the device when read under
         * Windows Mobile (v2, three tries, 2026-10-23: the log stopped at
         * GSCTRL each time); RetroPane's loader reads it safely. */
        if (named_2700g[i].off >= 0x2000) {
            skipped++;
            continue;
        }
        out("2700g: %s (0x%04lx) 0x%08lx", named_2700g[i].name, named_2700g[i].off,
            sys[named_2700g[i].off / 4]);
    }
    out("2700g: %u display-block registers not read (they froze Windows Mobile)", skipped);
}

/* ---- reg: Dell's display driver key ---------------------------------- */

static void module_reg(void)
{
    HKEY key;
    DWORD i;
    if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, KEY, 0, 0, &key) != ERROR_SUCCESS) {
        out("reg: HKLM\\Drivers\\Display\\PowerVR not opened");
        return;
    }
    for (i = 0;; i++) {
        WCHAR name[64];
        BYTE data[128];
        DWORD nl = 64, dl = sizeof data, type;
        char an[64];
        int k;
        if (RegEnumValueW(key, i, name, &nl, NULL, &type, data, &dl) != ERROR_SUCCESS)
            break;
        for (k = 0; name[k] && k < 63; k++)
            an[k] = (char)name[k];
        an[k] = 0;
        if (type == REG_DWORD)
            out("reg: %s = %lu (0x%lx)", an, *(DWORD *)data, *(DWORD *)data);
        else if (type == REG_SZ) {
            char av[64];
            WCHAR *v = (WCHAR *)data;
            for (k = 0; v[k] && k < 63 && (DWORD)k * 2 < dl; k++)
                av[k] = (char)v[k];
            av[k] = 0;
            out("reg: %s = \"%s\"", an, av);
        } else
            out("reg: %s (type %lu, %lu bytes)", an, (unsigned long)type, (unsigned long)dl);
    }
    RegCloseKey(key);
}

/* ---- hop: the 4 KiB page hop (CPU V7) -------------------------------- */

/* A random walk over `bytes`, one word every `step` bytes: ns a hop. */
static unsigned long walk(unsigned long *buf, unsigned long bytes, unsigned long step)
{
    unsigned long n = bytes / step, i, j, t, *idx, at = 0, hops = 200000;
    unsigned long long t0;
    volatile unsigned long sink;
    idx = (unsigned long *)malloc(n * sizeof *idx);
    if (!idx)
        return 0;
    for (i = 0; i < n; i++)
        idx[i] = i;
    srand(12345);
    for (i = n - 1; i > 0; i--) {
        j = (unsigned long)rand() % (i + 1);
        t = idx[i];
        idx[i] = idx[j];
        idx[j] = t;
    }
    for (i = 0; i < n; i++)
        buf[idx[i] * (step / 4)] = idx[(i + 1) % n] * (step / 4);
    free(idx);
    for (i = 0; i < 1000; i++)
        at = buf[at];
    t0 = ticks();
    for (i = 0; i < hops; i++)
        at = buf[at];
    sink = at;
    (void)sink;
    return (unsigned long)((unsigned long long)us_since(t0) * 1000ULL / hops);
}

static void module_hop(void)
{
    unsigned long *buf = (unsigned long *)VirtualAlloc(NULL, 8UL << 20, MEM_COMMIT, PAGE_READWRITE);
    if (!buf) {
        out("hop: no 8 MiB");
        return;
    }
    out("hop: 8 MiB, one word a 4 KiB page: %lu ns a hop", walk(buf, 8UL << 20, 4096));
    out("hop: 256 KiB, one word a 32-byte line: %lu ns a hop", walk(buf, 256UL << 10, 32));
    out("hop: 32 KiB (the D-cache), a 32-byte line: %lu ns a hop", walk(buf, 32UL << 10, 32));
    VirtualFree(buf, 0, MEM_RELEASE);
}

/* ---- vram: CPU reads of 2700G memory ---------------------------------- */

static void module_vram(void)
{
    volatile unsigned long *m = map_phys(0x0C000000UL + (8UL << 20), 256UL << 10);
    unsigned long best = 0xFFFFFFFFUL, us, i, s = 0;
    int k;
    if (!m)
        return;
    for (k = 0; k < 3; k++) {
        unsigned long long t0 = ticks();
        for (i = 0; i < (256UL << 10) / 4; i++)
            s += m[i];
        us = us_since(t0);
        if (us < best)
            best = us;
    }
    out("vram: 256 KiB read by the CPU in %lu us (best of 3; sum 0x%lx)", best, s);
    VirtualFree((void *)m, 0, MEM_RELEASE);
}

/* ---- gl: 3D through Dell's driver ------------------------------------ */

static unsigned short tex565[256 * 256];
static unsigned long tex8888[256 * 256];
/* 2,000 triangles, and room for a strip over them (module_triangles). */
#define STRIP 6
static GLfixed many_xy[(2000 * 3 + STRIP) * 2];
static unsigned char many_rgba[(2000 * 3 + STRIP) * 4];
static const GLfixed quad_uv[8] = {0, 0, 65536, 0, 0, 65536, 65536, 65536};

enum scene { CLEAR, FLAT, GOURAUD, TEX_NEAREST, TEX_BILINEAR, TEX_8888, TRANSLUCENT, TWO_LAYERS, MANY };
static const char *const scene_name[] = {
    "clear only", "flat", "Gouraud", "RGB565 texture nearest", "RGB565 texture bilinear",
    "ARGB8888 texture", "translucent flat", "two translucent textured layers",
    "2000 small Gouraud triangles",
};

static unsigned int tex_ids[2];

static void scene_setup(enum scene s)
{
    glDisable(0x0BE2);
    glDisable(0x0DE1);
    glDisableClientState(0x8078);
    glEnableClientState(0x8076);
    glVertexPointer(2, 0x140C, 0, quad_xy);
    glColorPointer(4, 0x1401, 0, quad_rgba);
    switch (s) {
    case FLAT:
    case TRANSLUCENT:
        glDisableClientState(0x8076);
        glColor4x(0x8000, 0x4000, 0xC000, s == TRANSLUCENT ? 0x8000 : 0x10000);
        if (s == TRANSLUCENT) {
            glEnable(0x0BE2);
            glBlendFunc(0x0302, 0x0303);
        }
        break;
    case TEX_NEAREST:
    case TEX_BILINEAR:
    case TEX_8888:
    case TWO_LAYERS:
        glDisableClientState(0x8076);
        glColor4x(0x10000, 0x10000, 0x10000, s == TWO_LAYERS ? 0x8000 : 0x10000);
        glEnable(0x0DE1);
        glBindTexture(0x0DE1, tex_ids[s == TEX_8888 ? 1 : 0]);
        glTexParameterx(0x0DE1, 0x2801, s == TEX_BILINEAR ? 0x2601 : 0x2600);
        glTexParameterx(0x0DE1, 0x2800, s == TEX_BILINEAR ? 0x2601 : 0x2600);
        glTexEnvx(0x2300, 0x2200, 0x2100); /* modulate */
        glEnableClientState(0x8078);
        glTexCoordPointer(2, 0x140C, 0, quad_uv);
        if (s == TWO_LAYERS) {
            glEnable(0x0BE2);
            glBlendFunc(0x0302, 0x0303);
        }
        break;
    case MANY:
        glVertexPointer(2, 0x140C, 0, many_xy);
        glColorPointer(4, 0x1401, 0, many_rgba);
        break;
    default:
        break;
    }
}

static void scene_draw(enum scene s)
{
    glClearColorx(0, 0, 0, 65536);
    glClear(0x4000);
    if (s == CLEAR)
        return;
    if (s == MANY)
        glDrawArrays(4, 0, 2000 * 3);
    else {
        glDrawArrays(5, 0, 4);
        if (s == TWO_LAYERS)
            glDrawArrays(5, 0, 4);
    }
}

static unsigned long pic_sum(const unsigned long *p)
{
    unsigned long s = 0x811C9DC5UL, i;
    for (i = 0; i < (unsigned long)(w * h); i++)
        s = (s ^ p[i]) * 0x01000193UL;
    return s;
}

static void module_gl(void)
{
    unsigned long *pic = (unsigned long *)malloc((size_t)w * h * 4);
    int x, y, i, f;
    if (!pic || !load_gles() || !gl_start()) {
        out("gl: not started");
        free(pic);
        return;
    }
    for (y = 0; y < 256; y++)
        for (x = 0; x < 256; x++) {
            tex565[y * 256 + x] = (unsigned short)(((x >> 3) << 11) | (((x + y) >> 2 & 63) << 5) | (y >> 3));
            tex8888[y * 256 + x] = 0x80000000UL | (unsigned long)x << 16 | (unsigned long)((x ^ y) & 255) << 8 | (unsigned long)y;
        }
    glGenTextures(2, tex_ids);
    glBindTexture(0x0DE1, tex_ids[0]);
    glTexImage2D(0x0DE1, 0, 0x1907, 256, 256, 0, 0x1907, 0x8363, tex565);
    glBindTexture(0x0DE1, tex_ids[1]);
    glTexImage2D(0x0DE1, 0, 0x1908, 256, 256, 0, 0x1908, 0x1401, tex8888);
    srand(7);
    for (i = 0; i < 2000 * 3; i++) {
        many_xy[i * 2] = (GLfixed)((rand() % 480) << 16);
        many_xy[i * 2 + 1] = (GLfixed)((rand() % 640) << 16);
        many_rgba[i * 4] = (unsigned char)rand();
        many_rgba[i * 4 + 1] = (unsigned char)rand();
        many_rgba[i * 4 + 2] = (unsigned char)rand();
        many_rgba[i * 4 + 3] = 255;
    }
    /* Dell's glFinish returns before the render (v2: a full-screen quad
     * "0.5 ms"), so frames are timed swap to swap: RENDERS frames drawn
     * and swapped back to back, nothing read between them, the total over
     * the count; the pictures are read after, from two more frames. */
    for (i = CLEAR; i <= MANY; i++) {
        unsigned long total, first, last;
        unsigned long long t0;
        MSG msg;
        scene_setup((enum scene)i);
        scene_draw((enum scene)i);
        eglSwapBuffers(dpy, surf);
        t0 = ticks();
        for (f = 0; f < RENDERS; f++) {
            scene_draw((enum scene)i);
            eglSwapBuffers(dpy, surf);
        }
        total = us_since(t0);
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&msg);
        SystemIdleTimerReset();
        scene_draw((enum scene)i);
        glFinish();
        glReadPixels(0, 0, w, h, 0x1908, 0x1401, pic);
        first = pic_sum(pic);
        eglSwapBuffers(dpy, surf);
        scene_draw((enum scene)i);
        glFinish();
        glReadPixels(0, 0, w, h, 0x1908, 0x1401, pic);
        last = pic_sum(pic);
        eglSwapBuffers(dpy, surf);
        out("gl: %s: %lu us a frame (%d frames drawn and swapped in %lu us); two frames read back %s",
            scene_name[i], total / RENDERS, RENDERS, total, last == first ? "the same" : "DIFFERENT");
    }
    {
        unsigned long long t0 = ticks();
        glReadPixels(0, 0, w, h, 0x1908, 0x1401, pic);
        out("gl: glReadPixels of the whole screen %lu us", us_since(t0));
        t0 = ticks();
        eglSwapBuffers(dpy, surf);
        out("gl: eglSwapBuffers %lu us", us_since(t0));
    }
    out("gl: GL error 0x%x", glGetError());
    gl_stop();
    free(pic);
}

/* ---- triangles: rp-wmtriangles.exe, built with TRIANGLES_ONLY: nothing
 * of the rest is in that program, whatever its file is called ------------ */

/* R1151 (docs/drivers/3d.toml `triangles`). The 2,000 triangles above cover
 * the screen 152 times, near a second of drawing on our own driver, twice
 * what Dell's figure says. The driver's code waits half a second at most for
 * a free scene, then draws nothing and says nothing (libGLES_CL 0x022611ac),
 * so the figure may count frames never drawn. A benchmark can't see that: it
 * times the calls. So each frame here carries its own number, a green strip
 * drawn last in the same call, and after 1 to 8 frames back to back and a
 * rest the picture is read: the number says which frame was drawn last. And
 * 2,000 triangles of a game's size, which never come near the limit: the
 * same as rp-tabench's `small`. */

#define REST_MS 3000

static void triangles_probes(void)
{
    int i;
    srand(7);
    for (i = 0; i < 2000 * 3; i++) {
        many_xy[i * 2] = (GLfixed)((rand() % 480) << 16);
        many_xy[i * 2 + 1] = (GLfixed)((rand() % 640) << 16);
        many_rgba[i * 4] = (unsigned char)rand();
        many_rgba[i * 4 + 1] = (unsigned char)rand();
        many_rgba[i * 4 + 2] = (unsigned char)rand();
        many_rgba[i * 4 + 3] = 255;
    }
}

static void triangles_small(void)
{
    int t, c, i = 0;
    srand(13);
    for (t = 0; t < 2000; t++) {
        int x = rand() % (480 - 16), y;
        y = rand() % (640 - 16);
        for (c = 0; c < 3; c++, i++) {
            many_xy[i * 2] = (GLfixed)((x * 16 + rand() % 256) << 12);
            many_xy[i * 2 + 1] = (GLfixed)((y * 16 + rand() % 256) << 12);
            many_rgba[i * 4] = (unsigned char)rand();
            many_rgba[i * 4 + 1] = (unsigned char)rand();
            many_rgba[i * 4 + 2] = (unsigned char)rand();
            many_rgba[i * 4 + 3] = 255;
        }
    }
}

/* Frame `n`'s strip: 16 pixels wide, the screen's height. */
static void strip(int n)
{
    static const short at[STRIP][2] = {{0, 0}, {16, 0}, {0, 640}, {16, 0}, {16, 640}, {0, 640}};
    int i;
    for (i = 0; i < STRIP; i++) {
        int v = 2000 * 3 + i;
        many_xy[v * 2] = (GLfixed)at[i][0] << 16;
        many_xy[v * 2 + 1] = (GLfixed)at[i][1] << 16;
        many_rgba[v * 4] = 0;
        many_rgba[v * 4 + 1] = (unsigned char)(28 * n);
        many_rgba[v * 4 + 2] = 0;
        many_rgba[v * 4 + 3] = 255;
    }
}

/* Swap to swap, as module_gl; and the calls that took over 400 ms. */
static void triangles_time(const char *what)
{
    unsigned long draw[RENDERS], swap[RENDERS], total, most_d = 0, most_s = 0;
    int f, slow = 0;
    unsigned long long t0, t;
    scene_draw(MANY);
    eglSwapBuffers(dpy, surf);
    t0 = ticks();
    for (f = 0; f < RENDERS; f++) {
        t = ticks();
        scene_draw(MANY);
        draw[f] = us_since(t);
        t = ticks();
        eglSwapBuffers(dpy, surf);
        swap[f] = us_since(t);
    }
    total = us_since(t0);
    for (f = 0; f < RENDERS; f++) {
        most_d = draw[f] > most_d ? draw[f] : most_d;
        most_s = swap[f] > most_s ? swap[f] : most_s;
        slow += draw[f] > 400000 || swap[f] > 400000;
    }
    out("tri: %s: %lu us a frame (%d frames drawn and swapped in %lu us); the longest draw %lu us, "
        "the longest swap %lu us, %d frames with a call over 400 ms",
        what, total / RENDERS, RENDERS, total, most_d, most_s, slow);
    if (slow)
        for (f = 0; f < RENDERS; f++)
            out("tri: %s: frame %d: draw %lu us, swap %lu us", what, f + 1, draw[f], swap[f]);
    Sleep(REST_MS);
}

__attribute__((unused)) static void module_triangles(void)
{
    unsigned long *pic = (unsigned long *)malloc((size_t)w * h * 4);
    int n, f, lost = 0;
    MSG msg;
    if (!pic || !load_gles() || !gl_start()) {
        out("tri: 3D not started");
        free(pic);
        return;
    }
    scene_setup(MANY);
    triangles_small();
    triangles_time("2000 triangles of 16 pixels");
    triangles_probes();
    triangles_time("2000 triangles anywhere");
    for (n = 1; n <= 8; n++) {
        unsigned long long t0;
        unsigned long last;
        int pass, x, y;
        for (f = 1; f <= n; f++) {
            strip(f);
            t0 = ticks();
            glClearColorx(0, 0, 0, 65536);
            glClear(0x4000);
            glDrawArrays(4, 0, 2000 * 3 + STRIP);
            last = us_since(t0);
            if (f < n)
                eglSwapBuffers(dpy, surf);
        }
        glFinish();
        Sleep(REST_MS);
        /* The whole screen, twice, and every pixel of the strip counted by
         * the frame it names, 0 for none. The first run (2026-12-26) read
         * one pixel and got nothing for frame 1, while the whole screen read
         * right after held its strip: so one pixel's read, or the first read
         * after a rest, can't be trusted here. */
        for (pass = 0; pass < 2; pass++) {
            int held[10], k, most = 0;
            memset(held, 0, sizeof held);
            glReadPixels(0, 0, w, h, 0x1908, 0x1401, pic);
            for (y = 0; y < h; y++)
                for (x = 0; x < 16; x++) {
                    const unsigned char *c = (const unsigned char *)&pic[y * w + x];
                    /* 6 bits of green on the screen: within 8 of its own. */
                    k = (c[1] + 14) / 28;
                    held[k <= 8 && c[0] <= 8 && c[2] <= 8 ? k : 9]++;
                }
            for (k = 1; k <= 8; k++)
                if (held[k] > held[most] || !most)
                    most = k;
            if (!held[most])
                most = 0;
            f = most;
            out("tri: %d frames back to back, read %d: the strip is frame %d's (%d of %d pixels; %d dark, %d other)", n,
                pass + 1, f, most ? held[most] : 0, 16 * h, held[0], held[9]);
        }
        lost += f != n;
        out("tri: %d frames back to back: the last draw took %lu us", n, last);
        if (n == 1)
            save(L"rp-wmtriangles-1.bin", pic);
        eglSwapBuffers(dpy, surf);
        Sleep(REST_MS);
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&msg);
        SystemIdleTimerReset();
    }
    out("tri: %d of 8 last frames not in the picture; GL error 0x%x", lost, glGetError());
    gl_stop();
    free(pic);
}

/* ---- bench: rp-wmbench beside it ------------------------------------- */

static void module_bench(void)
{
    WCHAR exe[MAX_PATH], logp[MAX_PATH];
    PROCESS_INFORMATION pi;
    HANDLE f;
    DWORD before = 0, size, n;
    char *buf;
    _snwprintf(exe, MAX_PATH, L"%s\\rp-wmbench.exe", dir);
    _snwprintf(logp, MAX_PATH, L"%s\\rp-wm-baseline.txt", dir);
    f = CreateFileW(logp, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    if (f != INVALID_HANDLE_VALUE) {
        before = GetFileSize(f, NULL);
        CloseHandle(f);
    }
    WCHAR args[] = L"suite";
    if (!CreateProcessW(exe, args, NULL, NULL, FALSE, 0, NULL, NULL, NULL, &pi)) {
        out("bench: rp-wmbench.exe not started (error %lu): is it beside rp-wmprobe.exe?",
            (unsigned long)GetLastError());
        return;
    }
    if (WaitForSingleObject(pi.hProcess, 15 * 60 * 1000) == WAIT_TIMEOUT) {
        out("bench: rp-wmbench still running after 15 minutes: left running, its rows (if any) "
            "read as they are");
    } else {
        DWORD code = 0;
        GetExitCodeProcess(pi.hProcess, &code);
        if (code)
            out("bench: rp-wmbench stopped with code %lu (a Windows error number: its log not "
                "opened, likely held by another copy)",
                (unsigned long)code);
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    f = CreateFileW(logp, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        out("bench: no rp-wm-baseline.txt");
        return;
    }
    size = GetFileSize(f, NULL);
    if (size > before && (buf = (char *)malloc(size - before)) != NULL) {
        SetFilePointer(f, (LONG)before, NULL, FILE_BEGIN);
        ReadFile(f, buf, size - before, &n, NULL);
        out("bench: rp-wmbench's rows (%lu bytes) follow", (unsigned long)n);
        WriteFile(logf_, buf, n, &n, NULL);
        FlushFileBuffers(logf_);
        free(buf);
    } else
        out("bench: rp-wmbench wrote nothing");
    CloseHandle(f);
}

/* ---- the module ----------------------------------------------------- */

static LRESULT CALLBACK wndproc(HWND hw, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcW(hw, m, wp, lp);
}

/* What it's doing, in large letters on its own window (v2's first try
 * showed a blank screen for minutes: the owner couldn't tell it ran). */
static void status(const WCHAR *what)
{
    HDC dc = GetDC(win);
    RECT r = {0, 0, w, h};
    MSG msg;
    LOGFONTW lf;
    HFONT big, old;
    if (!dc)
        return;
    memset(&lf, 0, sizeof lf);
    lf.lfHeight = -36;
    lf.lfWeight = FW_BOLD;
    big = CreateFontIndirectW(&lf);
    old = big ? (HFONT)SelectObject(dc, big) : NULL;
    FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
    ExtTextOutW(dc, 16, 80, 0, NULL, L"RetroPane probe", 15, NULL);
    ExtTextOutW(dc, 16, 130, 0, NULL, L"is running.", 11, NULL);
    ExtTextOutW(dc, 16, 180, 0, NULL, L"Don't touch it.", 15, NULL);
    r.top = 280;
    r.left = 16;
    r.right = w - 16;
    DrawTextW(dc, what, -1, &r, DT_LEFT | DT_WORDBREAK);
    if (old)
        SelectObject(dc, old);
    if (big)
        DeleteObject(big);
    ReleaseDC(win, dc);
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
        DispatchMessageW(&msg);
    SystemIdleTimerReset();
}

static void w_show(const WCHAR *what)
{
    status(what);
}

static void say(const WCHAR *a, const WCHAR *b)
{
    MessageBoxW(NULL, b, a, MB_OK | MB_TOPMOST);
}

static void divide1(void)
{
    HKEY key;
    DWORD type, v = 0, size = sizeof v, disp;
    LONG got;
    int run2;
    unsigned long *first, *pic, *ref = NULL;

    if (RegCreateKeyExW(HKEY_LOCAL_MACHINE, KEY, 0, NULL, 0, 0, NULL, &key, &disp) != ERROR_SUCCESS) {
        out("HKLM\\Drivers\\Display\\PowerVR: not opened");
        return;
    }
    got = RegQueryValueExW(key, L"CoreClock", NULL, &type, (BYTE *)&v, &size);
    run2 = got == ERROR_SUCCESS && type == REG_DWORD && v == CORECLOCK_DIV1;
    if (got == ERROR_SUCCESS && !run2) {
        out("CoreClock is already set (type %lu, %lu) and not this tool's: nothing changed",
            (unsigned long)type, (unsigned long)v);
        RegCloseKey(key);
        say(L"rp-wmprobe", L"CoreClock was set already: nothing changed. See rp-wmprobe.txt.");
        return;
    }
    out("== module 1, divide 1 under Dell's driver: run %d (CoreClock %s)", run2 ? 2 : 1,
        run2 ? "75000000" : "absent: Dell's default");
    if (run2) {
        /* First of all: the next reset is back to normal whatever happens. */
        RegDeleteValueW(key, L"CoreClock");
        RegFlushKey(key);
        out("CoreClock deleted (the next soft reset is back to normal)");
    }
    log_clocks(run2 ? "run 2 before" : "run 1 before");

    first = (unsigned long *)malloc((size_t)w * h * 4);
    pic = (unsigned long *)malloc((size_t)w * h * 4);
    if (run2)
        ref = (unsigned long *)malloc((size_t)w * h * 4);
    if (!first || !pic || (run2 && !ref)) {
        out("no memory for the pictures");
        RegCloseKey(key);
        return;
    }
    if (run2 && !load(L"rp-wmprobe-ref.bin", ref)) {
        out("run 1's reference (rp-wmprobe-ref.bin) not found: compared within this run only");
        free(ref);
        ref = NULL;
    }
    if (!load_gles() || !gl_start()) {
        RegCloseKey(key);
        return;
    }
    draws(first, pic, ref);
    log_clocks(run2 ? "run 2 after" : "run 1 after");
    log_table(run2 ? "run 2 after" : "run 1 after");
    /* v3: the whole state, with the GLES context still alive, as the
     * core was left by the last draw. */
    status(run2 ? L"9 of 9: divide 1 under Dell's driver: reading the chip's state (run 2)"
                : L"9 of 9: divide 1 under Dell's driver: reading the chip's state (run 1)");
    log_state(run2 ? "run 2 after" : "run 1 after");
    /* v5: every word, for the diff with the loader's (test G9). */
    status(run2 ? L"9 of 9: divide 1 under Dell's driver: reading every register (run 2)"
                : L"9 of 9: divide 1 under Dell's driver: reading every register (run 1)");
    log_full(run2 ? "wm div1" : "wm div2");
    /* v4: Dell's frame, with the context still open (nothing drawn since). */
    status(run2 ? L"9 of 9: divide 1 under Dell's driver: copying the chip's memory (run 2, about a minute)"
                : L"9 of 9: divide 1 under Dell's driver: copying the chip's memory (run 1, about a minute)");
    capture(run2 ? L"rp-wmprobe-div1-vram.bin" : L"rp-wmprobe-div2-vram.bin");
    /* v6: the frame rendered again in place, RetroPane's way (test W1). */
    status(run2 ? L"9 of 9: divide 1 under Dell's driver: his frame again, our way (run 2)"
                : L"9 of 9: divide 1 under Dell's driver: his frame again, our way (run 1)");
    rerender(run2 ? "wm div1" : "wm div2");
    gl_stop();
    if (!run2) {
        save(L"rp-wmprobe-ref.bin", first);
        v = CORECLOCK_DIV1;
        RegSetValueExW(key, L"CoreClock", 0, REG_DWORD, (const BYTE *)&v, sizeof v);
        RegFlushKey(key);
        out("CoreClock set to 75000000: soft-reset, then run rp-wmprobe again");
        RegCloseKey(key);
        say(L"rp-wmprobe: run 1 done",
            L"Now soft-reset the Axim, then run rp-wmprobe again (run 2).");
    } else {
        save(L"rp-wmprobe-div1.bin", first);
        out("run 2 done; soft-reset to return to normal");
        RegCloseKey(key);
        say(L"rp-wmprobe: run 2 done", L"Done. Soft-reset to return to normal. Log: rp-wmprobe.txt");
    }
    free(first);
    free(pic);
    free(ref);
}

#ifdef TRIANGLES_ONLY
#define LOG_NAME L"%s\\rp-wmtriangles.txt"
#else
#define LOG_NAME L"%s\\rp-wmprobe.txt"
#endif

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPWSTR cmd, int show)
{
    WCHAR path[MAX_PATH];
    WNDCLASSW wc;
    WCHAR *slash;
    (void)prev;
    (void)cmd;
    (void)show;
    QueryPerformanceFrequency(&freq);
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    slash = wcsrchr(dir, L'\\');
    if (slash)
        *slash = 0;
    _snwprintf(path, MAX_PATH, LOG_NAME, dir);
    logf_ = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_ALWAYS, 0, NULL);
    if (logf_ == INVALID_HANDLE_VALUE)
        return 1;
    SetFilePointer(logf_, 0, NULL, FILE_END);
    out("rp-wmprobe v9 (Windows Mobile probe and baseline suite; the chip's registers, state and memory after Dell's draws; his frame again our way, after our set-up steps and with the rest of local memory replaced), tick %lu",
        (unsigned long)GetTickCount());

    /* The triangles read no 2700G register: not even mapped. */
#ifndef TRIANGLES_ONLY
    sys = map_phys(SYS_PHYS, 0x2000);
    mbx = map_phys(MBX_PHYS, 0x1000);
#endif

    w = 480;
    h = 640;
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = wndproc;
    wc.hInstance = inst;
    wc.lpszClassName = L"rp-wmprobe";
    RegisterClassW(&wc);
    /* Topmost and in front: v2's run 1 had other programs (the weather
     * app's updates, likely) drawing over the window, which spoilt its
     * read-backs and slowed its drawing 200 times. */
    win = CreateWindowExW(WS_EX_TOPMOST, L"rp-wmprobe", L"rp-wmprobe", WS_VISIBLE | WS_POPUP, 0, 0,
                          w, h, NULL, NULL, inst, NULL);
    if (win)
        SetForegroundWindow(win);
    if (!win) {
        out("no window, error %lu", (unsigned long)GetLastError());
        return 1;
    }
    {
        const WCHAR *other = another_copy();
        if (other) {
            WCHAR msg[MAX_PATH + 96];
            char name[64];
            int k;
            for (k = 0; other[k] && k < 63; k++)
                name[k] = (char)other[k];
            name[k] = 0;
            out("not run: %s is already running (two at once spoil each other's timings and logs)",
                name);
            _snwprintf(msg, MAX_PATH + 96,
                       L"Not started: %s is already running. Close it (or soft-reset), then "
                       L"start rp-wmprobe again.",
                       other);
            status(msg);
            Sleep(20000);
            CloseHandle(logf_);
            return 1;
        }
    }
#ifdef TRIANGLES_ONLY
    status(L"3D triangles through Dell's driver, about 2 minutes. It closes itself.");
    module_triangles();
#else
    out("== probes and baselines");
    status(L"1 of 9: Windows Mobile itself");
    module_env();
    status(L"2 of 9: the processor's registers");
    module_pxa();
    status(L"3 of 9: the graphics chip's registers");
    module_2700g();
    status(L"4 of 9: Dell's driver settings");
    module_reg();
    status(L"5 of 9: memory page hops");
    module_hop();
    status(L"6 of 9: graphics memory reads");
    module_vram();
    status(L"7 of 9: 3D through Dell's driver (flashes)");
    module_gl();
    status(L"8 of 9: rp-wmbench (about 30 seconds, flashes)");
    module_bench();
    status(L"9 of 9: divide 1 under Dell's driver");
    out("== module 1");
    divide1();
#endif
    out("== end");
    CloseHandle(logf_);
    return 0;
}
