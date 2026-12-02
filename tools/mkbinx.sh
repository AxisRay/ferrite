#!/bin/sh
# Build and pack a Ferrite image for the RM-08's stock bootloader (.binX, Radtel's USB HID flasher's file), the sibling
# of tools/mkbtf.sh (the RT-950 Pro's .btf). Receive only: there is no transmit build for the RM-08.
#
#   tools/mkbinx.sh            # target/ferrite-rm08.binX, the receive build (`cargo fw --features radio-rm08`)
#   tools/mkbinx.sh bringup    # target/ferrite-rm08-bringup.binX: the bring-up build (bench commands, key test)
#   just image receive rm08    # the same through just (`just image bringup rm08` for the other)
#
# Every RM-08 build writes no SPI flash (ferrite_core::layout::RADIO_WRITABLE is empty), never sends on the mic's line
# (UART4) and keeps the Bluetooth module off (~/Code/rm08/HW.md).
#
# The .binX: the flat image (load at 0x08004000), padded with at least 1 KB of 0xFF (tools/binx.py: the encoding never
# changes 0xFF, so the stock file's plain tail, whatever its rule, is covered), then encoded with tools/binx.py (the
# operation is its own inverse). Checked before it is written: the model tag "C8000       " at 0x3E0 and 0x7E0 (the
# bootloader's check), the reset vector inside the image, and a decode of the file gives the padded image back.
# Nothing here sends anything to a radio.
set -e
cd "$(dirname "$0")/.."
name=ferrite-rm08
build="fw --features radio-rm08"
case "$1" in
    ""|receive) ;;
    bringup) name=ferrite-rm08-bringup build="fw-bringup --features radio-rm08" ;;
    tx|tx-bench) echo "the RM-08 has no transmit build (HW.md rule 2)" >&2; exit 2 ;;
    *) echo "usage: $0 [receive | bringup]" >&2; exit 2 ;;
esac
elf=target/thumbv7em-none-eabihf/release/ferrite
cargo $build
check=$(python3 tools/slowcheck.py "$elf") || { echo "$check"; exit 1; }
echo "$check" | tail -1
check=$(python3 tools/stackcheck.py "$elf" 2>&1) || { echo "$check"; exit 1; }
echo "$check" | tail -1
bin=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/host: //p')/bin
"$bin/llvm-objcopy" -O binary "$elf" "target/$name.bin"
python3 - "target/$name.bin" "target/$name.binX" <<'EOF'
import struct, sys
sys.path.insert(0, "tools")
import binx
src, dst = sys.argv[1], sys.argv[2]
img = open(src, "rb").read()
TAG = b"C8000       \0\0\0\0"
for off in (0x3E0, 0x7E0):
    if img[off:off + 16] != TAG:
        sys.exit(f"{src}: model tag at {off:#x} is {img[off:off + 16]!r}, not {TAG!r}")
sp, reset = struct.unpack_from("<II", img, 0)
if not (binx.APP_BASE <= reset & ~1 < binx.APP_BASE + len(img)) or not 0x2000_0000 < sp <= 0x2001_8000:
    sys.exit(f"{src}: vectors look wrong (sp {sp:#x}, reset {reset:#x}) for an image at {binx.APP_BASE:#x}")
pad = 1024 + (-(len(img) + 1024)) % 56  # at least 1 KB of 0xFF, to a whole 56-byte flasher packet
padded = img + b"\xff" * pad
enc = binx.crypt(padded)
if binx.crypt(enc) != padded or enc[-pad:] != b"\xff" * pad:
    sys.exit("binx round trip failed")
open(dst, "wb").write(enc)
print(f"{dst}: {len(enc)} bytes ({len(img)} image + {pad} 0xFF), load at {binx.APP_BASE:#010x}, reset {reset:#010x}")
EOF
shasum -a 256 "target/$name.binX"
