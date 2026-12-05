// Small centered-terminal toolkit for the installer screens: keys, rows,
// screen drawing and the single-line prompt. No policy lives here.

use std::io::Write;

use crate::commands::CAT;
use crate::line;

pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Backspace,
    Char(u8),
    Other,
}

pub fn key() -> Option<Key> {
    match line::getch()? {
        0x1b => {
            if line::getch_timeout() != Some(b'[') {
                return Some(Key::Esc);
            }
            Some(match line::getch_timeout()? {
                b'A' => Key::Up,
                b'B' => Key::Down,
                b'C' => Key::Right,
                b'D' => Key::Left,
                _ => Key::Other,
            })
        }
        b'\r' | b'\n' => Some(Key::Enter),
        0x7f | 0x08 => Some(Key::Backspace),
        b => Some(Key::Char(b)),
    }
}

pub struct Row {
    pub text: String,
    pub selected: bool,
}

impl Row {
    pub fn plain(text: impl Into<String>) -> Row {
        Row {
            text: text.into(),
            selected: false,
        }
    }
    pub fn selected(text: impl Into<String>) -> Row {
        Row {
            text: text.into(),
            selected: true,
        }
    }
}

fn put(line: &str) {
    print!("{line}");
    let _ = std::io::stdout().flush();
}

/// Length of `s` once ANSI escape sequences are ignored.
fn visible_len(s: &str) -> usize {
    let mut n = 0;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            n += 1;
            continue;
        }
        if it.peek() == Some(&'[') {
            it.next();
        }
        while let Some(&c) = it.peek() {
            it.next();
            if c.is_ascii_alphabetic() {
                break;
            }
        }
    }
    n
}

/// Width of the row block on every screen: the longest row used anywhere (the
/// erase warning plus its marker) rounded up a little, so the selection bar
/// and the left edge do not jump between menus.
const ROW_WIDTH: usize = 42;

/// Same cat as fetch: gray body, bright green eyes, red mouth.
fn cat_header(lines: &mut Vec<(usize, String, bool)>) {
    let width = CAT.iter().map(|l| l.len()).max().unwrap_or(0);
    for l in CAT {
        let painted = format!("{l:<width$}")
            .replace('o', "\x1b[92mo\x1b[90m")
            .replace('^', "\x1b[1;31m^\x1b[90m");
        lines.push((width, format!("\x1b[90m{painted}\x1b[0m"), false));
    }
}

/// One screen: logo, title, rows and key hints, centered on the terminal.
/// Rows share one width so their columns line up; no borders.
pub fn draw(title: &str, rows: &[Row], footer: &str) {
    let (screen_rows, cols) = line::terminal_size();
    // (visible width, painted text, is a selectable row)
    let mut lines: Vec<(usize, String, bool)> = Vec::new();
    cat_header(&mut lines);
    lines.push((0, String::new(), false));
    lines.push((visible_len(title), format!("\x1b[1m{title}\x1b[0m"), false));
    lines.push((0, String::new(), false));
    let first = lines.len();
    for r in rows {
        let text = format!("{}{}", if r.selected { "> " } else { "  " }, r.text);
        lines.push((visible_len(&text), text, r.selected));
    }
    let last = lines.len();
    lines.push((0, String::new(), false));
    lines.push((visible_len(footer), format!("\x1b[90m{footer}\x1b[0m"), false));

    let block = lines[first..last]
        .iter()
        .map(|(w, _, _)| *w)
        .max()
        .unwrap_or(0)
        .max(ROW_WIDTH);
    let top = screen_rows.saturating_sub(lines.len()) / 2;
    let mut out = String::new();
    for _ in 0..top {
        out.push('\n');
    }
    for (i, (width, text, selected)) in lines.into_iter().enumerate() {
        let in_block = (first..last).contains(&i);
        // Every row is padded to the same width, so the selected bar and the
        // columns line up no matter how long each value is.
        let painted = if in_block {
            format!("{text}{}", " ".repeat(block - width))
        } else {
            text
        };
        let painted = if selected {
            format!("\x1b[100m{painted}\x1b[0m")
        } else {
            painted
        };
        let field = if in_block { block } else { width };
        out.push_str(&" ".repeat(cols.saturating_sub(field) / 2));
        out.push_str(&painted);
        out.push('\n');
    }
    put(&format!("\x1b[2J\x1b[3J\x1b[H{out}"));
}

/// Single-line text prompt. Returns None on Esc or end of input.
pub fn ask(title: &str, label: &str, secret: bool, note: &str) -> Option<String> {
    let mut buf = String::new();
    loop {
        let shown = if secret {
            "*".repeat(buf.chars().count())
        } else {
            buf.clone()
        };
        let mut rows = vec![Row::plain(format!("{label}{shown}_"))];
        if !note.is_empty() {
            rows.push(Row::plain(format!("\x1b[31m{note}\x1b[0m")));
        }
        draw(title, &rows, "Enter continue  ·  Esc back");
        match key()? {
            Key::Enter if !buf.is_empty() => return Some(buf),
            Key::Backspace => {
                buf.pop();
            }
            Key::Char(c) if (0x20..=0x7e).contains(&c) => buf.push(c as char),
            Key::Esc => return None,
            _ => {}
        }
    }
}
