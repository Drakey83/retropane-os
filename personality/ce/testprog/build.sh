#!/bin/sh
# Builds hello.c with CeGCC (in WSL here; ~/cegcc), as any homebrew Windows
# CE program is built: hello.wmexe, its imports by name, CeGCC's own way, and
# hello-n.wmexe, by number, as Microsoft's tools do and every game has them
# (the numbers from ../api/src/numbers). The files are kept beside this, so a
# build of RetroPane needs no CeGCC.
set -e
cd "$(dirname "$0")"
bin="${CEGCC:-$HOME/cegcc/bin}/arm-mingw32ce"
flags="-O2 -mcpu=xscale -Wall -s
    -Wl,--major-subsystem-version,5,--minor-subsystem-version,1"
lib=$(mktemp -d)
trap 'rm -r "$lib"' EXIT
{
    echo "LIBRARY COREDLL.dll"
    echo "EXPORTS"
    grep -o '("[A-Za-z_][A-Za-z0-9_]*",[1-9][0-9]*)' ../api/src/numbers/coredll.rs |
        sed 's/("\(.*\)",\(.*\))/\1 @ \2 NONAME/'
} > "$lib/coredll.def"
# (from there: it leaves thousands of small files where it runs until its end)
(cd "$lib" && "$bin-dlltool" -d coredll.def -l libcoredll.a)
"$bin-gcc" $flags -o hello.wmexe hello.c
"$bin-gcc" $flags -L"$lib" -o hello-n.wmexe hello.c
"$bin-gcc" $flags -L"$lib" -o window.wmexe window.c
# The thread test both systems run, one file for the two (R1151).
"$bin-gcc" $flags -L"$lib" -o rp-wmthreads.wmexe ../../../tools/wmbench/rp-wmthreads.c
