// Shared by PID 1 and the installer so both see the same disks and users.

pub mod auth;
pub mod commands;
pub mod disk;
pub mod gpt;
pub mod line;
pub mod log;
pub mod ui;

pub const HOSTNAME: &str = "kitten";

/// Time zones offered by the installer, as (name, minutes east of UTC).
/// shortcut: fixed offsets, no tzdata in the image yet, so no DST.
pub const TIMEZONES: &[(&str, i32)] = &[
    ("UTC", 0),
    ("Asia/Tehran", 210),
    ("Asia/Kolkata", 330),
    ("Asia/Tokyo", 540),
    ("Europe/London", 0),
    ("Europe/Berlin", 60),
    ("America/New_York", -300),
    ("America/Los_Angeles", -480),
];

// The account that logged in; the prompt and fetch show it. Before login the
// value is root, which is also the only account without an installed system.
static USER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn user() -> &'static str {
    USER.get().map(String::as_str).unwrap_or("root")
}

pub fn set_user(name: &str) {
    let _ = USER.set(name.to_string());
}
