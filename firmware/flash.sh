#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

profile=release
monitor=0
features=()
for arg in "$@"; do
  case "$arg" in
    --debug) profile=debug ;;
    --monitor) monitor=1 ;;
    --rgb565) features=(--features rgb565) ;;
    *) echo "usage: flash.sh [--debug] [--monitor] [--rgb565]" >&2; exit 2 ;;
  esac
done

if [ "$profile" = release ]; then cargo build --release "${features[@]}"; else cargo build "${features[@]}"; fi

out=target/riscv32imafc-esp-espidf/$profile
python -m esptool --chip esp32p4 elf2image --flash_size 16MB --flash_mode qio -o "$out/firmware.bin" "$out/firmware"
python "$IDF_PATH/components/partition_table/gen_esp32part.py" --flash-size 16MB partitions.csv "$out/partitions.bin"

if [ "${DRY_RUN:-0}" = 1 ]; then
  ls -l "$out/build/bootloader.bin" "$out/partitions.bin" "$out/firmware.bin"
  exit 0
fi

python -m esptool --chip esp32p4 -b 921600 write_flash --flash_size 16MB --flash_mode qio \
  0x2000 "$out/build/bootloader.bin" \
  0x8000 "$out/partitions.bin" \
  0x10000 "$out/firmware.bin"

if [ "$monitor" = 1 ]; then
  espflash monitor --chip esp32p4
fi
