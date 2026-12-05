#!/bin/sh
# Boot the current kernel in QEMU with a serial console only.
# Usage: tools/qemu-boot.sh [--fresh] [logfile]     (Ctrl-A x quits)
#   --fresh  delete build/disk.img first, so the installer runs again
set -eu
cd "$(dirname "$0")/.."

KERNEL=build/kernel/arch/x86/boot/bzImage
FRESH=
[ "${1:-}" = "--fresh" ] && { FRESH=1; shift; }
LOG=${1:-/tmp/opencode/qemu-boot.log}
[ -f "$KERNEL" ] || { echo "no $KERNEL - run ./build.sh first" >&2; exit 1; }

ACCEL=
[ -w /dev/kvm ] && ACCEL="-enable-kvm -cpu host"

# Blank virtio disk for installer/mount tests; build/ is git-ignored.
DISK=build/disk.img
[ -n "$FRESH" ] && rm -f "$DISK"
[ -f "$DISK" ] || truncate -s 1G "$DISK"

# -no-reboot turns a guest reset into an exit, keeping the log.
# shellcheck disable=SC2086
qemu-system-x86_64 $ACCEL -m 2048 -smp 2 \
    -kernel "$KERNEL" \
    -append console=ttyS0 \
    -drive file="$DISK",format=raw,if=virtio \
    -nographic -no-reboot 2>&1 | tee "$LOG"
