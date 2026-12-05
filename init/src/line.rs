// Minimal line editor: raw mode so Tab completes, the rest of a matching
// command shows as gray ghost text, and unknown commands show in red.

use std::io::{Read, Write};

use crate::commands::COMMANDS;

#[repr(C)]
#[derive(Clone, Copy)]
struct Termios {
    c_iflag: u32,
    c_oflag: u32,
    c_cflag: u32,
    c_lflag: u32,
    c_line: u8,
    c_cc: [u8; 32],
    c_ispeed: u32,
    c_ospeed: u32,
}

unsafe extern "C" {
    fn tcgetattr(fd: i32, t: *mut Termios) -> i32;
    fn tcsetattr(fd: i32, act: i32, t: *const Termios) -> i32;
}

const ICANON: u32 = 0o000002;
const ECHO: u32 = 0o000010;
const ICRNL: u32 = 0o000400;
const TCSANOW: i32 = 0;
const VTIME: usize = 5;
const VMIN: usize = 6;

/// Puts the console in raw mode: no echo, no line buffering, no CR->NL.
fn empty() -> Termios {
    Termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c_ispeed: 0,
        c_ospeed: 0,
    }
}

pub fn init() {
    let mut t = empty();
    unsafe {
        if tcgetattr(0, &mut t) != 0 {
            return;
        }
        t.c_lflag &= !(ICANON | ECHO);
        t.c_iflag &= !ICRNL;
        t.c_cc[VTIME] = 0;
        t.c_cc[VMIN] = 1;
        tcsetattr(0, TCSANOW, &t);
    }
}

/// Console size in (rows, columns). ioctl answers on tty0; a serial console
/// has no size, so park the cursor past the bottom-right (terminals clamp it)
/// and read the CPR answer, then fall back to 80x24.
pub fn terminal_size() -> (usize, usize) {
    static SIZE: std::sync::OnceLock<(usize, usize)> = std::sync::OnceLock::new();
    *SIZE.get_or_init(probe_size)
}

/// Probes once per process: the CPR answer read must not run on every redraw,
/// or it would swallow keys typed in the meantime.
fn probe_size() -> (usize, usize) {
    #[repr(C)]
    struct Winsize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }
    unsafe extern "C" {
        fn ioctl(fd: i32, req: std::os::raw::c_ulong, ...) -> i32;
    }
    let mut ws = Winsize {
        rows: 0,
        cols: 0,
        x: 0,
        y: 0,
    };
    if unsafe { ioctl(0, 0x5413, &mut ws) } == 0 && ws.rows > 0 && ws.cols > 0 {
        return (ws.rows as usize, ws.cols as usize);
    }

    let mut saved = empty();
    let have = unsafe { tcgetattr(0, &mut saved) } == 0;
    if have {
        let mut probe = saved;
        probe.c_cc[VMIN] = 0;
        probe.c_cc[VTIME] = 2;
        unsafe { tcsetattr(0, TCSANOW, &probe) };
    }
    print!("\x1b[999;999H\x1b[6n");
    let _ = std::io::stdout().flush();
    let mut reply = String::new();
    let mut b = [0u8; 1];
    while reply.len() < 32 && matches!(std::io::stdin().read(&mut b), Ok(1)) {
        reply.push(b[0] as char);
        if b[0] == b'R' {
            break;
        }
    }
    if have {
        unsafe { tcsetattr(0, TCSANOW, &saved) };
    }
    match parse_cpr(&reply) {
        Some((rows, cols)) if rows >= 5 && cols >= 20 => (rows, cols),
        _ => (24, 80),
    }
}

fn parse_cpr(s: &str) -> Option<(usize, usize)> {
    let rest = &s[s.find("\x1b[")? + 2..];
    let mut it = rest.split([';', 'R']);
    let rows: usize = it.next()?.parse().ok()?;
    let cols: usize = it.next()?.parse().ok()?;
    (rows > 0 && cols > 0).then_some((rows, cols))
}

pub fn getch() -> Option<u8> {
    let mut b = [0u8; 1];
    std::io::stdin().read_exact(&mut b).ok().map(|_| b[0])
}

/// Like getch but gives up after ~100 ms: for the byte after ESC, so a lone
/// Esc does not wait for the next keypress.
pub fn getch_timeout() -> Option<u8> {
    let mut saved = empty();
    if unsafe { tcgetattr(0, &mut saved) } != 0 {
        return getch();
    }
    let mut probe = saved;
    probe.c_cc[VMIN] = 0;
    probe.c_cc[VTIME] = 1;
    unsafe { tcsetattr(0, TCSANOW, &probe) };
    let mut b = [0u8; 1];
    let got = matches!(std::io::stdin().read(&mut b), Ok(1));
    unsafe { tcsetattr(0, TCSANOW, &saved) };
    got.then_some(b[0])
}

/// Reads one line. None means EOF, so PID 1 should park. `echo = false` is for
/// passwords (input never drawn); `hints` adds Tab completion, ghost text,
/// red/gray styling and the Tab menu. `prompt` is reprinted when the menu needs
/// the line back.
pub fn read_line(echo: bool, hints: bool, prompt: &str) -> Option<String> {
    let mut buf = String::new();
    // Columns the typed text currently occupies right of the prompt.
    let mut drawn = 0;
    // Tab menu: (text to insert, text to show), selection index.
    let mut menu: Vec<(String, String)> = Vec::new();
    let mut sel = 0;

    if hints {
        redraw(&buf, drawn);
        let _ = std::io::stdout().flush();
    }

    loop {
        let b = getch()?;

        // While the menu is open: Tab/arrows move, Enter picks, anything else
        // closes it and is handled as normal input.
        if !menu.is_empty() {
            match b {
                b'\t' => {
                    sel = (sel + 1) % menu.len();
                    draw_menu(&menu, sel, prompt, &buf);
                    continue;
                }
                0x1b => {
                    if getch() == Some(b'[') {
                        match getch() {
                            Some(b'A') => sel = (sel + menu.len() - 1) % menu.len(),
                            Some(b'B') => sel = (sel + 1) % menu.len(),
                            _ => {}
                        }
                        draw_menu(&menu, sel, prompt, &buf);
                    } else {
                        clear_menu(prompt, &buf);
                        menu.clear();
                        drawn = buf.len();
                    }
                    continue;
                }
                b'\r' | b'\n' => {
                    buf = menu[sel].0.clone();
                    clear_menu(prompt, &buf);
                    menu.clear();
                    drawn = buf.len();
                    continue;
                }
                _ => {
                    clear_menu(prompt, &buf);
                    menu.clear();
                    drawn = buf.len();
                }
            }
        }

        match b {
            b'\r' | b'\n' => {
                if hints {
                    print!("\x1b[K");
                }
                print!("\n");
                return Some(buf);
            }
            // Backspace and Ctrl-H.
            0x7f | 0x08 => {
                if buf.pop().is_some() && echo && !hints {
                    print!("\x08 \x08");
                }
            }
            b'\t' if hints => {
                let (insert, list) = complete(&buf);
                if let Some(done) = insert {
                    buf = done;
                }
                if !list.is_empty() {
                    // shortcut: first 10 candidates only, no scrolling pager.
                    menu = list.into_iter().take(10).collect();
                    sel = 0;
                    draw_menu(&menu, sel, prompt, &buf);
                    drawn = buf.len();
                    continue;
                }
            }
            // Arrow/function keys: swallow ESC [ x; a lone Esc is ignored.
            0x1b => {
                if getch_timeout() == Some(b'[') {
                    getch_timeout();
                }
            }
            0x20..=0x7e => {
                buf.push(b as char);
                if echo && !hints {
                    print!("{}", b as char);
                }
            }
            _ => {}
        }
        if hints {
            redraw(&buf, drawn);
            drawn = buf.len();
        }
        let _ = std::io::stdout().flush();
    }
}

/// Reprints prompt + styled input + gray ghost, cursor after the typed text.
fn repaint(prompt: &str, buf: &str) {
    let (ghost, ghost_len) = ghost_for(buf);
    print!("\r{prompt}{}{ghost}", styled(buf));
    if ghost_len > 0 {
        print!("\x1b[{ghost_len}D");
    }
}

/// Moves one line below the input and lists the candidates on a single row,
/// `sel` in yellow, then comes back up and repaints the input line.
fn draw_menu(items: &[(String, String)], sel: usize, prompt: &str, buf: &str) {
    print!("\x1b[K\n\x1b[K");
    for (i, (_, name)) in items.iter().enumerate() {
        if i > 0 {
            print!("  ");
        }
        if i == sel {
            print!("\x1b[1;33m{name}\x1b[0m");
        } else {
            print!("{name}");
        }
    }
    print!("\x1b[A");
    repaint(prompt, buf);
    // The menu path skips the loop's flush; newline buffering would otherwise
    // hold the candidates back until the next key.
    let _ = std::io::stdout().flush();
}

/// Erases everything below the input line and repaints it.
fn clear_menu(prompt: &str, buf: &str) {
    print!("\x1b[K\n\x1b[J\x1b[A");
    repaint(prompt, buf);
    let _ = std::io::stdout().flush();
}

/// Erases the typed text back to the prompt, then rewrites it with styling and
/// the gray ghost, leaving the cursor after the typed text.
fn redraw(buf: &str, drawn: usize) {
    let (ghost, ghost_len) = ghost_for(buf);
    if drawn > 0 {
        print!("\x1b[{drawn}D");
    }
    print!("\x1b[K{}{ghost}", styled(buf));
    if ghost_len > 0 {
        print!("\x1b[{ghost_len}D");
    }
}

/// A known command (or prefix) is drawn normally, `--flags` gray, other
/// arguments blue (underlined when the path exists). An unknown first word
/// makes the whole line bold red.
fn styled(buf: &str) -> String {
    let head = buf.split_whitespace().next().unwrap_or("");
    if !head.is_empty() && !COMMANDS.iter().any(|c| c.starts_with(head)) {
        return format!("\x1b[1;31m{buf}\x1b[0m");
    }
    let mut out = String::new();
    let mut word = String::new();
    let mut index = 0;
    for ch in buf.chars() {
        if ch == ' ' {
            out.push_str(&styled_word(&mut word, index));
            out.push(' ');
            index += 1;
        } else {
            word.push(ch);
        }
    }
    out.push_str(&styled_word(&mut word, index));
    out
}

fn styled_word(word: &mut String, index: usize) -> String {
    let w = std::mem::take(word);
    if w.is_empty() {
        return w;
    }
    if index == 0 {
        return w;
    }
    if w.len() > 1 && w.starts_with('-') {
        return format!("\x1b[90m{w}\x1b[0m");
    }
    if std::path::Path::new(&w).exists() {
        return format!("\x1b[4;34m{w}\x1b[0m");
    }
    format!("\x1b[33m{w}\x1b[0m")
}

/// The rest of the first matching command in gray, plus its visible width.
fn ghost_for(buf: &str) -> (String, usize) {
    if buf.is_empty() {
        return (String::new(), 0);
    }
    match COMMANDS
        .iter()
        .find(|c| c.starts_with(buf) && c.len() > buf.len())
    {
        Some(cmd) => {
            let rest = &cmd[buf.len()..];
            (format!("\x1b[90m{rest}\x1b[0m"), rest.len())
        }
        None => (String::new(), 0),
    }
}

/// Tab: returns the text to insert (common prefix, or the single match) and,
/// when several candidates remain, the menu as (insert, display) pairs.
fn complete(buf: &str) -> (Option<String>, Vec<(String, String)>) {
    let Some((head, word)) = buf.rsplit_once(' ') else {
        return complete_command(buf);
    };
    let head = format!("{head} ");
    complete_named(&head, word).unwrap_or_else(|| complete_path(&head, word))
}

/// Commands with a fixed vocabulary (`theme`): complete its flags/names for
/// as long as only flags have been typed. None means "not this kind of arg".
fn complete_named(
    head: &str,
    word: &str,
) -> Option<(Option<String>, Vec<(String, String)>)> {
    let mut tokens = head.split_whitespace();
    let cmd = tokens.next()?;
    let cands = crate::commands::completions(cmd);
    if cands.is_empty() {
        return None;
    }
    // A value is already there, so there is nothing more to offer (and no
    // path fallback for this command).
    if tokens.any(|t| !t.starts_with('-')) {
        return Some((None, Vec::new()));
    }
    let matches: Vec<&str> = cands
        .iter()
        .map(|s| s.as_str())
        .filter(|c| c.starts_with(word))
        .collect();
    if matches.is_empty() {
        return Some((None, Vec::new()));
    }
    if matches.len() == 1 {
        // A finished argument, so add the space for the next one.
        return Some((Some(format!("{head}{} ", matches[0])), Vec::new()));
    }
    let prefix = matches
        .iter()
        .fold(matches[0], |p, c| common_prefix(p, c));
    let insert = (prefix.len() > word.len()).then(|| format!("{head}{prefix}"));
    let list = matches
        .iter()
        .map(|s| (format!("{head}{s} "), s.to_string()))
        .collect();
    Some((insert, list))
}

fn complete_command(buf: &str) -> (Option<String>, Vec<(String, String)>) {
    let matches: Vec<&str> = COMMANDS
        .iter()
        .copied()
        .filter(|c| c.starts_with(buf))
        .collect();
    if matches.is_empty() {
        return (None, Vec::new());
    }
    let prefix = matches
        .iter()
        .fold(matches[0], |p, c| common_prefix(p, c));
    let insert = (prefix.len() > buf.len()).then(|| prefix.to_string());
    let list = if matches.len() > 1 {
        matches
            .iter()
            .map(|s| (s.to_string(), s.to_string()))
            .collect()
    } else {
        Vec::new()
    };
    (insert, list)
}

/// Tab-completes the last word as a path: `cd d<Tab>` -> `cd dev/`.
fn complete_path(head: &str, word: &str) -> (Option<String>, Vec<(String, String)>) {
    let (dir, prefix) = match word.rfind('/') {
        Some(i) => (&word[..=i], &word[i + 1..]),
        None => ("", word),
    };
    let mut names: Vec<String> = match std::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        Ok(dir) => dir
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(prefix) && (prefix.starts_with('.') || !n.starts_with('.')))
            .collect(),
        Err(_) => return (None, Vec::new()),
    };
    names.sort();
    if names.is_empty() {
        return (None, Vec::new());
    }
    let list: Vec<(String, String)> = names
        .iter()
        .map(|n| {
            let slash = std::path::Path::new(&format!("{dir}{n}")).is_dir();
            let display = if slash { format!("{n}/") } else { n.clone() };
            (format!("{head}{dir}{display}"), display)
        })
        .collect();
    if names.len() == 1 {
        let done = list[0].0.clone();
        let more = done.len() > head.len() + word.len();
        return (more.then_some(done), Vec::new());
    }
    let prefix = names
        .iter()
        .fold(names[0].clone(), |p, n| common_prefix(&p, n).to_string());
    let mut done = format!("{dir}{prefix}");
    if done.len() > word.len() {
        done.insert_str(0, head);
        (Some(done), list)
    } else {
        (None, list)
    }
}

fn common_prefix<'a>(a: &'a str, b: &'a str) -> &'a str {
    let n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    &a[..n]
}
