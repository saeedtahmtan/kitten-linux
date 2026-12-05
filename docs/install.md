# Install

1. `./build.sh` makes `build/ownlinux.efi`.
2. Copy it to a USB stick (Ventoy works) and boot with Secure Boot off, or
   enroll your key.
3. Pick the disk, then edit the layout. `s` suggests a full-disk `/`; Enter on
   unallocated adds a partition; `f` or ←/→ swaps ext4 and btrfs; `d` deletes.
   Continue needs a `/`.
4. Choose a username, password and timezone. Install erases that disk.
5. Press Enter at the end and log in at `kitten login:`.

The image is built for the hardware of the machine it was compiled on:
`build.sh` enables the drivers that machine has loaded and drops the rest, so
build it on the machine it will boot on. Nothing needs a package manager:
`/init` is the whole userland, and the drivers are built into the kernel.

`shortcut:` there is no bootloader yet, so the installed disk has no kernel of
its own: boot the USB stick again and it switches into the installed system.
