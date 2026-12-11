//! welcome: the first page of eclipse-shell. It opens one full-screen window, draws a page (sent as a command list, which the compositor draws) that follows the screen size, counts taps on a big button, and
//! closes when asked to (Back). Go home with the Home key or a swipe up from the bottom edge: the page keeps running and its tile brings it back.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::ev;
use eclipse_ui::fonts::record_text_at;
use eclipse_ui::metro::face_of;
use metallium_draw::{CommandList, Full, Rect as GRect};
use eclipse_ui::metrics::Metrics;
use eclipse_ui::theme::{Look, ACCENTS, ON_ACCENT};
use metallium_gfx::Rect;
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

    /// The page as a command list: the program sends this to the compositor, which draws it (no pixel buffer).
    fn record(&self) -> Result<CommandList, Full> {
        let m = Metrics::for_screen(self.w, self.h);
        let mut l = CommandList::new();
        let pal = self.look.pal();
        l.fill(GRect::new(0, 0, self.w, self.h), pal.background)?;
        let f = self.look.fonts(&m);
        let line = f.body.line_height() + 8;
        let y = m.top;
        let face = face_of(f.body);
        l.label(m.margin, y, face, pal.subtle, 255, "This page belongs to a program.")?;
        l.label(m.margin, y + line, face, pal.subtle, 255, "Swipe up from the bottom edge to go home.")?;
        l.label(m.margin, y + 2 * line, face, pal.subtle, 255, &format!("Screen {}x{}", self.w, self.h))?;
        let b = self.button();
        l.fill(GRect::new(b.x, b.y, b.w, b.h), ACCENTS[3])?;
        record_text_at(&mut l, b.x + m.margin / 2, b.y + b.h / 2, f.body, ON_ACCENT, &format!("Tap me: {}", self.taps))?;
        Ok(l)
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
            if let Ok(list) = page.record() {
                let _ = conn.commit_list(&mut t, num, &list, false);
            }
        }
        conn.wait(&mut t, 0);
    }
}

program!("welcome", main);
