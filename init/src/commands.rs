use crate::log::{State, log};

const RB_AUTOBOOT: i32 = 0x0123_4567;
const RB_POWER_OFF: i32 = 0x4321_fedc;
const ENOENT: i32 = 2;

unsafe extern "C" {
    fn reboot(cmd: i32) -> i32;
    fn sync();
    fn ioctl(fd: i32, req: std::os::raw::c_ulong, ...) -> i32;
    // link_name: main.rs already declares `mount` for the boot mounts.
    #[link_name = "mount"]
    fn mount_fs(
        src: *const std::os::raw::c_char,
        target: *const std::os::raw::c_char,
        fstype: *const std::os::raw::c_char,
        flags: std::os::raw::c_ulong,
        data: *const std::os::raw::c_char,
    ) -> i32;
    fn umount2(target: *const std::os::raw::c_char, flags: i32) -> i32;
}

// <linux/mount.h>
const MS_RDONLY: std::os::raw::c_ulong = 1;

// <linux/kd.h>: write a 16-entry RGB palette to a virtual terminal.
const PIO_CMAP: std::os::raw::c_ulong = 0x4B71;

// The kernel announces poweroff/restart at KERN_EMERG, which quiet cannot
// hide; console loglevel 0 does, and we are on the way out anyway.
const PRINTK: &str = "/proc/sys/kernel/printk";

// Previous directory for `cd -`. PID 1 is single threaded, Mutex keeps it safe.
static OLDPWD: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Command names, also used for Tab completion and ghost hints.
pub const COMMANDS: &[&str] = &[
    "cat", "cd", "clear", "date", "fetch", "la", "ls", "mkdir", "mount", "reboot",
    "shutdown", "theme", "umount",
];

/// Runs `cmd` and returns 0 or 1, shown in the next prompt.
pub fn run(cmd: &str) -> i32 {
    let (name, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
    match name {
        "" => 0,
        "clear" => {
            crate::log::clear();
            0
        }
        "cat" => cat(arg),
        "ls" => ls(arg),
        "la" => ls(&format!("-la {arg}")),
        "cd" => cd(arg),
        "mkdir" => mkdir(arg),
        "date" => date(),
        "fetch" => fetch(),
        "reboot" => power(RB_AUTOBOOT, "Rebooting"),
        "shutdown" => power(RB_POWER_OFF, "Shutting down"),
        "theme" => theme(arg),
        "mount" => mount_cmd(arg),
        "umount" => umount_cmd(arg),
        _ => {
            println!("Unknown command: {cmd}");
            127
        }
    }
}

/// One space of margin on all four sides: blank line, spaced lines, blank line.
pub const CAT: &[&str] = &[
    "",
    r" /\_/\",
    r"( o.o )",
    r" > ^ <",
    r#"(")(")_/"#,
    "",
];

/// Local time from CLOCK_REALTIME and the zone the installer stored.
fn date() -> i32 {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
    }
    const CLOCK_REALTIME: i32 = 0;
    let mut ts = Timespec { sec: 0, nsec: 0 };
    if unsafe { clock_gettime(CLOCK_REALTIME, &mut ts) } != 0 {
        println!("date: cannot read the clock");
        return 1;
    }
    let (zone, off) = local_zone();
    let t = ts.sec + off as i64 * 60;
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    const WDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    println!(
        "{} {} {:2} {:02}:{:02}:{:02} {} {}",
        WDAYS[(days + 4).rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        day,
        secs / 3600,
        secs % 3600 / 60,
        secs % 60,
        year,
        zone
    );
    0
}

fn local_zone() -> (&'static str, i32) {
    let Ok(text) = std::fs::read_to_string("/etc/timezone") else {
        return ("UTC", 0);
    };
    let name = text.trim();
    crate::TIMEZONES
        .iter()
        .find(|(zone, _)| *zone == name)
        .copied()
        .unwrap_or(("UTC", 0))
}

/// Days since 1970-01-01 -> (year, month, day), Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn fetch() -> i32 {
    let total = meminfo("MemTotal:");
    // Like free(1): exclude buffers/cache and the kernel's free-page reserve,
    // which MemAvailable subtracts and would count as used.
    let used = total
        - meminfo("MemFree:")
        - meminfo("Buffers:")
        - meminfo("Cached:");
    let info = [
        format!("\x1b[32m{}\x1b[0m\x1b[90m@\x1b[0m{}", crate::user(), crate::HOSTNAME),
        row("os", "Kitten Linux"),
        row("host", &dmi("product_name")),
        row("kernel", &file("/proc/sys/kernel/osrelease")),
        row("cpu", &cpu_model()),
        row("memory", &format!("[ {} / {} ]", size(used), size(total))),
        row("uptime", &format!("{:.0}s", uptime())),
    ];
    // Bottom-aligned: the cat's last line shares the last info row.
    let pad = info.len().saturating_sub(CAT.len());
    for (i, row) in info.iter().enumerate() {
        let art = i
            .checked_sub(pad)
            .and_then(|n| CAT.get(n))
            .copied()
            .unwrap_or("");
        // Even 1-space margin left and right; the widest line is 8 columns.
        let art = format!(" {art:<8} ");
        // Bright green eyes, red mouth, gray body.
        let art = art
            .replace('o', "\x1b[92mo\x1b[90m")
            .replace('^', "\x1b[1;31m^\x1b[90m");
        println!("\x1b[90m{art}\x1b[0m  {row}");
    }
    0
}

fn row(label: &str, value: &str) -> String {
    format!("\x1b[90m{label:<6}\x1b[0m  {}", paint(value))
}

/// Highlights numbers (and the units after them) plain yellow, punctuation
/// gray, rest default.
fn paint(s: &str) -> String {
    let mut out = String::new();
    let mut cur = 'd';
    // Units (MiB, GHz) follow the number they belong to.
    let mut unit = false;
    for c in s.chars() {
        let want = if c.is_ascii_digit() {
            unit = true;
            'n'
        } else if c.is_ascii_alphabetic() && unit {
            'u'
        } else if "[]/().".contains(c) {
            unit = false;
            'p'
        } else {
            unit = false;
            'd'
        };
        if want != cur {
            out.push_str(match want {
                'n' => "\x1b[33m",
                'u' => "\x1b[33m",
                'p' => "\x1b[90m",
                _ => "\x1b[0m",
            });
            cur = want;
        }
        out.push(c);
    }
    if cur != 'd' {
        out.push_str("\x1b[0m");
    }
    out
}

struct Theme {
    name: &'static str,
    bg: [u8; 3],
    colors: [[u8; 3]; 16],
}

const fn rgb(v: u32) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

const THEMES: &[Theme] = &[
    Theme {
        name: "catppuccin",
        bg: rgb(0x1e1e2e),
        colors: [
            rgb(0x1e1e2e), rgb(0xf38ba8), rgb(0xa6e3a1), rgb(0xf9e2af),
            rgb(0x89b4fa), rgb(0xf5c2e7), rgb(0x94e2d5), rgb(0xcdd6f4),
            rgb(0x585b70), rgb(0xf38ba8), rgb(0xa6e3a1), rgb(0xf9e2af),
            rgb(0x89b4fa), rgb(0xf5c2e7), rgb(0x94e2d5), rgb(0xffffff),
        ],
    },
    Theme {
        name: "gruvbox",
        bg: rgb(0x282828),
        colors: [
            rgb(0x282828), rgb(0xcc241d), rgb(0x98971a), rgb(0xd79921),
            rgb(0x458588), rgb(0xb16286), rgb(0x689d6a), rgb(0xa89984),
            rgb(0x928374), rgb(0xfb4934), rgb(0xb8bb26), rgb(0xfabd2f),
            rgb(0x83a598), rgb(0xd3869b), rgb(0x8ec07c), rgb(0xebdbb2),
        ],
    },
    Theme {
        name: "nord",
        bg: rgb(0x2e3440),
        colors: [
            rgb(0x2e3440), rgb(0xbf616a), rgb(0xa3be8c), rgb(0xebcb8b),
            rgb(0x81a1c1), rgb(0xb48ead), rgb(0x88c0d0), rgb(0xe5e9f0),
            rgb(0x4c566a), rgb(0xbf616a), rgb(0xa3be8c), rgb(0xebcb8b),
            rgb(0x81a1c1), rgb(0xb48ead), rgb(0x8fbcbb), rgb(0xeceff4),
        ],
    },
    Theme {
        name: "tokyo-night",
        bg: rgb(0x1a1b26),
        colors: [
            rgb(0x1a1b26), rgb(0xf7768e), rgb(0x9ece6a), rgb(0xe0af68),
            rgb(0x7aa2f7), rgb(0xbb9af7), rgb(0x7dcfff), rgb(0xa9b1d6),
            rgb(0x414868), rgb(0xf7768e), rgb(0x9ece6a), rgb(0xe0af68),
            rgb(0x7aa2f7), rgb(0xbb9af7), rgb(0x7dcfff), rgb(0xc0caf5),
        ],
    },
];

/// `theme [-b] <name>`: recolor the console. Background stays black unless
/// `-b` is given, then the theme's own background is used.
/// Fixed argument vocabulary for commands that have one.
pub fn completions(cmd: &str) -> Vec<String> {
    match cmd {
        "theme" => std::iter::once("-b".to_string())
            .chain(THEMES.iter().map(|t| t.name.to_string()))
            .collect(),
        _ => Vec::new(),
    }
}

fn theme(arg: &str) -> i32 {
    let (bg, name) = if arg == "-b" {
        (true, "")
    } else if let Some(rest) = arg.strip_prefix("-b ") {
        (true, rest.trim())
    } else {
        (false, arg.trim())
    };
    if name.is_empty() {
        let names: Vec<&str> = THEMES.iter().map(|t| t.name).collect();
        println!("themes: {}", names.join(" "));
        println!("usage: theme [-b] <name>   (-b sets the background too)");
        return 0;
    }
    let Some(t) = THEMES.iter().find(|t| t.name == name) else {
        println!("Unknown theme: {name}");
        return 1;
    };
    let mut map = t.colors;
    map[0] = if bg { t.bg } else { [0, 0, 0] };
    let Ok(f) = std::fs::File::open("/dev/tty0") else {
        println!("Theme failed: /dev/tty0 unavailable");
        return 1;
    };
    use std::os::fd::AsRawFd;
    if unsafe { ioctl(f.as_raw_fd(), PIO_CMAP, map.as_ptr().cast::<u8>()) } != 0 {
        println!(
            "Theme failed: console rejected the palette ({})",
            std::io::Error::last_os_error()
        );
        return 1;
    }
    // Repaint the screen so a new background is visible.
    crate::log::clear();
    println!("Theme set: {name}");
    0
}

fn file(path: &str) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn dmi(field: &str) -> String {
    let v = file(&format!("/sys/class/dmi/id/{field}"));
    if v.is_empty() { "unknown".to_string() } else { v }
}

fn cpu_model() -> String {
    file("/proc/cpuinfo")
        .lines()
        .find_map(|l| l.split_once(": ").filter(|(k, _)| k.trim() == "model name"))
        .map(|(_, v)| v.to_string())
        .unwrap_or_default()
}

fn meminfo(key: &str) -> f64 {
    let kb: f64 = file("/proc/meminfo")
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    kb
}

/// KiB to a short binary size, e.g. 10240 -> "10MiB", 6069228 -> "5.8GiB".
fn size(kib: f64) -> String {
    bytes((kib * 1024.0) as u64)
}

/// Raw byte count to a short binary size, e.g. 10240 -> "10KiB".
fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    match u {
        0 => format!("{n}B"),
        _ if v >= 10.0 => format!("{v:.0}{}", UNITS[u]),
        _ => format!("{v:.1}{}", UNITS[u]),
    }
}

fn uptime() -> f64 {
    file("/proc/uptime")
        .split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0)
}

fn ls(arg: &str) -> i32 {
    let mut all = false;
    let mut long = false;
    let mut path = ".";
    for f in arg.split_whitespace() {
        if f.starts_with('-') {
            all |= f.contains('a');
            long |= f.contains('l');
        } else {
            path = f;
        }
    }

    let Ok(dir) = std::fs::read_dir(path) else {
        // Not a directory: `ls file` prints that one entry.
        if std::path::Path::new(path).exists() {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string());
            if long {
                println!("{}", long_line(path, &name));
            } else {
                println!("{}", style(path, &name));
            }
            return 0;
        }
        println!("The directory '{path}' does not exist");
        return 1;
    };

    let mut entries: Vec<(String, String)> = dir
        .filter_map(|e| e.ok())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let full = std::path::Path::new(path).join(&name);
            (full.to_string_lossy().into_owned(), name)
        })
        .filter(|(_, n)| all || !n.starts_with('.'))
        .collect();
    entries.sort_by(|a, b| a.1.cmp(&b.1));

    if long {
        for (full, name) in &entries {
            println!("{}", long_line(full, name));
        }
        return 0;
    }
    let out: Vec<String> = entries.iter().map(|(full, n)| style(full, n)).collect();
    println!("{}", out.join("  "));
    0
}

fn long_line(full: &str, name: &str) -> String {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    let Ok(meta) = std::fs::symlink_metadata(full) else {
        return name.to_string();
    };
    let ft = meta.file_type();
    let mode = meta.permissions().mode();
    let (kind_color, _) = type_color(&ft, mode & 0o111 != 0);
    let kind = if ft.is_dir() {
        'd'
    } else if ft.is_symlink() {
        'l'
    } else if ft.is_fifo() {
        'p'
    } else if ft.is_socket() {
        's'
    } else if ft.is_char_device() {
        'c'
    } else if ft.is_block_device() {
        'b'
    } else {
        '-'
    };
    // lsd's default theme: read green, write yellow, exec red, no-access gray.
    let mode = meta.permissions().mode();
    let mut perms = format!("\x1b[{kind_color}m{kind}\x1b[0m");
    for shift in [6, 3, 0] {
        for (bit, ch, color) in [(0o4, 'r', "32"), (0o2, 'w', "33"), (0o1, 'x', "31")] {
            let (c, color) = if mode & (bit << shift) != 0 {
                (ch, color)
            } else {
                ('-', "90")
            };
            perms.push_str(&format!("\x1b[{color}m{c}\x1b[0m"));
        }
    }
    let n = meta.len();
    format!(
        "{perms} \x1b[{}m{:>8}\x1b[0m  {}",
        size_color(n),
        bytes(n),
        style(full, name)
    )
}

/// lsd's size buckets, mapped to the 16 console colours.
fn size_color(n: u64) -> &'static str {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if n >= GB {
        "1;33"
    } else if n >= MB {
        "33"
    } else {
        "93"
    }
}

/// Colours by type, like lsd's default theme (no icons: fbcon has no nerd font).
fn style(full: &str, name: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let Ok(meta) = std::fs::symlink_metadata(full) else {
        return name.to_string();
    };
    let exec = meta.permissions().mode() & 0o111 != 0;
    let (color, suffix) = type_color(&meta.file_type(), exec);
    if color == "0" {
        return format!("{name}{suffix}");
    }
    format!("\x1b[{color}m{name}{suffix}\x1b[0m")
}

/// (colour, suffix) for a file type; regular files with the exec bit are green.
fn type_color(ft: &std::fs::FileType, exec: bool) -> (&'static str, &'static str) {
    use std::os::unix::fs::FileTypeExt;

    if ft.is_dir() {
        ("1;34", "/")
    } else if ft.is_symlink() {
        ("1;36", "@")
    } else if ft.is_fifo() {
        ("33", "|")
    } else if ft.is_socket() {
        ("1;35", "=")
    } else if ft.is_char_device() || ft.is_block_device() {
        ("1;33", "")
    } else if exec {
        ("1;32", "")
    } else {
        ("0", "")
    }
}

fn cat(arg: &str) -> i32 {
    let paths: Vec<&str> = arg.split_whitespace().collect();
    if paths.is_empty() {
        println!("cat: missing operand");
        return 1;
    }
    let mut status = 0;
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(text) => print!("{text}"),
            Err(e) => {
                println!("cat: {path}: {}", error_text(&e));
                status = 1;
            }
        }
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    status
}

fn mkdir(arg: &str) -> i32 {
    let paths: Vec<&str> = arg.split_whitespace().collect();
    if paths.is_empty() {
        println!("mkdir: missing operand");
        return 1;
    }
    let mut status = 0;
    for path in paths {
        if let Err(e) = std::fs::create_dir(path) {
            println!("mkdir: {path}: {}", error_text(&e));
            status = 1;
        }
    }
    status
}

fn cd(arg: &str) -> i32 {
    let target = match arg {
        "" => "/".to_string(),
        "-" => match OLDPWD.lock().unwrap().clone() {
            Some(p) => p,
            None => {
                println!("No previous directory to return to.");
                return 1;
            }
        },
        _ => expand_dots(arg),
    };

    let prev = std::env::current_dir().ok();
    if let Err(e) = std::env::set_current_dir(&target) {
        if e.raw_os_error() == Some(ENOENT) {
            println!("The directory '{arg}' does not exist");
        } else {
            println!("{}", error_text(&e));
        }
        return 1;
    }
    if let Some(prev) = prev {
        *OLDPWD.lock().unwrap() = Some(prev.display().to_string());
    }

    if arg == "-" {
        println!("{}", std::env::current_dir().unwrap_or_default().display());
    }
    0
}

/// `...` -> `../..`, `....` -> `../../..` as in fish.
fn expand_dots(path: &str) -> String {
    if path.len() >= 3 && path.bytes().all(|b| b == b'.') {
        vec![".."; path.len() - 1].join("/")
    } else {
        path.to_string()
    }
}

fn mount_cmd(arg: &str) -> i32 {
    let mut parts = arg.split_whitespace();
    let (Some(dev), Some(dir)) = (parts.next(), parts.next()) else {
        println!("usage: mount <device> <directory>");
        return 1;
    };
    if !std::path::Path::new(dev).exists() {
        println!("The device '{dev}' does not exist");
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(dir) {
        println!("{}", error_text(&e));
        return 1;
    }

    let cdev = std::ffi::CString::new(dev).unwrap();
    let cdir = std::ffi::CString::new(dir).unwrap();
    // Read-only: nothing here writes to disks yet, and ro cannot corrupt.
    for fstype in ["ext4", "btrfs", "vfat"] {
        let fs = std::ffi::CString::new(fstype).unwrap();
        let rc = unsafe {
            mount_fs(
                cdev.as_ptr(),
                cdir.as_ptr(),
                fs.as_ptr(),
                MS_RDONLY,
                std::ptr::null(),
            )
        };
        if rc == 0 {
            return 0;
        }
    }
    println!(
        "Could not mount '{dev}': {}",
        error_text(&std::io::Error::last_os_error())
    );
    1
}

fn umount_cmd(arg: &str) -> i32 {
    if arg.is_empty() {
        println!("usage: umount <directory>");
        return 1;
    }
    let dir = std::ffi::CString::new(arg).unwrap();
    if unsafe { umount2(dir.as_ptr(), 0) } != 0 {
        println!("Could not unmount '{arg}': {}", error_text(&std::io::Error::last_os_error()));
        return 1;
    }
    0
}

fn error_text(e: &std::io::Error) -> String {
    unsafe extern "C" {
        fn strerror(n: i32) -> *const std::os::raw::c_char;
    }
    match e.raw_os_error() {
        Some(n) => unsafe { std::ffi::CStr::from_ptr(strerror(n)) }
            .to_string_lossy()
            .into_owned(),
        None => e.to_string(),
    }
}

fn power(cmd: i32, msg: &str) -> i32 {
    log(State::Ok, format_args!("{msg}"));
    let saved = std::fs::read_to_string(PRINTK).unwrap_or_default();
    let _ = std::fs::write(PRINTK, "0");
    // The installed root is mounted rw; sync like shutdown(8) or the last
    // writes (passwd, shadow, files) stay in the journal/page cache.
    unsafe { sync() };

    if unsafe { reboot(cmd) } == 0 {
        return 0;
    }

    let _ = std::fs::write(PRINTK, saved);
    println!("{}", error_text(&std::io::Error::last_os_error()));
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn civil_dates() {
        assert_eq!(super::civil_from_days(0), (1970, 1, 1));
        assert_eq!(super::civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(super::civil_from_days(20_088), (2024, 12, 31));
        assert_eq!(super::civil_from_days(20_792), (2026, 12, 5));
    }
}
