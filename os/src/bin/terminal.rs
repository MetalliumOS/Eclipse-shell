//! terminal: a full-screen command page. A text grid that follows the screen size, a line editor, and a few built-in commands over the program's own
//! file access (`ls`, `cat`, `cd`, `mkdir`, `rm`, `echo`, ...). Keyboard in QEMU; Back (Esc) closes it, Home keeps it running.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::ev;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::theme::{self, ACCENTS};
use metallium_gfx::{Canvas, Rect};
use metallium_programs::fs::Fs;
use metallium_programs::*;

const KEY_ENTER: u32 = 28;
const KEY_BACKSPACE: u32 = 14;
const SCROLLBACK: usize = 300;
const HELP: &str = "help  clear  echo TEXT  pwd  cd DIR  ls [DIR]  cat FILE  mkdir DIR  rm FILE  size";

struct Term {
    w: i32,
    h: i32,
    lines: Vec<(u32, String)>,
    input: String,
    cwd: String,
}

/// Turn `p` (absolute or relative to `cwd`) into a clean absolute path.
fn resolve(cwd: &str, p: &str) -> String {
    let full = if p.starts_with('/') { String::from(p) } else { format!("{cwd}/{p}") };
    let mut parts: Vec<&str> = Vec::new();
    for c in full.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    format!("/{}", parts.join("/"))
}

impl Term {
    fn say(&mut self, colour: u32, text: &str) {
        for l in text.split('\n') {
            self.lines.push((colour, l.to_string()));
        }
        let extra = self.lines.len().saturating_sub(SCROLLBACK);
        self.lines.drain(..extra);
    }

    fn scale(&self) -> i32 {
        Metrics::for_screen(self.w, self.h).text_scale.max(2)
    }

    fn run(&mut self, line: &str) {
        let prompt = format!("{} > {}", self.cwd, line);
        self.say(ACCENTS[0], &prompt);
        let mut it = line.split_whitespace();
        let Some(cmd) = it.next() else { return };
        let arg = it.next();
        let rest = line.trim_start()[cmd.len()..].trim();
        match cmd {
            "help" => self.say(theme::SUBTLE, HELP),
            "clear" => self.lines.clear(),
            "echo" => self.say(theme::FOREGROUND, rest),
            "pwd" => {
                let c = self.cwd.clone();
                self.say(theme::FOREGROUND, &c)
            }
            "size" => {
                let t = format!("{}x{} pixels, {} columns", self.w, self.h, self.cols());
                self.say(theme::FOREGROUND, &t)
            }
            "cd" => {
                let p = resolve(&self.cwd, arg.unwrap_or("/"));
                match Fs::open().and_then(|fs| fs.stat(&p).map_err(|e| e)) {
                    Ok((_, kind)) if kind != 2 => self.say(ERR, "not a directory"),
                    Ok(_) => self.cwd = p,
                    Err(_) => self.say(ERR, "no such directory"),
                }
            }
            "ls" => {
                let p = resolve(&self.cwd, arg.unwrap_or("."));
                let mut buf = [0u8; 3000];
                match Fs::open().and_then(|fs| fs.list(&p, &mut buf)) {
                    Ok(n) => {
                        let s = String::from_utf8_lossy(&buf[..n]).to_string();
                        self.say(theme::FOREGROUND, s.trim_end());
                    }
                    Err(e) => self.say(ERR, &format!("cannot list {p} (error {e})")),
                }
            }
            "cat" => match arg {
                None => self.say(ERR, "cat FILE"),
                Some(a) => {
                    let p = resolve(&self.cwd, a);
                    match metallium_programs::fs::read_to_string(&p) {
                        Ok(s) => self.say(theme::FOREGROUND, s.trim_end()),
                        Err(_) => self.say(ERR, &format!("cannot read {p}")),
                    }
                }
            },
            "mkdir" | "rm" => match arg {
                None => self.say(ERR, &format!("{cmd} NAME")),
                Some(a) => {
                    let p = resolve(&self.cwd, a);
                    let r = Fs::open().and_then(|fs| if cmd == "mkdir" { fs.mkdir(&p) } else { fs.unlink(&p) });
                    if let Err(e) = r {
                        self.say(ERR, &format!("{cmd} failed (error {e})"));
                    }
                }
            },
            _ => self.say(ERR, &format!("{cmd}: unknown command (try help)")),
        }
    }

    fn cols(&self) -> i32 {
        let m = Metrics::for_screen(self.w, self.h);
        (self.w - 2 * m.margin) / (6 * self.scale())
    }

    fn draw(&self, px: &mut [u32]) {
        let m = Metrics::for_screen(self.w, self.h);
        let s = self.scale();
        let (cw, ch) = (6 * s, 10 * s);
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        c.fill(c.bounds(), theme::BACKGROUND);
        c.text(m.margin, m.margin / 2, m.title_scale, theme::FOREGROUND, 255, "terminal");
        let top = m.top;
        let rows = ((self.h - top - m.margin) / ch).max(1) as usize;
        let cols = self.cols().max(1) as usize;
        // wrap the scrollback to the width, then show the newest rows above the input line
        let mut rows_text: Vec<(u32, String)> = Vec::new();
        for (col, l) in &self.lines {
            let chars: Vec<char> = l.chars().collect();
            if chars.is_empty() {
                rows_text.push((*col, String::new()));
            }
            for part in chars.chunks(cols) {
                rows_text.push((*col, part.iter().collect()));
            }
        }
        let prompt = format!("{} > {}_", self.cwd, self.input);
        let pc: Vec<char> = prompt.chars().collect();
        let pparts: Vec<String> = pc.chunks(cols).map(|p| p.iter().collect()).collect();
        for p in &pparts {
            rows_text.push((ACCENTS[3], p.clone()));
        }
        let start = rows_text.len().saturating_sub(rows);
        for (i, (col, t)) in rows_text[start..].iter().enumerate() {
            c.text(m.margin, top + i as i32 * ch, s, *col, 255, t);
        }
        let _ = (cw, Rect::new(0, 0, 0, 0));
    }
}

const ERR: u32 = 0xFF5555;

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[terminal] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else { return 2 };
    let _ = conn.set_title(&mut t, num, "Terminal");
    let mut term = Term { w: sw as i32, h: sh as i32, lines: Vec::new(), input: String::new(), cwd: String::from("/") };
    term.say(theme::SUBTLE, "eclipse terminal. type help for the commands; Esc closes this page.");
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            match e.kind {
                ev::CONFIGURE => {
                    term.w = e.a as i32;
                    term.h = e.b as i32;
                    redraw = true;
                }
                ev::KEY if e.b != 0 => {
                    let (code, ch) = (e.a as u32, e.d as u32);
                    if code == KEY_ENTER {
                        let line = core::mem::take(&mut term.input);
                        term.run(&line);
                    } else if code == KEY_BACKSPACE {
                        term.input.pop();
                    } else if let Some(c) = char::from_u32(ch).filter(|c| !c.is_control() && ch != 0) {
                        term.input.push(c);
                    }
                    redraw = true;
                }
                ev::CLOSE_REQUEST => {
                    conn.destroy(&mut t, num);
                    return 0;
                }
                _ => {}
            }
        }
        if redraw {
            if let Some(px) = conn.back_buffer(&mut t, num) {
                term.draw(px);
                let _ = conn.commit(&mut t, num, None, false);
                redraw = false;
            }
        }
        conn.wait(&mut t, 0);
    }
}

program!("terminal", main);
