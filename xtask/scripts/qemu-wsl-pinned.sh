#!/usr/bin/env bash
# Builds the pinned emulator release (R445) inside WSL/Linux, in a folder of
# its own: ~/retropane-qemu-<tag>. Called by `cargo xtask qemu-pinned` with
# the Windows checkout's path and the release tag xtask pins (QEMU_RELEASE).
#
# The shared ~/retropane-qemu (`cargo xtask qemu`: the Windows checkout's
# HEAD with its edits, for fork work) and the Windows checkout itself are
# left as they are: this folder holds exactly the tag, clean, so the checks'
# release guard (quality audit C41: `git describe --tags --dirty` equal to
# the pin) passes, and the load knob (RETROPANE_EMU_LOAD) can run.
set -euo pipefail

src="${1:?usage: qemu-wsl-pinned.sh <retropane-qemu checkout> <tag>}"
tag="${2:?usage: qemu-wsl-pinned.sh <retropane-qemu checkout> <tag>}"
dst="$HOME/retropane-qemu-$tag"
log="/tmp/retropane-qemu-$tag-build.log"

if [ ! -d "$dst/.git" ]; then
    rm -rf "$dst"
    git -c safe.directory='*' clone -q --no-checkout "$src" "$dst"
fi
git -C "$dst" -c safe.directory='*' fetch -q --tags "$src"
git -C "$dst" -c advice.detachedHead=false checkout -q -f "refs/tags/$tag"
git -C "$dst" clean -q -fdx -e build

mkdir -p "$dst/build"
cd "$dst/build"
if [ ! -f build.ninja ]; then
    # As qemu-wsl-build.sh: GCC 15 and QEMU 9.1's bundled dtc.
    ../configure --target-list=arm-softmmu --disable-docs --disable-werror \
        --disable-tools --disable-guest-agent --enable-sdl --enable-slirp \
        --extra-cflags=-Wno-error=discarded-qualifiers > "$log" 2>&1 \
        || { tail -20 "$log"; exit 1; }
fi
if grep -q '^werror = true' config-meson.cross 2>/dev/null; then
    sed -i 's/^werror = true/werror = false/' config-meson.cross
    ./pyvenv/bin/meson configure -Dwerror=false > /dev/null
fi
if ! make -j"$(nproc)" qemu-system-arm > "$log" 2>&1; then
    grep -A8 FAILED "$log" || tail -20 "$log"
    exit 1
fi
echo "    built: $(./qemu-system-arm --version | head -1) at $dst ($(git -C "$dst" describe --tags --dirty))"
