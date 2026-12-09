//! files: a touch-first file browser. Tap a folder to open it, tap the top row to go up, tap a file to read it (text; a page of it). Drag to scroll.
//! It browses the program's own directory (`permission = files`, no `allfiles`): that is all any account may give a program, and it is enough to see what
//! the other programs and the terminal left here. Back (Esc) goes up a folder, closes the viewer, and closes the page at the top.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::ev;
use eclipse_ui::fonts::Fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::Look;
use metallium_gfx::{Canvas, Rect};
use metallium_programs::fs::Fs;
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../sysinfo.rs"]
mod sysinfo;

/// A press that moved less than this (pixels) is a tap, not the start of a scroll.
const SLOP: i32 = 12;
/// How much of a file the viewer reads.
const PREVIEW: usize = 4096;
const ERR: u32 = 0xFF5555;

struct Entry {
    name: String,
    dir: bool,
    size: u64,
}

enum View {
    List,
    /// A file being read: its path and its text lines (already wrapped), or why it cannot be shown.
    File(String, Result<Vec<String>, &'static str>, bool),
}

struct Page {
    w: i32,
    h: i32,
    cwd: String,
    entries: Vec<Entry>,
    /// Set when the directory could not be listed.
    error: Option<i64>,
    view: View,
    scroll: Scroller,
    press: Option<(i32, i32)>,
    scrolling: bool,
    last: (i32, u32),
    speed: i32,
    /// The user's accent, theme and text size (SETTING events).
    look: Look,
}

fn join(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(dir: &str) -> String {
    match dir.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(i) => dir[..i].to_string(),
    }
}

fn human(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1024 * 1024 {
        format!("{}.{} KiB", n / 1024, n % 1024 * 10 / 1024)
    } else {
        format!("{}.{} MiB", n / (1024 * 1024), n % (1024 * 1024) * 10 / (1024 * 1024))
    }
}

impl Page {
    fn load(&mut self) {
        self.entries.clear();
        self.error = None;
        let mut buf = alloc::vec![0u8; 16 * 1024];
        match Fs::open().and_then(|fs| fs.list(&self.cwd, &mut buf).map(|n| (fs, n))) {
            Ok((fs, n)) => {
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                for name in text.split('\n').filter(|s| !s.is_empty()) {
                    let name = name.trim_end_matches('/');
                    let (size, kind) = fs.stat(&join(&self.cwd, name)).unwrap_or((0, 1));
                    self.entries.push(Entry { name: name.to_string(), dir: kind == 2, size });
                }
                // folders first, then by name
                self.entries.sort_by(|a, b| b.dir.cmp(&a.dir).then(a.name.cmp(&b.name)));
            }
            Err(e) => self.error = Some(e as i64),
        }
        self.view = View::List;
        self.fit();
        self.scroll.set_content(self.content(), self.h);
        self.scroll.pos = 0;
        self.scroll.jump(0);
    }

    /// Whether the top row ("up") exists.
    fn has_up(&self) -> bool {
        self.cwd != "/"
    }

    fn row_h(&self, f: &Fonts) -> i32 {
        (f.body.line_height() + f.small.line_height() + 22).max(64)
    }

    /// The height of the title block above the rows.
    fn head(&self, m: &Metrics, f: &Fonts) -> i32 {
        // the Metro header, as everywhere in the system: "FILES", then the folder or file in large type (its own case: names are case-sensitive), then its path
        let (title, _) = self.title_sub();
        m.margin + f.small.line_height() + 6 + eclipse_ui::metro::title_face(&title, self.w - 2 * m.margin).line_height() + f.small.line_height() + 14
    }

    fn content(&self) -> i32 {
        let m = Metrics::for_screen(self.w, self.h);
        let f = self.look.fonts(&m);
        match &self.view {
            View::List => {
                let rows = self.entries.len() as i32 + self.has_up() as i32;
                self.head(&m, &f) + rows * self.row_h(&f) + m.margin
            }
            View::File(_, Ok(lines), _) => {
                self.head(&m, &f) + lines.len() as i32 * (f.mono.line_height() + 3) + m.margin
            }
            View::File(..) => self.h,
        }
    }

    fn fit(&mut self) {
        let c = self.content();
        self.scroll.set_content(c, self.h);
    }

    fn open_file(&mut self, path: &str) {
        let m = Metrics::for_screen(self.w, self.h);
        let f = self.look.fonts(&m);
        let max_w = self.w - 2 * m.margin;
        let shown = match metallium_programs::fs::read(path) {
            Err(_) => Err("This file could not be read."),
            Ok(bytes) => {
                let cut = bytes.len() > PREVIEW;
                let bytes = &bytes[..bytes.len().min(PREVIEW)];
                match core::str::from_utf8(bytes).or_else(|e| core::str::from_utf8(&bytes[..e.valid_up_to()])) {
                    Ok(s) if !s.is_empty() && !s.chars().any(|c| c == '\0') => {
                        let mut lines = Vec::new();
                        for raw in s.split('\n') {
                            let mut rest = raw.trim_end_matches('\r').replace('\t', "    ");
                            loop {
                                let n = f.mono.fit(&rest, max_w).max(1);
                                if n >= rest.chars().count() {
                                    lines.push(rest);
                                    break;
                                }
                                let at = rest.char_indices().nth(n).map(|(i, _)| i).unwrap_or(rest.len());
                                lines.push(rest[..at].to_string());
                                rest = rest[at..].to_string();
                            }
                        }
                        Ok((lines, cut))
                    }
                    _ => Err("Not text: there is nothing to show."),
                }
            }
        };
        self.view = match shown {
            Ok((lines, cut)) => View::File(path.to_string(), Ok(lines), cut),
            Err(why) => View::File(path.to_string(), Err(why), false),
        };
        self.fit();
        self.scroll.pos = 0;
        self.scroll.jump(0);
    }

    /// Back: up a folder, or out of the viewer. False when there is nothing left to go back to (the page closes).
    fn back(&mut self) -> bool {
        match self.view {
            View::File(..) => {
                self.view = View::List;
                self.fit();
                true
            }
            View::List if self.has_up() => {
                self.cwd = parent(&self.cwd);
                self.load();
                true
            }
            View::List => false,
        }
    }

    fn tap(&mut self, x: i32, y: i32) {
        let _ = x;
        if !matches!(self.view, View::List) {
            self.back();
            return;
        }
        let m = Metrics::for_screen(self.w, self.h);
        let f = self.look.fonts(&m);
        let rel = y - self.scroll.pixel() - self.head(&m, &f);
        if rel < 0 {
            return;
        }
        let mut i = rel / self.row_h(&f);
        if self.has_up() {
            if i == 0 {
                self.back();
                return;
            }
            i -= 1;
        }
        let Some(e) = self.entries.get(i as usize) else { return };
        let path = join(&self.cwd, &e.name);
        if e.dir {
            self.cwd = path;
            self.load();
        } else {
            self.open_file(&path);
        }
    }

    /// The page's title (the folder or file shown) and the line under it (its path).
    fn title_sub(&self) -> (String, String) {
        match &self.view {
            View::List => (
                String::from(if self.cwd == "/" { "Files" } else { self.cwd.rsplit('/').next().unwrap_or("Files") }),
                self.cwd.clone(),
            ),
            View::File(p, _, _) => (String::from(p.rsplit('/').next().unwrap_or("File")), p.clone()),
        }
    }

    fn draw(&self, px: &mut [u32]) {
        let m = Metrics::for_screen(self.w, self.h);
        let f = self.look.fonts(&m);
        let accent = self.look.accent();
        let pal = self.look.pal();
        let oy = self.scroll.pixel();
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        c.fill(c.bounds(), pal.background);
        let head = self.head(&m, &f);
        let (title, sub) = self.title_sub();
        c.label(m.margin, m.margin + oy, f.small, pal.foreground, 255, "FILES");
        let face = eclipse_ui::metro::title_face(&title, self.w - 2 * m.margin);
        let ty = m.margin + f.small.line_height() + 6 + oy;
        let tn = face.fit(&title, self.w - 2 * m.margin);
        c.label(m.margin - 2, ty, face, pal.foreground, 255, &title.chars().take(tn).collect::<String>());
        let sub_y = ty + face.line_height() + 4;
        let n = f.small.fit(&sub, self.w - 2 * m.margin);
        let shown: String = sub.chars().take(n).collect();
        c.label(m.margin, sub_y, f.small, pal.subtle, 255, &shown);
        match &self.view {
            View::List => {
                let rh = self.row_h(&f);
                let mut y = head + oy;
                let row = |c: &mut Canvas, y: i32, glyph: u32, name: &str, detail: &str| {
                    if y + rh < 0 || y > self.h {
                        return;
                    }
                    c.fill(Rect::new(m.margin, y + 8, 6, rh - 16), glyph);
                    let x = m.margin + 22;
                    let n = f.body.fit(name, self.w - x - m.margin);
                    let name: String = name.chars().take(n).collect();
                    c.label(x, y + 9, f.body, pal.foreground, 255, &name);
                    c.label(x, y + 9 + f.body.line_height() + 2, f.small, pal.subtle, 255, detail);
                };
                if self.has_up() {
                    row(&mut c, y, pal.subtle, "..", "up one folder");
                    y += rh;
                }
                for e in &self.entries {
                    if e.dir {
                        row(&mut c, y, accent, &e.name, "folder");
                    } else {
                        row(&mut c, y, pal.subtle, &e.name, &human(e.size));
                    }
                    y += rh;
                }
                if let Some(e) = self.error {
                    c.label(m.margin, y, f.body, ERR, 255, &format!("Cannot list this folder (error {e})"));
                } else if self.entries.is_empty() {
                    c.label(m.margin, y + 8, f.body, pal.subtle, 255, "This folder is empty.");
                }
            }
            View::File(_, Ok(lines), cut) => {
                let lh = f.mono.line_height() + 3;
                for (i, l) in lines.iter().enumerate() {
                    let y = head + oy + i as i32 * lh;
                    if y + lh < 0 || y > self.h {
                        continue;
                    }
                    c.label(m.margin, y, f.mono, pal.foreground, 255, l);
                }
                if *cut {
                    let y = head + oy + lines.len() as i32 * lh;
                    c.label(m.margin, y, f.small, pal.subtle, 255, "(only the first 4 KiB are shown)");
                }
            }
            View::File(_, Err(why), _) => {
                c.label(m.margin, head + oy, f.body, ERR, 255, why);
            }
        }
    }
}

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[files] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Files");
    let mut page = Page {
        w: sw as i32,
        h: sh as i32,
        cwd: String::from("/"),
        entries: Vec::new(),
        error: None,
        view: View::List,
        scroll: Scroller::new(0, sh as i32, 0),
        press: None,
        scrolling: false,
        last: (0, 0),
        speed: 0,
        look: Look::with_accent(6),
    };
    page.load();
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            let now = sysinfo::now_ms();
            match e.kind {
                ev::CONFIGURE => {
                    page.w = e.a as i32;
                    page.h = e.b as i32;
                    page.fit();
                    redraw = true;
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    page.press = Some((e.c as i32, e.d as i32));
                    page.scrolling = false;
                    page.last = (e.d as i32, now);
                    page.speed = 0;
                }
                ev::POINTER_MOTION => {
                    if let Some((px, py)) = page.press {
                        let (x, y) = (e.a as i32, e.b as i32);
                        if !page.scrolling && ((y - py).abs() > SLOP || (x - px).abs() > SLOP) {
                            page.scrolling = true;
                        }
                        if page.scrolling {
                            let dt = now.saturating_sub(page.last.1).max(1) as i32;
                            page.speed = (y - page.last.0) * 1000 / dt;
                            page.scroll.drag(y - page.last.0, now);
                            page.last = (y, now);
                            redraw = true;
                        }
                    }
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 0 => {
                    if let Some((x, y)) = page.press.take() {
                        if page.scrolling {
                            page.scroll.release(page.speed, now);
                        } else {
                            page.tap(x, y);
                        }
                        redraw = true;
                    }
                }
                ev::POINTER_WHEEL => {
                    page.scroll.jump(e.a as i32 * 3 * 24);
                    redraw = true;
                }
                ev::SETTING => {
                    if page.look.apply(e.a, e.b) {
                        // (the text size changes the rows' height)
                        page.fit();
                        redraw = true;
                    }
                }
                ev::CLOSE_REQUEST => {
                    if page.back() {
                        redraw = true;
                    } else {
                        conn.destroy(&mut t, num);
                        return 0;
                    }
                }
                _ => {}
            }
        }
        let moving = page.scroll.tick(sysinfo::now_ms());
        if redraw || moving {
            if let Some(px) = conn.back_buffer(&mut t, num) {
                page.draw(px);
                let _ = conn.commit(&mut t, num, None, false);
                redraw = false;
            }
        }
        conn.wait(&mut t, if page.scroll.moving() { 16 } else { 0 });
    }
}

program!("files", main);
