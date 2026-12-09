//! The on-screen keyboard: a QWERTY panel above the navigation bar that sends KEY events to the focused page. It pops up when a page says (`WANT` text input) that a text
//! area was tapped, and goes away with the Back button (which shows a down triangle meanwhile).
use alloc::vec::Vec;
use eclipse_proto::keymap::{self, mods};
use eclipse_server::Rect;
use metallium_gfx::{Canvas, Rect as G};

pub use eclipse_ui::osk::{height, Key, State};

pub const KEY_ENTER: u16 = 28;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_SPACE: u16 = 57;

fn from_g(r: G) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

fn g(r: Rect) -> G {
    G::new(r.x, r.y, r.w, r.h)
}

/// Every key of the panel `area` shows in this state, with its rectangle (the layout is `eclipse_ui::osk`'s, shared with the greeter).
pub fn layout(area: Rect, st: State) -> Vec<(Rect, Key)> {
    eclipse_ui::osk::layout(g(area), st).into_iter().map(|(r, k)| (from_g(r), k)).collect()
}

/// The key under a point.
pub fn hit(area: Rect, st: State, x: i32, y: i32) -> Option<(Rect, Key)> {
    layout(area, st).into_iter().find(|(r, _)| r.contains(x, y))
}

/// The evdev key number and modifiers that make `c` on a US keyboard.
pub fn code_for(c: char) -> Option<(u16, u32)> {
    (1u16..=57).find_map(|code| {
        let (lo, hi) = keymap::chars(code)?;
        if c == lo {
            Some((code, 0))
        } else if c == hi {
            Some((code, mods::SHIFT))
        } else {
            None
        }
    })
}

/// What to send for a key: (evdev code, modifiers, character). `None` for the keys that only change the panel.
pub fn event_for(k: Key) -> Option<(u16, u32, u32)> {
    match k {
        Key::Ch(c) => code_for(c).map(|(code, m)| (code, m, c as u32)),
        Key::Space => Some((KEY_SPACE, 0, ' ' as u32)),
        Key::Back => Some((KEY_BACKSPACE, 0, 0)),
        Key::Enter => Some((KEY_ENTER, 0, 0)),
        Key::Shift | Key::Layer | Key::More => None,
    }
}

/// A pressed key and an active Shift take the user's accent colour, as a tile would.
pub fn draw(c: &mut Canvas, area: Rect, st: State, down: Option<Key>, f: &eclipse_ui::fonts::Fonts, pal: &eclipse_ui::theme::Palette, accent: u32) {
    eclipse_ui::osk::draw(c, g(area), st, down, f, pal, accent, "enter");
}
