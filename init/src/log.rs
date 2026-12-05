use std::fmt::Arguments;
use std::io::Write;

#[allow(dead_code)] // WARN/FAILED are used once there are steps to report.
pub enum State {
    Ok,
    Warn,
    Failed,
}

// Boot-status lines in the systemd style. Only the status word is colored.
pub fn log(state: State, msg: Arguments) {
    let (color, label) = match state {
        State::Ok => (32, "OK"),
        State::Warn => (33, "WARN"),
        State::Failed => (31, "FAILED"),
    };
    println!("[\x1b[1;{color}m{label:^6}\x1b[0m] {msg}");
}

/// Clears the screen and homes the cursor.
pub fn clear() {
    print!("\x1b[2J\x1b[3J\x1b[H");
    let _ = std::io::stdout().flush();
}

// Fish-style: every component but the last is cut to one char, /dev/snd -> /d/snd.
fn short_cwd() -> String {
    let dir = std::env::current_dir().unwrap_or_default();
    let mut parts: Vec<&str> = dir
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => n.to_str(),
            _ => None,
        })
        .collect();
    let Some(last) = parts.pop() else {
        return "/".to_string();
    };
    let mut out = String::new();
    for p in parts {
        out.push('/');
        out.extend(p.chars().take(1));
    }
    out.push('/');
    out.push_str(last);
    out
}

/// Prompt: "ownlinux /dev> ", plus " [1]" before it after a failure.
/// Returns what it printed so the completion menu can redraw the line.
pub fn prompt(status: i32, host: &str) -> String {
    let cwd = short_cwd();
    let mut s = format!(
        "\x1b[32m{}\x1b[0m@{host} \x1b[32m{cwd}\x1b[0m",
        crate::user()
    );
    if status != 0 {
        s.push_str(&format!(" [\x1b[1;31m{status}\x1b[0m]"));
    }
    s.push_str("> ");
    print!("{s}");
    let _ = std::io::stdout().flush();
    s
}
