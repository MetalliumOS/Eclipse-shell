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
use eclipse_proto::{ev, want};
use eclipse_ui::fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::scroll::Tail;
use eclipse_ui::theme::{self, Look};
use eclipse_ui::widgets::{Outcome, TextField};
use metallium_gfx::Canvas;
use metallium_programs::fs::Fs;
use metallium_programs::*;

#[path = "../logo.rs"]
mod logo;
#[allow(dead_code)]
#[path = "../sysinfo.rs"]
mod sysinfo;

const KEY_PAGE_UP: u32 = 104;
const KEY_PAGE_DOWN: u32 = 109;
/// A press that moved less than this (pixels) is a tap, not the start of a scroll.
const SLOP: i32 = 12;
const SCROLLBACK: usize = 300;
const HELP: &str =
    "help  fetch  clear  echo TEXT  pwd  cd DIR  ls [DIR]  cat FILE  mkdir DIR  rm FILE  size";

struct Term {
    w: i32,
    h: i32,
    /// Colour, text, and for the rows beside the `fetch` logo, which slice of it (1 is the top; 0: none).
    lines: Vec<(u32, String, u8)>,
    input: TextField,
    cwd: String,
    /// The scrollback view: it follows the newest line until the user scrolls back.
    tail: Tail,
    /// Where the pointer went down, whether that became a scroll, and the last point (y, ms) and speed for the fling.
    press: Option<(i32, i32)>,
    scrolling: bool,
    last: (i32, u32),
    speed: i32,
    /// The whole screen (the page is the part above the navigation bar).
    screen: (i32, i32),
    /// The user's accent colour, theme and device name (SETTING events).
    look: Look,
    device: String,
}

/// Turn `p` (absolute or relative to `cwd`) into a clean absolute path.
fn resolve(cwd: &str, p: &str) -> String {
    let full = if p.starts_with('/') {
        String::from(p)
    } else {
        format!("{cwd}/{p}")
    };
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
            self.lines.push((colour, l.to_string(), 0));
        }
        let extra = self.lines.len().saturating_sub(SCROLLBACK);
        self.lines.drain(..extra);
    }

    /// The terminal's size in percent of its face (it follows the user's text size).
    fn scale(&self) -> i32 {
        fonts::mono_scale(&Metrics::for_screen(self.w, self.h), self.look.text_size)
    }

    fn run(&mut self, line: &str) {
        let prompt = format!("{} > {}", self.cwd, line);
        let accent = self.accent();
        self.say(accent, &prompt);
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
            "fetch" => self.fetch(),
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
                    let r = Fs::open().and_then(|fs| {
                        if cmd == "mkdir" {
                            fs.mkdir(&p)
                        } else {
                            fs.unlink(&p)
                        }
                    });
                    if let Err(e) = r {
                        self.say(ERR, &format!("{cmd} failed (error {e})"));
                    }
                }
            },
            _ => self.say(ERR, &format!("{cmd}: unknown command (try help)")),
        }
    }

    /// The machine summary beside the chip logo, as the OS console's `fetch` prints it.
    fn fetch(&mut self) {
        let mut rows = alloc::vec![("NAME", self.device.clone())];
        rows.extend(sysinfo::rows(self.screen));
        rows.truncate(8);
        for (i, (k, v)) in rows.iter().enumerate() {
            self.lines
                .push((self.accent(), format!("{k:<8}{v}"), i as u8 + 1));
        }
    }

    fn accent(&self) -> u32 {
        self.look.accent()
    }

    /// A line's colour in the current theme: lines are kept in the dark theme's colours (or the accent, or red), and the plain ones follow the theme.
    fn shade(&self, colour: u32) -> u32 {
        let pal = self.look.pal();
        match colour {
            theme::FOREGROUND => pal.foreground,
            theme::SUBTLE => pal.subtle,
            c => c,
        }
    }

    fn cols(&self) -> i32 {
        let m = Metrics::for_screen(self.w, self.h);
        (self.w - 2 * m.margin) / fonts::mono_cell(self.scale()).0
    }

    /// The text area: the size of the text (percent), the cell size, the columns, and the top and height of the view.
    fn grid(
        &self,
    ) -> (
        i32,
        i32,
        i32,
        usize,
        i32,
        i32,
    ) {
        let m = Metrics::for_screen(self.w, self.h);
        let scale = self.scale();
        let (cw, line) = fonts::mono_cell(scale);
        let ch = line + 3;
        let cols = self.cols().max(1) as usize;
        (
            scale,
            cw,
            ch,
            cols,
            m.top,
            (self.h - m.top - m.margin / 2).max(ch),
        )
    }

    fn prompt(&self) -> String {
        format!("{} > ", self.cwd)
    }

    /// Every row of the scrollback wrapped to the width, then the prompt's rows; and the index of the first prompt row.
    fn rows(&self) -> (Vec<(u32, String, u8)>, usize) {
        let (_, cw, ch, cols, _, _) = self.grid();
        let indent = 8 * ch + cw;
        let mut rows: Vec<(u32, String, u8)> = Vec::new();
        for (col, l, slice) in &self.lines {
            let chars: Vec<char> = l.chars().collect();
            if chars.is_empty() {
                rows.push((*col, String::new(), 0));
            }
            let width = if *slice > 0 {
                cols.saturating_sub((indent / cw) as usize + 1).max(1)
            } else {
                cols
            };
            for part in chars.chunks(width) {
                rows.push((*col, part.iter().collect(), *slice));
            }
        }
        let first_prompt = rows.len();
        let line: Vec<char> = format!("{}{}", self.prompt(), self.input.text())
            .chars()
            .collect();
        if line.is_empty() {
            rows.push((self.accent(), String::new(), 0));
        }
        for part in line.chunks(cols) {
            rows.push((self.accent(), part.iter().collect(), 0));
        }
        (rows, first_prompt)
    }

    /// Fit the scrolling to what there is now (call after the text, the size or the prompt changed).
    fn sync(&mut self) {
        let (_, _, ch, _, _, view) = self.grid();
        let n = self.rows().0.len() as i32;
        self.tail.resize(n * ch, view);
    }

    /// A tap at (x, y): the cursor goes where it landed on the prompt's rows, if it did.
    fn tap(&mut self, x: i32, y: i32) {
        let (_, cw, ch, cols, top, _) = self.grid();
        let m = Metrics::for_screen(self.w, self.h);
        let (_, first_prompt) = self.rows();
        let row = (y - top - self.tail.offset()).div_euclid(ch);
        if row < first_prompt as i32 {
            return;
        }
        let col = ((x - m.margin + cw / 2).div_euclid(cw)).clamp(0, cols as i32);
        let at =
            (row - first_prompt as i32) * cols as i32 + col - self.prompt().chars().count() as i32;
        self.input.set_cursor(at.max(0) as usize);
    }

    fn draw(&self, px: &mut [u32]) {
        let m = Metrics::for_screen(self.w, self.h);
        let (scale, cw, ch, cols, top, view) = self.grid();
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        c.fill(c.bounds(), self.look.pal().background);
        let (rows, first_prompt) = self.rows();
        let side = 8 * ch;
        let indent = side + cw;
        // the view: rows scroll inside it
        c.set_clip(metallium_gfx::Rect::new(0, top, self.w, view));
        let mut art: Option<Vec<u32>> = None;
        for (i, (col, t, slice)) in rows.iter().enumerate() {
            let y = top + self.tail.offset() + i as i32 * ch;
            if y + ch < top || y > top + view {
                continue;
            }
            if *slice == 0 {
                fonts::mono_label(&mut c, m.margin, y, scale, self.shade(*col), t);
                continue;
            }
            // the logo beside `fetch`, drawn at the size of its eight rows (nearest neighbour), a row's slice at a time
            let art = art.get_or_insert_with(|| {
                let mut src = alloc::vec![0u32; logo::SIZE * logo::SIZE];
                logo::draw(&mut src, logo::SIZE, 0, 0, 0x404040, 0xC0C0C0, 0xFFFFFF);
                let n = side as usize;
                (0..n * n)
                    .map(|k| src[(k / n * logo::SIZE / n) * logo::SIZE + (k % n * logo::SIZE / n)])
                    .collect()
            });
            let from = (*slice as i32 - 1) * ch;
            c.blit(
                &art[(from * side) as usize..((from + ch) * side) as usize],
                side,
                ch,
                side,
                m.margin,
                y,
            );
            fonts::mono_label(&mut c, m.margin + indent, y, scale, self.shade(*col), t);
        }
        // the cursor, in the prompt's rows
        let at = self.prompt().chars().count() + self.input.cursor();
        let (row, col) = (first_prompt as i32 + (at / cols) as i32, (at % cols) as i32);
        let y = top + self.tail.offset() + row * ch;
        c.fill(
            metallium_gfx::Rect::new(m.margin + col * cw, y + 1, 2, ch - 2),
            self.accent(),
        );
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
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Terminal");
    let mut term = Term {
        w: sw as i32,
        h: sh as i32,
        lines: Vec::new(),
        input: TextField::new(200),
        cwd: String::from("/"),
        tail: Tail::new(),
        press: None,
        scrolling: false,
        last: (0, 0),
        speed: 0,
        screen: (sw as i32, sh as i32),
        look: Look::default(),
        device: String::from("metallium"),
    };
    term.say(
        theme::SUBTLE,
        "eclipse terminal. type help for the commands; Esc closes this page. Drag to scroll back.",
    );
    term.sync();
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            let now = sysinfo::now_ms();
            match e.kind {
                ev::CONFIGURE => {
                    term.w = e.a as i32;
                    term.h = e.b as i32;
                    term.sync();
                    redraw = true;
                }
                ev::KEY if e.b != 0 => {
                    let (code, ch) = (e.a as u32, e.d as u32);
                    let (_, _, ch_px, _, _, view) = term.grid();
                    match code {
                        // PageUp / PageDown: a page of scrollback
                        KEY_PAGE_UP => term.tail.jump(view - ch_px),
                        KEY_PAGE_DOWN => term.tail.jump(-(view - ch_px)),
                        _ => {
                            match term.input.key(code, ch) {
                                Outcome::Submit => {
                                    let line = String::from(term.input.text());
                                    term.input.set_text("");
                                    term.run(&line);
                                }
                                Outcome::Changed | Outcome::Ignored => {}
                            }
                            term.tail.to_end(); // typing shows the prompt again
                        }
                    }
                    term.sync();
                    redraw = true;
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    term.press = Some((e.c as i32, e.d as i32));
                    term.scrolling = false;
                    term.last = (e.d as i32, now);
                    term.speed = 0;
                }
                ev::POINTER_MOTION => {
                    if let Some((px, py)) = term.press {
                        let (x, y) = (e.a as i32, e.b as i32);
                        if !term.scrolling && ((y - py).abs() > SLOP || (x - px).abs() > SLOP) {
                            term.scrolling = true;
                        }
                        if term.scrolling {
                            let dt = now.saturating_sub(term.last.1).max(1) as i32;
                            term.speed = (y - term.last.0) * 1000 / dt;
                            term.tail.drag(y - term.last.0, now);
                            term.last = (y, now);
                            redraw = true;
                        }
                    }
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 0 => {
                    if let Some((x, y)) = term.press.take() {
                        if term.scrolling {
                            term.tail.release(term.speed, now);
                        } else {
                            // a tap: the on-screen keyboard, and the cursor where the tap landed
                            let _ = conn.want(&mut t, num, want::TEXT_INPUT);
                            term.tap(x, y);
                        }
                        redraw = true;
                    }
                }
                // the wheel: three rows a click (positive clicks show earlier lines)
                ev::POINTER_WHEEL => {
                    let (_, _, ch_px, _, _, _) = term.grid();
                    term.tail.jump(e.a as i32 * 3 * ch_px);
                    redraw = true;
                }
                ev::SETTING => {
                    if e.a == eclipse_proto::setting::NAME {
                        let (b, n) = eclipse_proto::setting::name_bytes([e.b, e.c, e.d]);
                        term.device = String::from_utf8_lossy(&b[..n]).into_owned();
                        redraw = true;
                    } else {
                        if term.look.apply(e.a, e.b) {
                            term.sync(); // (the text size changes the rows' height and how many fit)
                            redraw = true;
                        }
                    }
                }
                ev::CLOSE_REQUEST => {
                    conn.destroy(&mut t, num);
                    return 0;
                }
                _ => {}
            }
        }
        let moving = term.tail.tick(sysinfo::now_ms());
        if redraw || moving {
            if let Some(px) = conn.back_buffer(&mut t, num) {
                term.draw(px);
                let _ = conn.commit(&mut t, num, None, false);
                redraw = false;
            }
        }
        conn.wait(&mut t, if term.tail.scroll.moving() { 16 } else { 0 });
    }
}

program!("terminal", main);
