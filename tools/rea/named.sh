#!/usr/bin/env bash
# Decompiles Windows CE ROM modules with their system calls named and typed.
#   wsl -e bash /mnt/c/.../tools/rea/named.sh <out dir> <dll folders, colon apart> <module path>...
# One <module>.c each in <out dir> (under local/: hardware facts only, never
# committed). Four at a time (JOBS), at low priority; fails if any module did.
set -u
here=$(cd "$(dirname "$0")" && pwd)
export JAVA_HOME=~/re/jdk-21.0.9+10 PATH=~/re/jdk-21.0.9+10/bin:$PATH here
out=$1 folders=$2; shift 2
mkdir -p "$out" ~/re/named
one() {
    m=$1 out=$2 folders=$3 n=$(basename "$1") t=$(date +%s)
    p=$(mktemp -d ~/re/named/XXXXXX)
    cp "$m" "$p/$n"
    IFS=: read -ra dirs <<<"$folders"
    python3 -I "$here/ce_imports.py" "$p/$n" "$p/imports.tsv" "${dirs[@]}" >"$out/$n.log" 2>&1 &&
    nice -n 15 ~/re/ghidra_12.1.4_PUBLIC/support/analyzeHeadless "$p" x -import "$p/$n" \
        -scriptPath "$here" -postScript CeDecompile.java "$p/imports.tsv" "$p/out.c" >>"$out/$n.log" 2>&1
    if [ -s "$p/out.c" ]; then
        cp "$p/out.c" "$out/$n.c"
        echo "$n: $(grep -c '^//====' "$out/$n.c") functions, $(($(date +%s) - t)) s"
    else
        echo "$n: FAILED, see $out/$n.log"
        rm -rf "$p"
        return 1
    fi
    rm -rf "$p"
}
export -f one
printf '%s\0' "$@" | xargs -0 -P "${JOBS:-4}" -I{} bash -c 'one "$@"' _ {} "$out" "$folders"
