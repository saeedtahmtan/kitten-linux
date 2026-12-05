use std::io::Write;
use std::path::Path;

use init::{auth, commands, disk, line, log};
use init::log::{State, log};
use init::HOSTNAME;

// With rdinit= the kernel skips prepare_namespace(), so devtmpfs is never
// mounted and /dev/console does not exist. The kernel then leaves fds 0-2
// closed, which makes the first println! panic. Mount it and adopt the console.
fn setup_console() {
    use std::os::raw::{c_char, c_int, c_ulong};
    unsafe extern "C" {
        fn mount(
            src: *const c_char,
            target: *const c_char,
            fstype: *const c_char,
            flags: c_ulong,
            data: *const c_char,
        ) -> c_int;
        fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
        fn close(fd: c_int) -> c_int;
    }
    const O_RDWR: c_int = 2;

    let _ = std::fs::create_dir("/dev");
    let _ = std::fs::create_dir("/proc");
    let _ = std::fs::create_dir("/sys");
    unsafe {
        mount(
            c"devtmpfs".as_ptr(),
            c"/dev".as_ptr(),
            c"devtmpfs".as_ptr(),
            0,
            std::ptr::null(),
        );
        mount(
            c"proc".as_ptr(),
            c"/proc".as_ptr(),
            c"proc".as_ptr(),
            0,
            std::ptr::null(),
        );
        // DMI product name for `fetch`'s host row.
        mount(
            c"sysfs".as_ptr(),
            c"/sys".as_ptr(),
            c"sysfs".as_ptr(),
            0,
            std::ptr::null(),
        );
        let fd = open(c"/dev/console".as_ptr(), O_RDWR);
        if fd >= 0 {
            dup2(fd, 0);
            dup2(fd, 1);
            dup2(fd, 2);
            if fd > 2 {
                close(fd);
            }
        }
    }
}

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

fn boot_seconds() -> f64 {
    unsafe extern "C" {
        fn clock_gettime(clk_id: i32, tp: *mut Timespec) -> i32;
    }
    const CLOCK_BOOTTIME: i32 = 7;

    let mut ts = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { clock_gettime(CLOCK_BOOTTIME, &mut ts) } != 0 {
        return 0.0;
    }
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

fn set_hostname(name: &str) {
    unsafe extern "C" {
        fn sethostname(name: *const std::os::raw::c_char, len: usize) -> std::os::raw::c_int;
    }
    unsafe { sethostname(name.as_ptr().cast(), name.len()) };
}

/// Asks for the account and its password. Wrong credentials just re-prompt,
/// like login(1).
fn login() {
    loop {
        print!("{HOSTNAME} login: ");
        let _ = std::io::stdout().flush();
        let Some(user) = line::read_line(true, false, "") else {
            loop {
                std::thread::park()
            }
        };
        let user = user.trim().to_string();
        if !auth::user_ok(&user) {
            println!("Login incorrect");
            continue;
        }
        if auth::password_needed(&user) {
            print!("Password: ");
            let _ = std::io::stdout().flush();
            let Some(pass) = line::read_line(false, false, "") else {
                loop {
                    std::thread::park()
                }
            };
            if !auth::password_ok(&user, &pass) {
                println!("Login incorrect");
                continue;
            }
        }
        init::set_user(&user);
        return;
    }
}

/// Hands PID 1 over to the installed system: pivot_root, drop the initramfs,
/// then exec the /init on the disk. Without a disk init, chroot still works.
fn switch_root() -> ! {
    use std::os::unix::process::CommandExt;
    use std::os::raw::{c_char, c_int};

    unsafe extern "C" {
        fn pivot_root(new_root: *const c_char, put_old: *const c_char) -> c_int;
        fn chroot(path: *const c_char) -> c_int;
        fn umount2(target: *const c_char, flags: c_int) -> c_int;
    }
    const MNT_DETACH: c_int = 2;

    // The blank filesystem images are only for the installer, which has
    // finished. Unlinking them frees ~190 MB now; MNT_DETACH below would
    // leave the old root (and those pages) to the superblock shrinker.
    for f in ["/blank.ext4", "/blank.btrfs", "/installer"] {
        let _ = std::fs::remove_file(f);
    }
    // Those pages land on the per-CPU free lists, which /proc/meminfo counts
    // as used until the vmstat worker drains them (up to a minute). Drain them
    // now so the memory this boot freed is what `fetch` reports.
    for _ in 0..32 {
        let _ = std::fs::read("/proc/sys/vm/stat_refresh");
    }

    let new = c"/mnt";
    let old = c"/mnt/.old";
    let _ = std::fs::create_dir_all(old.to_str().unwrap());
    let moved = unsafe { pivot_root(new.as_ptr(), old.as_ptr()) } == 0;
    if !moved {
        // pivot_root can fail on odd firmware setups; chroot still boots.
        unsafe { chroot(new.as_ptr()) };
    }
    let _ = std::env::set_current_dir("/");
    if moved {
        // Frees the initramfs (it holds the 512 MB base image).
        unsafe { umount2(c"/.old".as_ptr(), MNT_DETACH) };
    }

    let err = std::process::Command::new("/init").exec();
    println!("Cannot start the installed system: {err}");
    loop {
        std::thread::park()
    }
}

fn main() {
    setup_console();
    set_hostname(HOSTNAME);
    line::init();

    // The initramfs has no /etc: either there is an installer to run, or this
    // is the installed system itself.
    if !Path::new("/etc/shadow").exists() {
        loop {
            if disk::mount_installed() {
                break;
            }
            log(State::Warn, format_args!("No installed system"));
            // shortcut: cancelling the installer reopens it, there is no live
            // shell to fall back to before an account exists.
            let _ = std::process::Command::new("/installer").status();
        }
        switch_root();
    }

    // The installer lists extra partitions here; the live initramfs has none.
    disk::mount_fstab();

    log(
        State::Ok,
        format_args!("Kitten woken in {:.2} seconds", boot_seconds()),
    );

    login();

    let mut status = 0;

    loop {
        let prompt = log::prompt(status, HOSTNAME);
        match line::read_line(true, true, &prompt) {
            None => std::thread::park(),
            Some(line) => status = commands::run(line.trim()),
        }
    }
}
