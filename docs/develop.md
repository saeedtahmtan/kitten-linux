# Develop in QEMU

QEMU tests the installer, login and shell. It cannot prove the image works:
only a real-hardware boot does.

    ./build.sh                      # rebuild the UKI
    sh tools/qemu-boot.sh --fresh   # blank disk: run the installer
    sh tools/qemu-boot.sh           # boot the installed disk again

- Serial console only, 2 GB RAM, one 1 GB virtio disk (`build/disk.img`).
  Ctrl-A then x quits.
- `--fresh` deletes the test disk first. Without it, a disk with an installed
  `/init` is booted directly instead of the installer.
- KVM is used when `/dev/kvm` is writable; otherwise expect slow boots.
- The log goes to `/tmp/opencode/qemu-boot.log`, or the path you pass.
- The script's exit status can be 0 even after a timeout, because the output
  runs through `tee`: read the log, not `$?`.

The serial console reads whole lines, so scripts must send each key step
separately; Esc is `\x1b`, arrows are `\x1b[A`/`\x1b[B`, Enter is `\r`.

Inspect the test disk from the host:

    sfdisk -d build/disk.img
