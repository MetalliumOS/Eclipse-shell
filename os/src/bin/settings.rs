//! settings: the first real page behind a tile. The device name (a text field that asks for the on-screen keyboard), the accent colour (a row of swatches), and what the machine is.
//! Both choices are kept in `/data` (`store`); the terminal follows them. The page scrolls by dragging.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::string::String;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::{ev, want};
use eclipse_ui::fonts::Fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::{self, ACCENTS};
use eclipse_ui::widgets::{Outcome, TextField};
use metallium_gfx::{Canvas, Rect};
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../store.rs"]
mod store;
#[allow(dead_code)]
#[path = "../sysinfo.rs"]
mod sysinfo;

/// A press that moved less than this (pixels) is a tap, not the start of a scroll.
const SLOP: i32 = 12;

struct Page {
    w: i32,
    h: i32,
    name: TextField,
    /// The name as last saved and announced: the field is saved when it loses the keyboard if it differs.
    name_saved: String,
    accent: usize,
    scroll: Scroller,
    /// Where the pointer went down (page coordinates), whether it has become a scroll, and the last point and time for the speed.
    press: Option<(i32, i32)>,
    scrolling: bool,
    last: (i32, u32),
    speed: i32,
    saved: Option<bool>,
    /// The whole display (the page is the part above the bar).
    screen: (i32, i32),
}

/// The geometry of the page for the current size, with `y` still unscrolled.
struct Layout {
    m: Metrics,
    f: Fonts,
    field: Rect,
    swatches: [Rect; 8],
    about_y: i32,
    row_h: i32,
    content: i32,
}

impl Page {
    fn layout(&self) -> Layout {
        let m = Metrics::for_screen(self.w, self.h);
        let f = Fonts::for_metrics(&m);
        let mut y = m.margin;
        y += f.small.line_height() + 6; // the "Device name" heading
        let field_h = (f.body.line_height() * 2).max(56);
        let field = Rect::new(m.margin, y, self.w - 2 * m.margin, field_h);
        y += field_h + m.margin;
        y += f.small.line_height() + 6; // the "Accent colour" heading
        let per_row = if self.w > self.h { 8 } else { 4 };
        let size = ((self.w - 2 * m.margin - (per_row - 1) * m.gutter) / per_row).clamp(36, 96);
        let mut swatches = [Rect::new(0, 0, 0, 0); 8];
        for (i, s) in swatches.iter_mut().enumerate() {
            let (col, row) = (i as i32 % per_row, i as i32 / per_row);
            *s = Rect::new(
                m.margin + col * (size + m.gutter),
                y + row * (size + m.gutter),
                size,
                size,
            );
        }
        y += (8 + per_row - 1) / per_row * (size + m.gutter) + m.margin - m.gutter;
        let about_y = y;
        let row_h = f.body.line_height() + f.small.line_height() + 14;
        let content = about_y + f.small.line_height() + 6 + 8 * row_h + m.margin;
        Layout {
            m,
            f,
            field,
            swatches,
            about_y,
            row_h,
            content,
        }
    }

    fn fit_scroll(&mut self) {
        let l = self.layout();
        self.scroll.set_content(l.content, self.h);
    }

    fn draw(&self, px: &mut [u32]) {
        let l = self.layout();
        let oy = self.scroll.pixel();
        let accent = ACCENTS[self.accent];
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        c.fill(c.bounds(), theme::BACKGROUND);
        let heading = |c: &mut Canvas, y: i32, s: &str| {
            c.label(l.m.margin, y + oy, l.f.small, theme::SUBTLE, 255, s);
        };
        heading(&mut c, l.m.margin, "Device name");
        let field = Rect::new(l.field.x, l.field.y + oy, l.field.w, l.field.h);
        self.name
            .draw(&mut c, field, l.f.body, accent, store::DEFAULT_NAME);
        if let Some(ok) = self.saved {
            let s = if ok { "Saved" } else { "Could not save" };
            c.label_right(
                self.w - l.m.margin,
                l.field.bottom() + 4 + oy,
                l.f.small,
                if ok { ACCENTS[1] } else { 0xFF5555 },
                255,
                s,
            );
        }
        heading(
            &mut c,
            l.swatches[0].y - l.f.small.line_height() - 6,
            "Accent colour",
        );
        for (i, s) in l.swatches.iter().enumerate() {
            let r = Rect::new(s.x, s.y + oy, s.w, s.h);
            c.fill(r, ACCENTS[i]);
            if i == self.accent {
                // the chosen swatch: a white frame
                let t = 3;
                for b in [
                    Rect::new(r.x, r.y, r.w, t),
                    Rect::new(r.x, r.bottom() - t, r.w, t),
                    Rect::new(r.x, r.y, t, r.h),
                    Rect::new(r.right() - t, r.y, t, r.h),
                ] {
                    c.fill(b, theme::FOREGROUND);
                }
            }
        }
        heading(&mut c, l.about_y, "About");
        let mut y = l.about_y + l.f.small.line_height() + 6;
        for (k, v) in sysinfo::rows(self.screen) {
            c.label(l.m.margin, y + oy, l.f.small, theme::SUBTLE, 255, k);
            c.label(
                l.m.margin,
                y + l.f.small.line_height() + 2 + oy,
                l.f.body,
                theme::FOREGROUND,
                255,
                &v,
            );
            y += l.row_h;
        }
    }

    /// A tap at page point (x, y). Returns whether the keyboard should be up, the accent the user picked, if they did, and whether the name field was left.
    fn tap(&mut self, x: i32, y: i32) -> (bool, Option<usize>, bool) {
        let l = self.layout();
        let y = y - self.scroll.pixel();
        if l.field.contains(x, y) {
            self.name.focused = true;
            self.name.tap(l.f.body, x - l.field.x - l.field.h / 4);
            self.saved = None;
            return (true, None, false);
        }
        let leaving = self.name.focused;
        self.name.focused = false;
        let mut picked = None;
        for (i, s) in l.swatches.iter().enumerate() {
            if s.contains(x, y) {
                self.accent = i;
                self.saved = Some(store::save_accent(i));
                picked = Some(i);
            }
        }
        (false, picked, leaving)
    }

    /// The field lost the keyboard (Enter, a tap elsewhere, Back, Home, closing): keep what was typed. Returns the name to tell the compositor, if it changed. An empty name
    /// puts the saved one back.
    fn commit_name(&mut self) -> Option<String> {
        self.name.focused = false;
        let typed: String = self.name.text().trim().into();
        if typed.is_empty() {
            self.name.set_text(&self.name_saved.clone());
            return None;
        }
        if typed == self.name_saved {
            return None;
        }
        let ok = store::save_name(&typed);
        self.saved = Some(ok);
        if ok {
            self.name_saved = typed.clone();
            Some(typed)
        } else {
            None
        }
    }
}

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[settings] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Settings");
    let mut page = Page {
        w: sw as i32,
        h: sh as i32,
        name: TextField::with_text(store::NAME_MAX, &store::load_name()),
        name_saved: store::load_name(),
        accent: store::load_accent(),
        scroll: Scroller::new(0, sh as i32, 0),
        press: None,
        scrolling: false,
        last: (0, 0),
        speed: 0,
        saved: None,
        screen: (sw as i32, sh as i32),
    };
    page.fit_scroll();
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            match e.kind {
                ev::CONFIGURE => {
                    page.w = e.a as i32;
                    page.h = e.b as i32;
                    page.fit_scroll();
                    redraw = true;
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    page.press = Some((e.c as i32, e.d as i32));
                    page.scrolling = false;
                    page.last = (e.d as i32, e.time as u32);
                    page.speed = 0;
                }
                ev::POINTER_MOTION => {
                    if let Some((px, py)) = page.press {
                        let (x, y) = (e.a as i32, e.b as i32);
                        if !page.scrolling && ((y - py).abs() > SLOP || (x - px).abs() > SLOP) {
                            page.scrolling = true;
                        }
                        if page.scrolling {
                            let dt = (e.time as u32).saturating_sub(page.last.1).max(1) as i32;
                            page.speed = (y - page.last.0) * 1000 / dt;
                            page.scroll.drag((y - page.last.0) * 256, sysinfo::now_ms());
                            page.last = (y, e.time as u32);
                            redraw = true;
                        }
                    }
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 0 => {
                    if let Some((x, y)) = page.press.take() {
                        if page.scrolling {
                            page.scroll.release(page.speed, sysinfo::now_ms());
                        } else {
                            let (keyboard, picked, left_field) = page.tap(x, y);
                            if left_field {
                                // (the field was left without Enter: it is saved all the same)
                                page.name.focused = true;
                                if let Some(n) = page.commit_name() {
                                    let _ = conn.set_name(&mut t, &n);
                                }
                            }
                            if let Some(i) = picked {
                                let _ = conn.set_accent(&mut t, i as u32); // everyone follows
                            }
                            let _ = conn.want(
                                &mut t,
                                num,
                                if keyboard {
                                    want::TEXT_INPUT
                                } else {
                                    want::NO_TEXT_INPUT
                                },
                            );
                        }
                        redraw = true;
                    }
                }
                ev::KEY if e.b != 0 && page.name.focused => {
                    match page.name.key(e.a as u32, e.d as u32) {
                        Outcome::Submit => {
                            if let Some(n) = page.commit_name() {
                                let _ = conn.set_name(&mut t, &n);
                            }
                            let _ = conn.want(&mut t, num, want::NO_TEXT_INPUT);
                            redraw = true;
                        }
                        Outcome::Changed => {
                            page.saved = None;
                            redraw = true;
                        }
                        Outcome::Ignored => {}
                    }
                }
                // the shell hid the keyboard (Back, Home, another page): the field is done
                ev::TEXT_INPUT_END => {
                    if let Some(n) = page.commit_name() {
                        let _ = conn.set_name(&mut t, &n);
                    }
                    redraw = true;
                }
                ev::CLOSE_REQUEST => {
                    if let Some(n) = page.commit_name() {
                        let _ = conn.set_name(&mut t, &n);
                    }
                    conn.destroy(&mut t, num);
                    return 0;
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

program!("settings", main);
