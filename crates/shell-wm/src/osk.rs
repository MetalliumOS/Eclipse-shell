//! The on-screen keyboard: a QWERTY panel above the navigation bar that sends KEY events to the focused page. It pops up when a page says (`WANT` text input) that a text
//! area was tapped, and goes away with the Back button (which shows a down triangle meanwhile).
use alloc::vec::Vec;
use eclipse_proto::keymap::{self, mods};
use eclipse_server::Rect;
use metallium_gfx::{Canvas, Rect as G};

const PANEL: u32 = 0x000000;
const KEY: u32 = 0x333333;
const KEY_SPECIAL: u32 = 0x1F1F1F;
/// A pressed key and an active Shift take the shell's first accent, as a tile would.
const KEY_DOWN: u32 = eclipse_ui::theme::ACCENTS[0];
const INK: u32 = 0xE6E6E6;

pub const KEY_ENTER: u16 = 28;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_SPACE: u16 = 57;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Ch(char),
    Space,
    Shift,
    Back,
    Enter,
    /// Switch between letters and symbols.
    Layer,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct State {
    pub symbols: bool,
    pub shift: bool,
}

const LETTERS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 3] = ["1234567890", "@#$%&-+()", "!?\"':;_/"];

/// The height of the panel for a screen (four rows of keys and the gaps between them).
pub fn height(screen_w: i32, screen_h: i32) -> i32 {
    let row = row_height(screen_w, screen_h);
    4 * row + 5 * gap(row)
}

fn row_height(w: i32, h: i32) -> i32 {
    (w.min(h) / 8).clamp(44, 80)
}

fn gap(row: i32) -> i32 {
    (row / 16).max(2)
}

/// Every key of the panel `area` shows in this state, with its rectangle. Rows are laid out in half-key units: twenty across.
pub fn layout(area: Rect, st: State) -> Vec<(Rect, Key)> {
    let row = (area.h - 5 * gap(area.h / 4)) / 4;
    let g = gap(row);
    let unit = (area.w - 2 * g) as i64;
    let mut out = Vec::new();
    // a key spanning `from..from + span` half units of row `r`
    let mut put = |r: i32, from: i32, span: i32, k: Key| {
        let x0 = area.x + g + (unit * from as i64 / 20) as i32;
        let x1 = area.x + g + (unit * (from + span) as i64 / 20) as i32;
        out.push((Rect::new(x0 + g / 2, area.y + g + r * (row + g), x1 - x0 - g, row), k));
    };
    let rows = if st.symbols { SYMBOLS } else { LETTERS };
    let upper = |c: char| if st.shift && !st.symbols { c.to_ascii_uppercase() } else { c };
    for (i, c) in rows[0].chars().enumerate() {
        put(0, i as i32 * 2, 2, Key::Ch(upper(c)));
    }
    for (i, c) in rows[1].chars().enumerate() {
        put(1, 1 + i as i32 * 2, 2, Key::Ch(upper(c)));
    }
    // (symbols have no Shift key: their third row starts a key's half width in, eight keys wide)
    let third_start = if st.symbols { 1 } else { 3 };
    if !st.symbols {
        put(2, 0, 3, Key::Shift);
    }
    for (i, c) in rows[2].chars().enumerate() {
        put(2, third_start + i as i32 * 2, 2, Key::Ch(upper(c)));
    }
    put(2, 17, 3, Key::Back);
    put(3, 0, 3, Key::Layer);
    put(3, 3, 2, Key::Ch(','));
    put(3, 5, 9, Key::Space);
    put(3, 14, 2, Key::Ch('.'));
    put(3, 16, 4, Key::Enter);
    out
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
        Key::Shift | Key::Layer => None,
    }
}

fn g(r: Rect) -> G {
    G::new(r.x, r.y, r.w, r.h)
}

fn p(x: i32, y: i32) -> (i32, i32) {
    (x * 16, y * 16)
}

pub fn draw(c: &mut Canvas, area: Rect, st: State, down: Option<Key>, scale: i32) {
    c.fill(g(area), PANEL);
    for (r, k) in layout(area, st) {
        let special = matches!(k, Key::Shift | Key::Back | Key::Enter | Key::Layer);
        let colour = if Some(k) == down || (k == Key::Shift && st.shift) { KEY_DOWN } else if special { KEY_SPECIAL } else { KEY };
        c.fill(g(r), colour); // flat squares, as tiles are
        let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
        let label = |c: &mut Canvas, s: &str, sc: i32| {
            let w = metallium_gfx::text_width(s, sc);
            let th = if sc == 1 { 13 } else { 9 * sc };
            c.text(cx - w / 2, cy - th / 2, sc, INK, 255, s);
        };
        let arm = r.h / 5;
        match k {
            Key::Ch(ch) => {
                let mut b = [0u8; 4];
                label(c, ch.encode_utf8(&mut b), scale.max(2));
            }
            Key::Space => {}
            Key::Layer => label(c, if st.symbols { "abc" } else { "123" }, scale),
            Key::Enter => label(c, "enter", scale),
            Key::Back => {
                // a left arrow
                c.line(p(cx - arm, cy), p(cx + arm, cy), 3 * 16, INK, 255);
                c.line(p(cx - arm, cy), p(cx - arm / 2, cy - arm / 2), 3 * 16, INK, 255);
                c.line(p(cx - arm, cy), p(cx - arm / 2, cy + arm / 2), 3 * 16, INK, 255);
            }
            Key::Shift => {
                // an up arrow
                c.line(p(cx, cy + arm), p(cx, cy - arm), 3 * 16, INK, 255);
                c.line(p(cx, cy - arm), p(cx - arm / 2, cy - arm / 2), 3 * 16, INK, 255);
                c.line(p(cx, cy - arm), p(cx + arm / 2, cy - arm / 2), 3 * 16, INK, 255);
            }
        }
    }
}
