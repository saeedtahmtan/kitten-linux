# Kitten Linux

```
 /\_/\     os      Kitten Linux
( o.o )    host    the machine it boots on (DMI)
 > ^ <     memory  low: no daemons, no userland
(")(")_/   cpu     low: nothing runs unless you type it
           kernel  build machine's drivers, built in
```

A kernel built for the hardware it is compiled on and a static Rust `init`
as PID 1. No distro, no GNU userland.

    ./build.sh              # build/ownlinux.efi, boot it from a USB stick
    sh tools/make-iso.sh    # or build/ownlinux.iso

Secure Boot off (the image is unsigned), or enroll your key. The installer
erases the disk you pick and copies `/init` onto the root. See
[docs/install.md](docs/install.md) and [docs/develop.md](docs/develop.md), and
`AGENTS.md` for the rules.
