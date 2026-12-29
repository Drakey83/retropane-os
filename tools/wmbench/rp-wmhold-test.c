/* rp-wmhold.h on the PC: `cc -fsanitize=address,undefined` this file, then run
 * it with rp-wmwake.exe and the address of a function in it (hex). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "rp-wmhold.h"

static int bad;

static void want(const char *what, int ok, const char *why)
{
    printf("  %s %s (%s)\n", ok ? "ok " : "BAD", what, why);
    bad += !ok;
}

int main(int argc, char **argv)
{
    static unsigned char head[HEAD_BYTES];
    Part p[MOST_PARTS];
    const char *why = "";
    unsigned here, n, k, cut;
    int parts;
    FILE *f = argc > 2 ? fopen(argv[1], "rb") : NULL;
    if (!f)
        return 2;
    n = (unsigned)fread(head, 1, sizeof head, f);
    fclose(f);
    here = (unsigned)strtoul(argv[2], NULL, 16);
    parts = parts_of(head, n, here, p, &why);
    want("the real program: its parts found", parts >= 3, parts ? "held" : why);
    for (k = 0; (int)k < parts; k++)
        printf("      %08x, %u bytes\n", p[k].at, p[k].size);
    /* What went wrong on the X51v: a handle where an address was wanted.
     * One that looks like nothing, one that looks like a place in RAM, one
     * in another program's slot, one inside the program but not in code. */
    want("a handle, 0c5f3a2e: refused, not read", !parts_of(head, n, 0x0c5f3a2e, p, &why), why);
    want("a handle that looks like RAM, 8c5f3a2e: refused, not read", !parts_of(head, n, 0x8c5f3a2e, p, &why), why);
    want("a handle in a program's slot, 02011000: refused", !parts_of(head, n, 0x02011000, p, &why), why);
    want("0: refused", !parts_of(head, n, 0, p, &why), why);
    want("ffffffff: refused", !parts_of(head, n, 0xFFFFFFFF, p, &why), why);
    want("an address in its data: refused", !parts_of(head, n, 0x10000 + 0x20, p, &why), why);
    /* Every shorter file, each in memory of exactly its size. */
    for (cut = 0; cut < n; cut++) {
        unsigned char *c = malloc(cut ? cut : 1);
        memcpy(c, head, cut);
        parts_of(c, cut, here, p, &why);
        free(c);
    }
    want("every shorter file read without leaving it", 1, "4096 lengths");
    /* Any one byte of the head wrong, then 200,000 heads of rubbish. */
    for (k = 0; k < 1024 && k < n; k++) {
        unsigned char was = head[k];
        for (cut = 0; cut < 256; cut += 5) {
            head[k] = (unsigned char)cut;
            parts = parts_of(head, n, here, p, &why);
            if (parts < 0 || parts > MOST_PARTS)
                bad++;
        }
        head[k] = was;
    }
    srand(1);
    for (k = 0; k < 200000; k++) {
        for (cut = 0; cut < 40; cut++)
            head[rand() % 640] = (unsigned char)rand();
        head[0] = 'M'; head[1] = 'Z';
        parts_of(head, n, here, p, &why);
        if (k % 50 == 0 && (f = fopen(argv[1], "rb"))) {
            n = (unsigned)fread(head, 1, sizeof head, f);
            fclose(f);
        }
    }
    want("wrong bytes read without leaving it", 1, "252,000 heads");
    printf("RP-WMHOLD: %d BAD\n", bad);
    return bad != 0;
}
