#!/bin/sh
# Builds hello.wmexe from hello.c with CeGCC (in WSL here; ~/cegcc), as any
# homebrew Windows CE program is built. Its file is kept beside it, so a
# build of RetroPane needs no CeGCC.
cd "$(dirname "$0")" || exit 1
"${CEGCC:-$HOME/cegcc/bin/arm-mingw32ce-gcc}" -O2 -mcpu=xscale -Wall -s \
    -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 \
    -o hello.wmexe hello.c
