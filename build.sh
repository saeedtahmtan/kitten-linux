#!/bin/sh
# Build: static Rust PID 1 -> initramfs -> minimal kernel -> one Ventoy-bootable UKI.
set -eu
cd "$(dirname "$0")"

ROOT=$(pwd)
BUILD=$ROOT/build
KSRC=${KSRC:-$(sh "$ROOT/fetch-kernel.sh")}
OUT=$BUILD/ownlinux.efi
JOBS=${JOBS:-$(nproc)}

mkdir -p "$BUILD"

# 1. static PID 1 and installer (no libc dependency at runtime)
RUSTFLAGS="-C target-feature=+crt-static" \
    cargo build --release --manifest-path init/Cargo.toml
INIT=$ROOT/init/target/release/init
INSTALLER=$ROOT/init/target/release/installer
for bin in "$INIT" "$INSTALLER"; do
    file "$bin" | grep -q static || { echo "$bin is not static" >&2; exit 1; }
done

# 2. initramfs: /dev/console node, PID 1, installer, and blank ext4/btrfs
# images the installer copies to each partition (no mkfs in the image).
CC=${CC:-cc}
$CC -O2 -o "$BUILD/gen_init_cpio" "$KSRC/usr/gen_init_cpio.c"
EXT4=$BUILD/blank.ext4
BTRFS=$BUILD/blank.btrfs
truncate -s 64M "$EXT4"
# 4 KiB blocks: grow() resizes in 4 KiB units, the kernel default for small
# filesystems would be 1 KiB and the root would end up a quarter of its size.
mke2fs -q -t ext4 -b 4096 -F -L kitten "$EXT4"
truncate -s 128M "$BTRFS"
mkfs.btrfs -q -f -L kitten "$BTRFS"
printf 'dir /dev 0755 0 0\nnod /dev/console 0600 0 0 c 5 1\n' > "$BUILD/initramfs.spec"
printf 'file /init %s 0755 0 0\nfile /installer %s 0755 0 0\nfile /blank.ext4 %s 0644 0 0\nfile /blank.btrfs %s 0644 0 0\n' \
    "$INIT" "$INSTALLER" "$EXT4" "$BTRFS" >> "$BUILD/initramfs.spec"
"$BUILD/gen_init_cpio" "$BUILD/initramfs.spec" | gzip -9 > "$BUILD/initramfs.cpio.gz"

# 3. kernel config: the machine it is built on decides.
KDIR=$BUILD/kernel
mkdir -p "$KDIR"
# defconfig is the base; localyesconfig keeps the drivers this machine has
# loaded and drops the rest of the modules. Distro configs were tried and were
# bigger (they carry the distro's non-hardware features), which is the wrong
# direction for a low-RAM image.
make -C "$KSRC" O="$KDIR" defconfig >/dev/null
# Build on the machine it will boot on; a VM or WSL describes only its own
# virtual hardware. Drivers not loaded at build time are dropped.
make -C "$KSRC" O="$KDIR" localyesconfig >/dev/null
cat "$ROOT/kernel.fragment" >> "$KDIR/.config"
# NR_CPUS comes from the machine this is built on, not a fixed number.
CPUS=$(getconf _NPROCESSORS_ONLN 2>/dev/null || nproc 2>/dev/null || echo 2)
[ "$CPUS" -ge 2 ] || CPUS=2
printf 'CONFIG_NR_CPUS=%s\n' "$CPUS" >> "$KDIR/.config"
# Embed the initramfs in the kernel: the EFI stub does not read UKI .initrd sections.
printf 'CONFIG_INITRAMFS_SOURCE="%s"\n' "$BUILD/initramfs.cpio.gz" >> "$KDIR/.config"
make -C "$KSRC" O="$KDIR" olddefconfig >/dev/null

# 4. kernel
make -C "$KSRC" O="$KDIR" -j"$JOBS" bzImage

# 5. the bzImage is already a PE32+ EFI application with stub, cmdline and initrd built in
cp "$KDIR/arch/x86/boot/bzImage" "$OUT"

ls -lh "$OUT"
