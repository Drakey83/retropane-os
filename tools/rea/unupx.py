"""A UPX-packed Windows CE program unpacked by its own stub, in the Unicorn ARM simulator.

    wsl -e ~/re/unicorn-venv/bin/python tools/rea/unupx.py PowerExe.exe out.exe

The stub is run from the entry point with nothing of Windows there, until it makes its first call out
(it then looks its imports up) or leaves its own section. By then the code is unpacked, addresses
put right or not; the picture in memory is written as a plain PE for `rea.sh decompile-all`. For
reading only: the output isn't run and stays under local/ (Dell's code gives facts, never source).
"""

import struct
import sys

from unicorn import UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_MEM_INVALID, UC_MODE_ARM, Uc, UcError
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_SP

d = open(sys.argv[1], "rb").read()
pe = struct.unpack_from("<I", d, 60)[0]
n, opt = struct.unpack_from("<H", d, pe + 6)[0], struct.unpack_from("<H", d, pe + 20)[0]
entry, base, size = (struct.unpack_from("<I", d, pe + o)[0] for o in (40, 52, 80))
size = (size + 0xFFF) & ~0xFFF
table = pe + 24 + opt
parts = [struct.unpack_from("<8sIIII", d, table + 40 * k) for k in range(n)]

uc = Uc(UC_ARCH_ARM, UC_MODE_ARM)
uc.mem_map(base, size)
uc.mem_write(base, d[:0x400])
for _, _, at, raw, off in parts:
    uc.mem_write(base + at, d[off : off + raw])
STACK, OUT = 0x7000_0000, 0x6000_0000
uc.mem_map(STACK, 0x10_0000)
uc.mem_map(OUT, 0x1000)
uc.reg_write(UC_ARM_REG_SP, STACK + 0xF_0000)
uc.reg_write(UC_ARM_REG_LR, OUT)
_, vsize, stub, _, _ = parts[1]
why = []


def step(uc, at, _size, _user):
    if not base + stub <= at < base + stub + 0x1_0000:
        why.append(f"left its section for {at:#x}")
        uc.emu_stop()


def bad(uc, _kind, at, _size, _value, _user):
    why.append(f"touched {at:#x} from {uc.reg_read(UC_ARM_REG_PC):#x}")
    return False


uc.hook_add(UC_HOOK_CODE, step)
uc.hook_add(UC_HOOK_MEM_INVALID, bad)
try:
    uc.emu_start(base + entry, 0, timeout=60_000_000)
except UcError as e:
    why.append(str(e))
image = bytearray(uc.mem_read(base, size))
print(f"{sys.argv[1]}: stopped: {'; '.join(why)}")
print(f"first section: {sum(1 for b in image[parts[0][2]:parts[0][2] + parts[0][1]] if b)} bytes not 0")
# every section's bytes at its own address in the file
for k, (_, v, at, _, _) in enumerate(parts):
    v = (v + 0xFFF) & ~0xFFF
    struct.pack_into("<IIII", image, table + 40 * k + 8, v, at, v, at)
struct.pack_into("<I", image, pe + 60, 0x1000)
open(sys.argv[2], "wb").write(image)
