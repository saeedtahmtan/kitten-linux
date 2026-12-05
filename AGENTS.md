# AGENTS.md

Minimal bootable Linux for the hardware it is compiled on: a kernel configured
from the build machine's own devices plus a static Rust `init` as PID 1. No
distro, no GNU userland. GPU/Vulkan/llama.cpp are roadmap, not current scope.

## Build

- `./build.sh` → `build/ownlinux.efi`, a single-file UKI (kernel EFI stub +
  `.cmdline` + gzip initramfs). `KSRC=` overrides the source; otherwise
  `fetch-kernel.sh` resolves the latest stable from kernel.org.
- Test on real hardware: the laptop, booting the `.efi` from a Ventoy USB. The image is unsigned, so Secure Boot is off or the key is
  enrolled.

## Rules

- Ask before every download; the connection is metered. `fetch-kernel.sh` prompts
  — never bypass or fetch silently.
- Say "works" only after a real-hardware boot. WSL cannot boot this image or test
  the GPU; never report boot or GPU success from WSL.
- Keep the image single-file and self-contained: drivers built-in, no modules, no
  root filesystem.
- Keep `init` dependency-free and statically linked (`+crt-static`). PID 1 must
  not exit — park on EOF.
- New shell commands go in `init/src/commands.rs`; `main.rs` stays the read loop.
- Edit kernel options in `kernel.fragment`; add only the options the feature
  needs. Target the machine the image is built on, not every machine.

## Layout

- `build.sh` — build pipeline and kernel config.
- `fetch-kernel.sh` — latest-stable lookup plus consented download.
- `init/` — the PID 1 crate (`main.rs` REPL, `commands.rs` dispatcher).
- `tools/` — host-side hardware probe (`hw-detect.sh`, `hw-detect.ps1`).
- `docs/` — install and QEMU development guides.
- `build/` — generated; safe to delete.
