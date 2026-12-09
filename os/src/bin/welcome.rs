//! welcome: the first page of eclipse-shell. It opens one full-screen window, draws a page that follows the screen size, counts taps on a big button, and
//! closes when asked to (Back). Go home with the Home key or a swipe up from the bottom edge: the page keeps running and its tile brings it back.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::ev;
use eclipse_ui::fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::theme::{Look, ACCENTS, ON_ACCENT};
use metallium_gfx::{Canvas, Rect};
use metallium_programs::*;

struct Page {
    w: i32,
    h: i32,
    taps: u32,
    look: Look,
}

impl Page {
    fn button(&self) -> Rect {
        let m = Metrics::for_screen(self.w, self.h);
        let h = (m.unit * 3 / 4).max(60);
        Rect::new(
            m.margin,
            m.top + 2 * (m.unit + m.gutter),
            self.w - 2 * m.margin,
            h,
        )
    }

    fn draw(&self, px: &mut [u32]) {
        let m = Metrics::for_screen(self.w, self.h);
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        let pal = self.look.pal();
        c.fill(c.bounds(), pal.background);
        let f = self.look.fonts(&m);
        let line = f.body.line_height() + 8;
        let y = m.top;
        c.label(
            m.margin,
            y,
            f.body,
            pal.subtle,
            255,
            "This page belongs to a program.",
        );
        c.label(
            m.margin,
            y + line,
            f.body,
            pal.subtle,
            255,
            "Swipe up from the bottom edge to go home.",
        );
        c.label(
            m.margin,
            y + 2 * line,
            f.body,
            pal.subtle,
            255,
            &format!("Screen {}x{}", self.w, self.h),
        );
        let b = self.button();
        c.fill(b, ACCENTS[3]);
        fonts::text_at(
            &mut c,
            b.x + m.margin / 2,
            b.y + b.h / 2,
            f.body,
            ON_ACCENT,
            &format!("Tap me: {}", self.taps),
        );
    }
}

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[welcome] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Welcome");
    let mut page = Page {
        w: sw as i32,
        h: sh as i32,
        taps: 0,
        look: Look::default(),
    };
    loop {
        let mut redraw = false;
        while let Some(e) = conn.next_event(&mut t) {
            match e.kind {
                ev::CONFIGURE => {
                    page.w = e.a as i32;
                    page.h = e.b as i32;
                    redraw = true;
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    if page.button().contains(e.c as i32, e.d as i32) {
                        page.taps += 1;
                        redraw = true;
                    }
                }
                ev::SETTING => redraw |= page.look.apply(e.a, e.b),
                ev::CLOSE_REQUEST => {
                    conn.destroy(&mut t, num);
                    return 0;
                }
                _ => {}
            }
        }
        if redraw {
            if let Some(px) = conn.back_buffer(&mut t, num) {
                page.draw(px);
                let _ = conn.commit(&mut t, num, None, false);
            }
        }
        conn.wait(&mut t, 0);
    }
}

program!("welcome", main);
