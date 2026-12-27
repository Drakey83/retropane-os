# romdump

Unpacks Dell Axim X51v Windows Mobile ROM images (`.nb0`) and rebuilds the
driver DLLs as ordinary PE files, so they can be studied for
**interoperability** (see [`docs/CLEANROOM.md`](../../docs/CLEANROOM.md)).

- Reads the partition table: XIP (update loader), XIP (kernel), IMGFS.
- Reads XIP images (`ROMHDR`, module TOC, files): `coredll.dll`, registry hives,
  boot drivers. Uncompressed items only (the X51v's main XIP is uncompressed).
- Walks IMGFS: files, modules, sections, long names.
- Decompresses LZX chunks (64 KiB window) via the `lzxd` crate.
- Rebuilds modules from Windows CE's `e32_rom`/`o32_rom` headers into PE files.
  It moves relocated data references back to the image base, using PE base
  relocations when present, or else ARM literal pools (IMGFS modules often use
  Windows CE's compact relocation format), and trims directories to the stored
  data, so the files load in standard PE tools.

Verified on LennySh WM6.1 A08 and L11 images: all 1,025 / 997 items extract.

**The X50v's StrataFlash images** (`MSFLSH50` at 0x1000; first read
2026-11-13 on `WM50_K_A12_X50v_WM65_EN.nb0`): the partition table counts
4 KiB logical sectors behind a flash translation layer (each 256 KiB block:
63 sectors, then a map of logical sector numbers in its last 4 KiB).
`src/flash.rs` rebuilds the logical image first; the IMGFS (374 modules)
and the kernel XIP (type `0x22`, 25 modules) then read as on the X51v. Its
update-loader XIP isn't placed yet (skipped with a note).

**Dell's WM2003SE update images** (`ROM/English/Axim*_A0x*.IMG` inside the
system updates such as R101809, first read 2026-12-09): the file is XORed
with a 64-byte key (found from the image's own padding, `src/dellimg.rs`),
then flat XIP regions one after another. Their files and many module
sections use Windows CE's ROM compression: 4 KiB LZX blocks behind a table
of 3-byte offsets (`src/cecompr.rs`). `romdump flat` lists or extracts them.

## Usage

```bash
cargo run -p romdump -- info    local/rom/image.nb0
cargo run -p romdump -- list    local/rom/image.nb0
cargo run -p romdump -- extract local/rom/image.nb0 local/drivers ddi_2700g.dll libGLES_CL.dll
cargo run -p romdump -- extract local/rom/image.nb0 local/imgfs        # everything
cargo run -p romdump -- header  local/rom/image.nb0 ddi_2700g.dll
cargo run -p romdump -- flat    local/rom/AximX50v_A04EN.IMG                 # list
cargo run -p romdump -- flat    local/rom/AximX50v_A04EN.IMG local/x50v-a04  # extract
```

**Keep all input and output under `local/`** (it's git-ignored). ROM images and
extracted files are Dell/Microsoft property: use your own device's ROM, and never
commit or redistribute them.

## Not yet supported

- Windows CE ROM compression in XIP (used by the X51v's update-loader partition only).
- Decoding Windows CE's compact relocation format (the literal-pool fallback covers code).
- Compression other than LZX (e.g. XPRESS, used by some other WM6 ROMs).
