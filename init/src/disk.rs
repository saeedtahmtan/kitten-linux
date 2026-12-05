// Block devices and mounting, shared by PID 1, the shell and the installer.
// No libblkid: try ext4 then vfat, like the mount command.

use std::os::raw::{c_char, c_int, c_ulong};
use std::path::Path;

unsafe extern "C" {
    #[link_name = "mount"]
    fn sys_mount(src: *const c_char, target: *const c_char, fstype: *const c_char, flags: c_ulong, data: *const c_char) -> c_int;
    #[link_name = "umount"]
    fn sys_umount(target: *const c_char) -> c_int;
}

const MS_RDONLY: c_ulong = 1;

/// Where the installed system is mounted before chrooting into it.
pub const ROOT: &str = "/mnt";

/// Real disks from /sys/block: name, size in bytes. Loop, ram, sr, zram and
/// device-mapper entries are skipped.
pub fn devices() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/block") else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["loop", "ram", "sr", "zram", "dm-", "fd"]
            .iter()
            .any(|p| name.starts_with(p))
        {
            continue;
        }
        let sectors = std::fs::read_to_string(e.path().join("size"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        out.push((format!("/dev/{name}"), sectors * 512));
    }
    out.sort();
    out
}

/// Partitions of all disks, e.g. /dev/vda1 or /dev/nvme0n1p1.
pub fn partitions() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(disks) = std::fs::read_dir("/sys/block") else {
        return out;
    };
    for disk in disks.flatten() {
        let Ok(children) = std::fs::read_dir(disk.path()) else {
            continue;
        };
        for child in children.flatten() {
            if child.path().join("partition").exists() {
                out.push(format!(
                    "/dev/{}",
                    child.file_name().to_string_lossy()
                ));
            }
        }
    }
    out.sort();
    out
}

/// Human size for the disk list: 256M, 8.0G.
pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1}G", b as f64 / (1u64 << 30) as f64),
        b => format!("{}M", b >> 20),
    }
}

/// Mounts `dev` as a known filesystem type.
pub fn mount_as(dev: &str, dir: &str, fstype: &str, read_only: bool) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let Ok(cdev) = std::ffi::CString::new(dev) else {
        return false;
    };
    let Ok(cdir) = std::ffi::CString::new(dir) else {
        return false;
    };
    let Ok(cfs) = std::ffi::CString::new(fstype) else {
        return false;
    };
    let flags = if read_only { MS_RDONLY } else { 0 };
    let rc = unsafe { sys_mount(cdev.as_ptr(), cdir.as_ptr(), cfs.as_ptr(), flags, std::ptr::null()) };
    rc == 0
}

/// Mounts `dev` by trying the filesystems the installer can create.
pub fn mount(dev: &str, dir: &str, read_only: bool) -> bool {
    mount_as(dev, dir, "ext4", read_only) || mount_as(dev, dir, "btrfs", read_only)
}

/// Mounts every entry in /etc/fstab except `/`. Runs in the installed system,
/// where the extra partitions created by the installer are listed.
pub fn mount_fstab() {
    let Ok(text) = std::fs::read_to_string("/etc/fstab") else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (Some(dev), Some(dir), Some(fstype)) = (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        if *dir == "/" {
            continue;
        }
        mount_as(dev, dir, fstype, fields.get(3) == Some(&"ro"));
    }
}

pub fn umount(dir: &str) {
    if let Ok(cdir) = std::ffi::CString::new(dir) {
        unsafe { sys_umount(cdir.as_ptr()) };
    }
}

/// True when `dir` holds a complete install: init plus the account file.
fn installed(dir: &str) -> bool {
    let dir = Path::new(dir);
    dir.join("init").exists() && dir.join("etc/shadow").exists()
}

/// Mounts the first disk that carries an installed system at /mnt.
pub fn mount_installed() -> bool {
    if installed(ROOT) {
        return true;
    }
    let mut candidates: Vec<String> = partitions();
    candidates.extend(devices().into_iter().map(|(dev, _)| dev));
    for dev in candidates {
        if mount(&dev, ROOT, false) {
            if installed(ROOT) {
                return true;
            }
            umount(ROOT);
        }
    }
    false
}
