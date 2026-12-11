//! files: a touch-first file browser. Tap a folder to open it, a part of the path at the top to go back to that folder, a file to read it (text; the first
//! 4 KiB). Drag to scroll. The screen itself (layout, drawing, hit testing) is `files/screen.rs`, with no system calls.
//! It browses the program's own directory (`permission = files`, no `allfiles`): that is all any account may give a program, and it is enough to see what
//! the other programs and the terminal left here. Back (Esc) goes up a folder, closes the viewer, and closes the page at the top.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use screen::{Body, Entry, Hit, Screen};
use alloc::vec::Vec;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::ev;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::Look;
use metallium_draw::CommandList;
use metallium_gfx::Canvas;
use metallium_programs::fs::Fs;
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../sysinfo.rs"]
mod sysinfo;

#[path = "../files/screen.rs"]
mod screen;

/// A press that moved less than this (pixels) is a tap, not the start of a scroll.
const SLOP: i32 = 12;
/// How much of a file the viewer reads.
const PREVIEW: usize = 4096;

struct Page {
    w: i32,
    h: i32,
    /// The folder shown, and what is in it.
    cwd: String,
    list: Body,
    /// A file being read over the folder: its path and what it shows.
    file: Option<(String, Body)>,
    scroll: Scroller,
    /// Where the folder was scrolled to when a file was opened (Back returns there).
    list_pos: i32,
    press: Option<(i32, i32)>,
    /// The row under the finger while it is down (drawn highlighted).
    pressed: Option<usize>,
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

impl Page {
    /// Whether a text file is open (its lines are drawn into pixels, not as a list).
    fn is_text(&self) -> bool {
        matches!(self.file, Some((_, Body::Text { .. })))
    }

    fn screen(&self) -> Screen<'_> {
        match &self.file {
            Some((path, body)) => Screen { w: self.w, h: self.h, look: &self.look, path, body },
            None => Screen { w: self.w, h: self.h, look: &self.look, path: &self.cwd, body: &self.list },
        }
    }

    /// Show folder `dir` from the top.
    fn go(&mut self, dir: String) {
        self.cwd = dir;
        self.file = None;
        let mut entries = Vec::new();
        let mut error = None;
        let mut buf = alloc::vec![0u8; 16 * 1024];
        match Fs::open().and_then(|fs| fs.list(&self.cwd, &mut buf).map(|n| (fs, n))) {
            Ok((fs, n)) => {
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                for name in text.split('\n').filter(|s| !s.is_empty()) {
                    let name = name.trim_end_matches('/');
                    let (size, kind) = fs.stat(&join(&self.cwd, name)).unwrap_or((0, 1));
                    entries.push(Entry { name: name.to_string(), dir: kind == 2, size });
                }
                // folders first, then by name (ignoring case)
                entries.sort_by(|a: &Entry, b: &Entry| b.dir.cmp(&a.dir).then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())));
            }
            Err(e) => error = Some(e as i64),
        }
        self.list = Body::List { entries, error };
        self.to_top();
    }

    fn to_top(&mut self) {
        self.fit();
        self.scroll.pos = 0;
        self.scroll.jump(0);
    }

    fn fit(&mut self) {
        let c = self.screen().content_h();
        self.scroll.set_content(c, self.h);
    }

    fn open_file(&mut self, path: String) {
        let size = Fs::open().and_then(|fs| fs.stat(&path)).map_or(0, |(s, _)| s);
        let body = match metallium_programs::fs::read(&path) {
            Err(_) => Body::Problem { why: "This file cannot be read.", size },
            Ok(bytes) => {
                let cut = bytes.len() > PREVIEW;
                let bytes = &bytes[..bytes.len().min(PREVIEW)];
                match core::str::from_utf8(bytes).or_else(|e| core::str::from_utf8(&bytes[..e.valid_up_to()])) {
                    Ok(s) if !s.is_empty() && !s.chars().any(|c| c == '\0') => {
                        let lines = s.split('\n').map(|l| l.trim_end_matches('\r').replace('\t', "    ")).collect();
                        Body::Text { lines, cut, size }
                    }
                    Ok(s) if s.is_empty() => Body::Problem { why: "This file is empty.", size },
                    _ => Body::Problem { why: "This file is not text, so there is nothing to show.", size },
                }
            }
        };
        self.list_pos = self.scroll.pos;
        self.file = Some((path, body));
        self.to_top();
    }

    /// Back: out of the file, or up a folder. False when there is nothing left to go back to (the page closes).
    fn back(&mut self) -> bool {
        if self.file.take().is_some() {
            self.fit();
            self.scroll.pos = self.list_pos;
            self.scroll.jump(0);
            true
        } else if self.cwd != "/" {
            self.go(screen::parent(&self.cwd));
            true
        } else {
            false
        }
    }

    fn tap(&mut self, x: i32, y: i32) {
        match self.screen().hit(x, y - self.scroll.pixel()) {
            Hit::Crumb(dir) => self.go(dir),
            Hit::Row(i) => {
                let Body::List { entries, .. } = &self.list else { return };
                let Some(e) = entries.get(i) else { return };
                let path = join(&self.cwd, &e.name);
                if e.dir {
                    self.go(path);
                } else {
                    self.open_file(path);
                }
            }
            Hit::None => {}
        }
    }

    fn draw(&self, px: &mut [u32]) {
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        self.screen().draw(&mut c, self.scroll.pixel(), self.pressed);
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
        list: Body::List { entries: Vec::new(), error: None },
        file: None,
        scroll: Scroller::new(0, sh as i32, 0),
        list_pos: 0,
        press: None,
        pressed: None,
        scrolling: false,
        last: (0, 0),
        speed: 0,
        look: Look::with_accent(6),
    };
    page.go(String::from("/"));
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
                    // the row under the finger lights up until it lifts or starts to scroll
                    page.pressed = match page.screen().hit(e.c as i32, e.d as i32 - page.scroll.pixel()) {
                        Hit::Row(i) => Some(i),
                        _ => None,
                    };
                    redraw |= page.pressed.is_some();
                    page.last = (e.d as i32, now);
                    page.speed = 0;
                }
                ev::POINTER_MOTION => {
                    if let Some((px, py)) = page.press {
                        let (x, y) = (e.a as i32, e.b as i32);
                        if !page.scrolling && ((y - py).abs() > SLOP || (x - px).abs() > SLOP) {
                            page.scrolling = true;
                            page.pressed = None;
                            redraw = true;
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
                    page.pressed = None;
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
            if page.is_text() {
                // (a text file's lines are in a face with no command: this page is pixels)
                if let Some(px) = conn.back_buffer(&mut t, num) {
                    page.draw(px);
                    let _ = conn.commit(&mut t, num, None, false);
                    redraw = false;
                }
            } else {
                // (a page too long for a list is not drawn again until something changes)
                let mut list = CommandList::new();
                if page.screen().record(&mut list, page.scroll.pixel(), page.pressed).is_ok() {
                    let _ = conn.commit_list(&mut t, num, &list, false);
                }
                redraw = false;
            }
        }
        conn.wait(&mut t, if page.scroll.moving() { 16 } else { 0 });
    }
}

program!("files", main);
