// First-boot installer: pick a disk, edit its partition layout, create the
// account, then write the system. One centered screen at a time, arrows to
// move, Esc to go back.
//
// The image ships blank ext4 and btrfs filesystems; installing copies one per
// partition, grows it, then copies /init and the account files into the root.
// shortcut: no bootloader yet, so no ESP partition is created.

use std::path::Path;

use init::auth;
use init::disk;
use init::gpt;
use init::line;
use init::ui::{ask, draw, key, Key, Row};

const ROOT_MIN_MB: u64 = 256;
const PART_MIN_MB: u64 = 128;

struct Part {
    mount: String,
    fs: Fs,
    mb: u64,
}

#[derive(Clone, Copy)]
enum Fs {
    Ext4,
    Btrfs,
}

impl Fs {
    fn name(self) -> &'static str {
        match self {
            Fs::Ext4 => "ext4",
            Fs::Btrfs => "btrfs",
        }
    }

    /// Blank filesystem shipped in the initramfs to copy onto a partition.
    fn template(self) -> &'static str {
        match self {
            Fs::Ext4 => "/blank.ext4",
            Fs::Btrfs => "/blank.btrfs",
        }
    }
}

fn min_mb(p: &Part) -> u64 {
    if p.mount == "/" {
        ROOT_MIN_MB
    } else {
        PART_MIN_MB
    }
}

/// Numeric size prompt for one partition.
fn ask_mb(
    title: &str,
    mount: &str,
    fs: &str,
    min: u64,
    max: u64,
    start: u64,
) -> Option<u64> {
    let mut buf = start.to_string();
    let mut fresh = true; // typing replaces the suggested number
    let mut note = String::new();
    loop {
        let size = buf.parse::<u64>().unwrap_or(0);
        let mut rows = vec![
            Row::plain(format!("Mount   {mount}")),
            Row::plain(format!("Format  {fs}")),
            Row::selected(format!("Size    {buf} MiB")),
            Row::plain(format!("\x1b[90m{min} to {max} MiB\x1b[0m")),
        ];
        if !note.is_empty() {
            rows.push(Row::plain(format!("\x1b[31m{note}\x1b[0m")));
        }
        draw(title, &rows, "Type a size  ·  Enter accept  ·  Esc back");
        note.clear();
        match key()? {
            Key::Enter => match size {
                n if n >= min && n <= max => return Some(n),
                _ => note = format!("Use {min} to {max} MiB"),
            },
            Key::Backspace => {
                buf.pop();
                fresh = false;
            }
            Key::Char(c) if c.is_ascii_digit() => {
                if fresh {
                    buf.clear();
                    fresh = false;
                }
                if buf.len() < 6 {
                    buf.push(c as char);
                }
            }
            Key::Esc => return None,
            _ => {}
        }
    }
}

/// Partition table editor. Starts empty: `s` suggests a layout, Enter on the
/// unallocated row adds a partition, `f` swaps ext4/btrfs, `d` deletes.
fn layout(dev: &str) -> Option<Vec<Part>> {
    let disk_mb = size_of(dev) >> 20;
    let max = disk_mb.saturating_sub(1);
    let mut parts: Vec<Part> = Vec::new();
    let mut sel = 0usize;
    let mut note = String::new();
    loop {
        let used: u64 = parts.iter().map(|p| p.mb).sum();
        let free = max.saturating_sub(used);
        let mut rows = vec![
            Row::plain(format!(
                "Disk  {dev}  ({})  ·  GPT",
                disk::human_size(size_of(dev))
            )),
            Row::plain(String::new()),
            Row::plain(format!(
                "\x1b[90m{:<12}{:<12}{:>9}\x1b[0m",
                "Mount", "Filesystem", "Size"
            )),
        ];
        for (i, p) in parts.iter().enumerate() {
            rows.push(Row {
                text: format!(
                    "{:<12}{:<12}{:>9}",
                    p.mount,
                    p.fs.name(),
                    format!("{} MiB", p.mb)
                ),
                selected: i == sel,
            });
        }
        rows.push(Row {
            text: format!(
                "{:<12}{:<12}{:>9}",
                "unallocated",
                "",
                format!("{free} MiB")
            ),
            selected: sel == parts.len(),
        });
        rows.push(Row::plain(String::new()));
        rows.push(Row {
            text: "Continue".into(),
            selected: sel == parts.len() + 1,
        });
        if !note.is_empty() {
            rows.push(Row::plain(format!("\x1b[31m{note}\x1b[0m")));
        }
        draw(
            "Disk layout",
            &rows,
            "s suggest  ·  Enter edit  ·  ←/→ filesystem  ·  d delete  ·  Esc back",
        );
        note.clear();
        match key()? {
            Key::Up => sel = sel.saturating_sub(1),
            Key::Down => sel = (sel + 1).min(parts.len() + 1),
            Key::Char(b's') | Key::Char(b'S') => {
                parts = vec![Part {
                    mount: "/".into(),
                    fs: Fs::Ext4,
                    mb: max,
                }];
                sel = 0;
            }
            Key::Char(b'f') | Key::Char(b'F') | Key::Left | Key::Right => {
                if let Some(p) = parts.get_mut(sel) {
                    p.fs = match p.fs {
                        Fs::Ext4 => Fs::Btrfs,
                        Fs::Btrfs => Fs::Ext4,
                    };
                }
            }
            Key::Char(b'd') | Key::Char(b'D') => {
                if sel < parts.len() {
                    parts.remove(sel);
                    sel = sel.min(parts.len());
                }
            }
            Key::Enter if sel < parts.len() => {
                let p = &parts[sel];
                let max = p.mb + free;
                if let Some(mb) =
                    ask_mb("Partition size", &p.mount, p.fs.name(), min_mb(p), max, p.mb)
                {
                    parts[sel].mb = mb;
                }
            }
            Key::Enter if sel == parts.len() => {
                let Some(mount) = ask("New partition", "Mount point: ", false, "") else {
                    continue;
                };
                let mount = mount.trim().to_string();
                let min = if mount == "/" {
                    ROOT_MIN_MB
                } else {
                    PART_MIN_MB
                };
                if !mount.starts_with('/') {
                    note = "Mount points start with /".into();
                } else if parts.iter().any(|p| p.mount == mount) {
                    note = format!("{mount} is already used");
                } else if free < min {
                    note = format!("No room: {free} MiB free");
                } else if let Some(mb) =
                    ask_mb("New partition", &mount, "ext4", min, free, free)
                {
                    parts.push(Part {
                        mount,
                        fs: Fs::Ext4,
                        mb,
                    });
                    sel = parts.len() - 1;
                }
            }
            Key::Enter => {
                if parts.iter().any(|p| p.mount == "/") {
                    return Some(parts);
                }
                note = "Create a / partition first (s suggests one)".into();
            }
            Key::Esc => return None,
            _ => {}
        }
    }
}

fn ask_timezone() -> Option<&'static str> {
    let mut sel = 0;
    loop {
        let rows: Vec<Row> = init::TIMEZONES
            .iter()
            .enumerate()
            .map(|(i, (name, off))| Row {
                text: format!(
                    "{:<22} UTC{}{:02}:{:02}",
                    name,
                    if *off < 0 { "-" } else { "+" },
                    off.abs() / 60,
                    off.abs() % 60
                ),
                selected: i == sel,
            })
            .collect();
        draw("Timezone", &rows, "↑/↓ choose  ·  Enter accept  ·  Esc back");
        match key()? {
            Key::Up => sel = sel.saturating_sub(1),
            Key::Down => sel = (sel + 1).min(init::TIMEZONES.len() - 1),
            Key::Enter => return Some(init::TIMEZONES[sel].0),
            Key::Esc => return None,
            _ => {}
        }
    }
}

fn confirm(dev: &str, parts: &[Part], user: &str, tz: &str) -> bool {
    let disk_mb = size_of(dev) >> 20;
    let used: u64 = parts.iter().map(|p| p.mb).sum();
    let free = disk_mb.saturating_sub(1).saturating_sub(used);
    let mut sel = 1; // default to No
    loop {
        let mut rows = vec![
            Row::plain(format!(
                "Disk  {dev}  ({})  ·  GPT",
                disk::human_size(size_of(dev))
            )),
            Row::plain(String::new()),
            Row::plain(format!(
                "\x1b[90m{:<12}{:<12}{:>9}\x1b[0m",
                "Mount", "Filesystem", "Size"
            )),
        ];
        for p in parts {
            rows.push(Row::plain(format!(
                "{:<12}{:<12}{:>9}",
                p.mount,
                p.fs.name(),
                format!("{} MiB", p.mb)
            )));
        }
        rows.push(Row::plain(format!(
            "{:<12}{:<12}{:>9}",
            "unallocated",
            "",
            format!("{free} MiB")
        )));
        rows.push(Row::plain(String::new()));
        rows.push(Row::plain(format!("User   {user}")));
        rows.push(Row::plain(format!("Zone   {tz}")));
        rows.push(Row::plain(String::new()));
        rows.push(Row::plain("Everything on that disk will be erased."));
        rows.push(Row::plain(String::new()));
        rows.push(Row {
            text: "Install".into(),
            selected: sel == 0,
        });
        rows.push(Row {
            text: "Cancel".into(),
            selected: sel == 1,
        });
        draw(
            "Ready to install",
            &rows,
            "↑/↓ choose  ·  Enter confirm  ·  Esc back",
        );
        match key() {
            Some(Key::Up) => sel = 0,
            Some(Key::Down) => sel = 1,
            Some(Key::Enter) => return sel == 0,
            Some(Key::Esc) | None => return false,
            _ => {}
        }
    }
}

fn size_of(dev: &str) -> u64 {
    disk::devices()
        .into_iter()
        .find(|(d, _)| d == dev)
        .map(|(_, size)| size)
        .unwrap_or(0)
}

fn install(dev: &str, parts: &[Part], user: &str, pass: &str, tz: &str) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};

    let disk_sectors = size_of(dev) / gpt::SECTOR;
    let mut spans = Vec::new();
    let mut start = gpt::ALIGN;
    for p in parts {
        let len = p.mb * 2048; // 512-byte sectors per MiB
        spans.push((start, len));
        start += len;
    }

    let mut dst = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dev)
        .map_err(|e| format!("Cannot open {dev}: {e}"))?;
    gpt::write(&mut dst, disk_sectors, &spans)
        .map_err(|e| format!("Writing the partition table: {e}"))?;
    for (p, &(at, _)) in parts.iter().zip(&spans) {
        let mut src = std::fs::File::open(p.fs.template())
            .map_err(|e| format!("No {} image: {e}", p.fs.name()))?;
        dst.seek(SeekFrom::Start(at * gpt::SECTOR))
            .map_err(|e| format!("Seeking to the partition: {e}"))?;
        std::io::copy(&mut src, &mut dst).map_err(|e| format!("Writing {dev}: {e}"))?;
    }
    dst.sync_all().map_err(|e| format!("Syncing {dev}: {e}"))?;
    // Let the kernel publish the /dev/vdaN nodes for the table just written.
    unsafe extern "C" {
        fn ioctl(fd: i32, req: std::os::raw::c_ulong, ...) -> i32;
    }
    use std::os::fd::AsRawFd;
    unsafe { ioctl(dst.as_raw_fd(), 0x125f) };
    drop(dst);

    let devs: Vec<String> = (1..=parts.len()).map(|i| part_dev(dev, i)).collect();
    for d in &devs {
        for _ in 0..60 {
            if Path::new(d).exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    let root_idx = parts
        .iter()
        .position(|p| p.mount == "/")
        .ok_or("No / partition")?;
    disk::umount(disk::ROOT);
    if !disk::mount_as(
        &devs[root_idx],
        disk::ROOT,
        parts[root_idx].fs.name(),
        false,
    ) {
        return Err(format!(
            "The filesystem on {} did not mount",
            devs[root_idx]
        ));
    }
    grow(disk::ROOT, parts[root_idx].fs, parts[root_idx].mb)?;

    let root = Path::new(disk::ROOT);
    std::fs::copy("/init", root.join("init")).map_err(|e| format!("Copying init: {e}"))?;
    for dir in ["etc", "home", "dev", "proc", "sys", "tmp"] {
        std::fs::create_dir_all(root.join(dir))
            .map_err(|e| format!("Creating /{dir}: {e}"))?;
    }

    // Extra partitions: mount, grow, and leave mounted so /home lands on the
    // right filesystem.
    for (i, p) in parts.iter().enumerate() {
        if p.mount == "/" {
            continue;
        }
        let target = format!("{}{}", disk::ROOT, p.mount);
        std::fs::create_dir_all(&target)
            .map_err(|e| format!("Creating {}: {e}", p.mount))?;
        if !disk::mount_as(&devs[i], &target, p.fs.name(), false) {
            return Err(format!("The filesystem on {} did not mount", devs[i]));
        }
        grow(&target, p.fs, p.mb)?;
    }

    let passwd = format!("{user}:x:1000:1000:{user}:/home/{user}:/bin/sh\n");
    write(root.join("etc/passwd"), &passwd, 0o644)?;
    let shadow = format!(
        "{user}:{}{}:19000:0:99999:7:::\n",
        auth::PREFIX,
        auth::sha256_hex(pass)
    );
    write(root.join("etc/shadow"), &shadow, 0o600)?;
    write(root.join("etc/hostname"), "kitten\n", 0o644)?;
    write(root.join("etc/timezone"), &format!("{tz}\n"), 0o644)?;
    write(
        root.join("etc/os-release"),
        "NAME=\"kitten\"\nID=kitten\nVERSION=\"0.1\"\n",
        0o644,
    )?;
    std::fs::create_dir_all(root.join(format!("home/{user}")))
        .map_err(|e| format!("Creating the home directory: {e}"))?;

    let mut fstab = String::new();
    for (i, p) in parts.iter().enumerate() {
        fstab.push_str(&format!(
            "{} {} {} defaults 0 0\n",
            devs[i],
            p.mount,
            p.fs.name()
        ));
    }
    write(root.join("etc/fstab"), &fstab, 0o644)?;

    // The account files must be on disk before the power can go out.
    unsafe extern "C" {
        fn sync();
    }
    unsafe { sync() };
    Ok(())
}

/// /dev/vda -> /dev/vda1, /dev/nvme0n1 -> /dev/nvme0n1p1.
fn part_dev(dev: &str, n: usize) -> String {
    if dev.ends_with(|c: char| c.is_ascii_digit()) {
        format!("{dev}p{n}")
    } else {
        format!("{dev}{n}")
    }
}

/// Extends the mounted filesystem to the whole partition. The kernel does the
/// group/bitmap work, so neither resize2fs nor btrfs-progs is needed.
fn grow(dir: &str, fs: Fs, mb: u64) -> Result<(), String> {
    const EXT4_IOC_RESIZE_FS: std::os::raw::c_ulong = 0x4008_6610;
    // _IOW(0x94, 3, struct btrfs_ioctl_vol_args): the arg is a size string.
    const BTRFS_IOC_RESIZE: std::os::raw::c_ulong = 0x5000_9403;
    #[repr(C)]
    struct BtrfsVolArgs {
        fd: i64,
        name: [u8; 4088],
    }
    let bytes = mb * 1024 * 1024;
    let f = std::fs::File::open(dir).map_err(|e| format!("Opening {dir}: {e}"))?;
    unsafe extern "C" {
        fn ioctl(fd: i32, req: std::os::raw::c_ulong, ...) -> i32;
    }
    use std::os::fd::AsRawFd;
    // The shipped ext4 template is made with 4 KiB blocks (build.sh).
    let mut blocks = bytes / 4096;
    let mut vol = BtrfsVolArgs {
        fd: 0,
        name: [0; 4088],
    };
    let size = bytes.to_string();
    let n = size.len().min(vol.name.len() - 1);
    vol.name[..n].copy_from_slice(&size.as_bytes()[..n]);
    let rc = unsafe {
        match fs {
            Fs::Ext4 => ioctl(f.as_raw_fd(), EXT4_IOC_RESIZE_FS, &mut blocks),
            Fs::Btrfs => ioctl(f.as_raw_fd(), BTRFS_IOC_RESIZE, &mut vol),
        }
    };
    if rc != 0 {
        return Err(format!(
            "Growing the {} filesystem: {}",
            fs.name(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn write(path: impl AsRef<Path>, data: &str, mode: u32) -> Result<(), String> {
    let path = path.as_ref();
    std::fs::write(path, data).map_err(|e| format!("Writing {}: {e}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("chmod {}: {e}", path.display()))?;
    Ok(())
}

fn main() {
    line::init();

    let mut sel = 0;
    loop {
        let disks = disk::devices();
        let mut rows: Vec<Row> = disks
            .iter()
            .enumerate()
            .map(|(i, (dev, size))| Row {
                text: format!("{dev:<14} {}", disk::human_size(*size)),
                selected: i == sel,
            })
            .collect();
        if rows.is_empty() {
            rows.push(Row::plain("No disks found"));
        }
        rows.push(Row {
            text: "Shutdown".into(),
            selected: sel == disks.len(),
        });
        draw("Install kitten", &rows, "↑/↓ choose disk  ·  Enter  ·  Esc shutdown");

        match key() {
            Some(Key::Up) => sel = sel.saturating_sub(1),
            Some(Key::Down) => sel = (sel + 1).min(disks.len()),
            Some(Key::Esc) | None => power_off(),
            Some(Key::Enter) => {
                if sel == disks.len() || disks.is_empty() {
                    power_off();
                }
                let dev = disks[sel].0.clone();
                let Some(parts) = layout(&dev) else {
                    continue;
                };
                let Some(user) = ask("Create your account", "Username: ", false, "") else {
                    continue;
                };
                if user == "root" {
                    // root exists as a system account; pick a regular name.
                    ask("Create your account", "Username: ", false, "\"root\" is taken");
                    continue;
                }
                let Some(pass) = ask("Create your account", "Password: ", true, "") else {
                    continue;
                };
                let Some(again) = ask("Create your account", "Repeat password: ", true, "") else {
                    continue;
                };
                if pass != again {
                    ask("Create your account", "Repeat password: ", true, "Passwords do not match");
                    continue;
                }
                let Some(tz) = ask_timezone() else {
                    continue;
                };
                if !confirm(&dev, &parts, &user, tz) {
                    continue;
                }

                draw(
                    "Installing",
                    &[Row::plain(format!("Writing the base system to {dev}..."))],
                    "This takes a moment",
                );
                match install(&dev, &parts, &user, &pass, tz) {
                    Ok(()) => {
                        draw(
                            "Installed",
                            &[
                                Row::plain(format!(
                                    "kitten is installed on {dev} ({} partitions).",
                                    parts.len()
                                )),
                                Row::plain(format!("Log in as {user}.")),
                            ],
                            "Enter to continue",
                        );
                        while !matches!(key(), Some(Key::Enter) | None) {}
                    }
                    Err(e) => {
                        draw("Install failed", &[Row::plain(e)], "Enter to retry");
                        while !matches!(key(), Some(Key::Enter) | None) {}
                    }
                }
                break;
            }
            _ => {}
        }
    }
    init::log::clear();
}

/// Shutdown from the installer: sync the disks, then power off.
fn power_off() -> ! {
    unsafe extern "C" {
        fn sync();
        fn reboot(cmd: i32) -> i32;
    }
    const RB_POWER_OFF: i32 = 0x4321fedc;
    println!("Shutting down");
    unsafe {
        sync();
        reboot(RB_POWER_OFF);
    }
    loop {
        std::thread::park()
    }
}
