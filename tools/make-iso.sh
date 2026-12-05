#!/bin/sh
# Wrap the built UKI into a UEFI-bootable ISO (El Torito).
# Needs: xorriso, mtools, dosfstools (mkfs.vfat).
# Usage: sh tools/make-iso.sh [ownlinux.efi] [ownlinux.iso]
set -eu
cd "$(dirname "$0")/.."

EFI=${1:-build/ownlinux.efi}
ISO=${2:-build/ownlinux.iso}
[ -f "$EFI" ] || { echo "No $EFI, run ./build.sh first" >&2; exit 1; }
for tool in xorriso mkfs.vfat mmd mcopy; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# Firmware mounts the El Torito image as a FAT filesystem, so the UKI goes
# inside one. The plain copy on the ISO is for tools that browse it.
dd if=/dev/zero of="$TMP/efi.img" bs=1M count=32 status=none
mkfs.vfat -n KITTEN "$TMP/efi.img" >/dev/null
mmd -i "$TMP/efi.img" ::/EFI ::/EFI/BOOT
mcopy -i "$TMP/efi.img" "$EFI" ::/EFI/BOOT/BOOTX64.EFI
mkdir -p "$TMP/EFI/BOOT"
cp "$EFI" "$TMP/EFI/BOOT/BOOTX64.EFI"

xorriso -as mkisofs -o "$ISO" -V KITTEN \
    -e efi.img -no-emul-boot -isohybrid-gpt-basdat "$TMP"

ls -lh "$ISO"
