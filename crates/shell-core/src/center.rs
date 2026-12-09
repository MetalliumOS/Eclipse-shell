//! The status bar and the action center.
//!
//! The **status bar** is a thin strip across the top of the screen, over the start screen and over every page: the time at the left, the device name at the
//! right. A tap on it, or a pull down from it, opens the **action center**: a panel that comes down from the top with a row of
//! quick actions (Switch user, Log out, Shut down, Boot loader, Settings). Log out, Shut down and Boot loader ask for a second tap. A tap below the panel, a
//! swipe up, Back or Home closes it. Plain logic plus drawing, host-tested; the window policy (`shell-wm`) routes the pointer here first.
use crate::Action;
use alloc::string::String;
use eclipse_ui::fonts::Fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::theme::{Palette, ACCENTS, ON_ACCENT};
use metallium_gfx::typeface::{self, Face};
use metallium_gfx::{Canvas, Rect};

/// How long the first tap on Log out, Shut down or Boot loader stays armed (ms).
pub const ARM_MS: u32 = 3000;
/// The colour of an action waiting for its second tap, and of its "Tap again" (readable on dark and light).
const DANGER: u32 = 0xC42B1C;
const DANGER_TEXT: u32 = 0xE0453A;
/// A press that moved less than this is a tap.
const SLOP: i32 = 12;
/// A swipe up of this much closes the panel.
const SWIPE: i32 = 48;

/// The quick actions, as square tiles in a row, in this order.
pub const QUICK: [(&str, Action); 5] = [
    ("Switch user", Action::SwitchUser),
    ("Log out", Action::Logout),
    ("Shut down", Action::Shutdown),
    ("Boot loader", Action::Bootloader),
    ("Settings", Action::OpenSettings),
];

/// Whether a quick action needs a second tap.
fn needs_confirm(a: Action) -> bool {
    matches!(a, Action::Logout | Action::Shutdown | Action::Bootloader)
}

/// The face of the status bar's text at text size `step` (`eclipse_proto::setting::TEXT_SIZE`).
fn bar_face(m: &Metrics, step: u32) -> &'static Face {
    Fonts::sized(m, step).small
}

/// The status bar's height for an area `w` x `h` at text size `step`: room for its text.
pub fn bar_height(w: i32, h: i32, step: u32) -> i32 {
    let m = Metrics::for_screen(w, h);
    (bar_face(&m, step).line_height() + 10).max(h / 34)
}

/// What a pointer event meant to the status bar and the action center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not theirs: the event goes on to the start screen or the page.
    Pass,
    /// Theirs; the screen changed (draw again).
    Used,
    /// A quick action was chosen (the panel has closed).
    Act(Action),
}

pub struct Center {
    m: Metrics,
    /// The strip across the top.
    pub bar: Rect,
    open: bool,
    /// Where the press that is ours began.
    press: Option<(i32, i32)>,
    armed: Option<(Action, u32)>,
    name: String,
    /// The time ("14:05") and the date ("Wednesday 9 December 2026"), where the machine knows them.
    time: Option<(String, String)>,
    pal: Palette,
    accent: usize,
    /// The user's text size (0 normal, 1 large, 2 larger).
    text_size: u32,
}

impl Center {
    /// The bar and the panel for an area `w` x `h` (the screen above the navigation bar).
    pub fn new(w: i32, h: i32) -> Center {
        let m = Metrics::for_screen(w, h);
        Center {
            bar: Rect::new(0, 0, m.w, bar_height(w, h, 0)),
            m,
            open: false,
            press: None,
            armed: None,
            name: String::from("metallium"),
            time: None,
            pal: Palette::DARK,
            accent: 0,
            text_size: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.armed = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.armed = None;
        self.press = None;
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = String::from(name);
    }

    /// The user's colours, accent and text size. A larger text size makes the status bar taller: see `bar`.
    pub fn set_look(&mut self, pal: Palette, accent: usize, text_size: u32) {
        self.pal = pal;
        self.accent = accent % ACCENTS.len();
        self.text_size = text_size.min(2);
        self.bar.h = bar_height(self.m.w, self.m.h, self.text_size);
    }

    /// The time and date shown (`None`: the machine does not know the date). Returns whether it changed.
    pub fn set_time(&mut self, time: Option<(String, String)>) -> bool {
        let changed = self.time != time;
        self.time = time;
        changed
    }

    fn fonts(&self) -> Fonts {
        Fonts::sized(&self.m, self.text_size)
    }

    /// The quick-action tiles in a row: squares across the width (as far as a comfortable size), the way the rest of the shell is tiles.
    fn tile_size(&self) -> i32 {
        let n = QUICK.len() as i32;
        ((self.m.w - 2 * self.m.margin - (n - 1) * self.m.gutter) / n).min(112)
    }

    /// The face for every label under the tiles: the user's, or the largest smaller one in which all of them fit, so the row is even.
    fn label_face(&self) -> &'static Face {
        let f = self.fonts();
        let w = self.tile_size();
        [f.small, &typeface::BODY, &typeface::CAPTION].into_iter().find(|ff| labels_fit(ff, w)).unwrap_or(&typeface::CAPTION)
    }

    /// Lines under each tile: two where the labels do not fit the tile's width even in the smallest face (a narrow phone).
    fn label_lines(&self) -> i32 {
        if labels_fit(self.label_face(), self.tile_size()) {
            1
        } else {
            2
        }
    }

    /// Where the panel's own part starts: just the tiles, under the status bar.
    fn head_bottom(&self) -> i32 {
        self.bar.bottom()
    }

    /// Quick action `i`'s tile.
    pub fn tile_rect(&self, i: usize) -> Rect {
        let (s, g) = (self.tile_size(), self.m.gutter);
        let k = i as i32;
        Rect::new(self.m.margin + k * (s + g), self.head_bottom() + self.m.margin, s, s)
    }

    /// The middle of quick action `i`'s tile.
    pub fn tile_center(&self, i: usize) -> (i32, i32) {
        let r = self.tile_rect(i);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// The panel when it is open, from the top of the screen: the tiles with their labels under them.
    pub fn panel(&self) -> Rect {
        let last = self.tile_rect(QUICK.len() - 1);
        Rect::new(0, 0, self.m.w, last.bottom() + 6 + self.label_lines() * self.label_face().line_height() + self.m.margin)
    }

    /// The middle of the status bar (for a tap on it).
    pub fn bar_center(&self) -> (i32, i32) {
        (self.bar.w / 2, self.bar.h / 2)
    }

    /// A press (`down`), a move, or a release at (x, y), at time `now`.
    pub fn pointer(&mut self, down: Option<bool>, x: i32, y: i32, now: u32) -> Outcome {
        match down {
            Some(true) => {
                if self.open || self.bar.contains(x, y) {
                    self.press = Some((x, y));
                    Outcome::Used
                } else {
                    Outcome::Pass
                }
            }
            None => {
                if self.press.is_some() {
                    Outcome::Used
                } else {
                    Outcome::Pass
                }
            }
            Some(false) => {
                let Some((x0, y0)) = self.press.take() else { return Outcome::Pass };
                if !self.open {
                    // a tap on the bar, or a pull down from it, opens the panel (a drag up does nothing)
                    if y >= y0 - SLOP {
                        self.open();
                    }
                    return Outcome::Used;
                }
                if y0 - y >= SWIPE {
                    self.close();
                    return Outcome::Used;
                }
                if (x - x0).abs() > SLOP || (y - y0).abs() > SLOP {
                    return Outcome::Used;
                }
                if !self.panel().contains(x, y) {
                    self.close();
                    return Outcome::Used;
                }
                let Some(i) = (0..QUICK.len()).find(|&i| self.tile_rect(i).contains(x, y)) else {
                    return Outcome::Used;
                };
                let a = QUICK[i].1;
                if needs_confirm(a) && !matches!(self.armed, Some((b, until)) if b == a && now < until) {
                    self.armed = Some((a, now + ARM_MS));
                    return Outcome::Used;
                }
                self.close();
                Outcome::Act(a)
            }
        }
    }

    /// Time passes: an armed action lapses. Returns whether the panel changed.
    pub fn tick(&mut self, now: u32) -> bool {
        if matches!(self.armed, Some((_, until)) if now >= until) {
            self.armed = None;
            return self.open;
        }
        false
    }

    /// The status bar.
    pub fn draw_bar(&self, c: &mut Canvas) {
        let face = bar_face(&self.m, self.text_size);
        let b = self.bar;
        c.fill(b, self.pal.background);
        let cy = b.y + (b.h - face.line_height()) / 2;
        let time = self.time.as_ref().map(|(t, _)| t.as_str());
        let tw = time.map_or(0, |t| face.width(t));
        if let Some(t) = time {
            c.label(self.m.margin, cy, face, self.pal.foreground, 255, t);
        }
        if !self.open {
            // the device name at the right (while the panel is open the bar shows only the time)
            let room = b.w - 3 * self.m.margin - tw;
            let n = face.fit(&self.name, room.max(0));
            let name: String = self.name.chars().take(n).collect();
            c.label_right(b.right() - self.m.margin, cy, face, self.pal.subtle, 255, &name);
        }
    }

    /// The open panel, and a shade over what is below it. `screen_h` is the height of the area to shade. Metro, like the start screen: the page's own
    /// background and square tiles in the accent with their names under them.
    pub fn draw_panel(&self, c: &mut Canvas, screen_h: i32) {
        if !self.open {
            return;
        }
        let p = self.panel();
        c.fill_blend(Rect::new(0, p.bottom(), p.w, screen_h - p.bottom()), 0x000000, 160);
        c.fill(Rect::new(0, self.bar.bottom(), p.w, p.h - self.bar.h), self.pal.background);
        c.fill(Rect::new(0, p.bottom() - 1, p.w, 1), self.pal.line);
        let label_face = self.label_face();
        let accent = ACCENTS[self.accent];
        for (i, (label, a)) in QUICK.iter().enumerate() {
            let r = self.tile_rect(i);
            let armed = matches!(self.armed, Some((b, _)) if b == *a);
            // "Tap again": a warning colour, whatever the accent is
            let bg = if armed { DANGER } else { accent };
            c.fill(r, bg);
            draw_glyph(c, r, *a, ON_ACCENT, bg);
            let text = if armed { "Tap again" } else { *label };
            let ink = if armed { DANGER_TEXT } else { self.pal.foreground };
            // one line, or split at the space where the tile is too narrow for it
            let (one, two) = match text.split_once(' ') {
                Some((a, b)) if self.label_lines() == 2 && label_face.width(text) > r.w => (a, b),
                _ => (text, ""),
            };
            for (k, line) in [one, two].into_iter().enumerate() {
                let tx = r.x + (r.w - label_face.width(line)) / 2;
                c.label(tx.max(0), r.bottom() + 6 + k as i32 * label_face.line_height(), label_face, ink, 255, line);
            }
        }
    }
}

/// Whether every tile's label (and "Tap again") fits in `w` pixels in `face`.
fn labels_fit(face: &Face, w: i32) -> bool {
    QUICK.iter().map(|q| q.0).chain(core::iter::once("Tap again")).all(|l| face.width(l) <= w)
}

/// A point in sixteenths of a pixel (the canvas's polygons, lines and discs).
fn pt(x: i32, y: i32) -> (i32, i32) {
    (x * 16, y * 16)
}

/// A simple line icon for a quick action, in the top left of its tile.
fn draw_glyph(c: &mut Canvas, r: Rect, a: Action, ink: u32, bg: u32) {
    let s = (r.w * 2 / 5).clamp(14, 44);
    let (x, y) = (r.x + (r.w - s) / 2, r.y + (r.h - s) / 2);
    let (cx, cy) = (x + s / 2, y + s / 2);
    let w = 3 * 16;
    match a {
        Action::OpenSettings => {
            // three sliders
            for k in 0..3 {
                let ly = y + s * (k + 1) / 4;
                c.line(pt(x, ly), pt(x + s, ly), w, ink, 255);
                let kx = x + s * [3, 1, 2][k as usize] / 4;
                c.fill_disc(pt(kx, ly), 4 * 16, ink, 255);
            }
        }
        Action::SwitchUser => {
            // two arrows, one each way
            c.line(pt(x, cy - s / 5), pt(x + s, cy - s / 5), w, ink, 255);
            c.fill_poly(&[pt(x + s, cy - s / 5 - 5), pt(x + s + 6, cy - s / 5), pt(x + s, cy - s / 5 + 5)], ink, 255);
            c.line(pt(x, cy + s / 5), pt(x + s, cy + s / 5), w, ink, 255);
            c.fill_poly(&[pt(x, cy + s / 5 - 5), pt(x - 6, cy + s / 5), pt(x, cy + s / 5 + 5)], ink, 255);
        }
        Action::Logout => {
            // a door frame and an arrow leaving it
            c.line(pt(x, y), pt(x, y + s), w, ink, 255);
            c.line(pt(x, y), pt(x + s / 2, y), w, ink, 255);
            c.line(pt(x, y + s), pt(x + s / 2, y + s), w, ink, 255);
            c.line(pt(x + s / 3, cy), pt(x + s, cy), w, ink, 255);
            c.fill_poly(&[pt(x + s, cy - 6), pt(x + s + 7, cy), pt(x + s, cy + 6)], ink, 255);
        }
        Action::Shutdown => {
            // the power symbol: a broken ring and a stroke through the gap
            let rr = s / 2;
            c.fill_disc(pt(cx, cy), rr * 16, ink, 255);
            c.fill_disc(pt(cx, cy), (rr - 3) * 16, bg, 255);
            c.fill(Rect::new(cx - 5, y - 2, 10, rr), bg);
            c.line(pt(cx, y - 1), pt(cx, cy), w, ink, 255);
        }
        Action::Bootloader => {
            // a chip: a square with pins
            let q = Rect::new(x + s / 5, y + s / 5, s * 3 / 5, s * 3 / 5);
            c.fill(q, ink);
            for k in 0..3 {
                let o = q.y + q.h * (k * 2 + 1) / 6;
                c.line(pt(x, o), pt(q.x, o), 2 * 16, ink, 255);
                c.line(pt(q.right(), o), pt(x + s, o), 2 * 16, ink, 255);
            }
        }
        Action::Launch(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const SCREENS: &[(i32, i32)] = &[(360, 600), (540, 1100), (1024, 714), (1920, 1000)];

    fn tap(c: &mut Center, x: i32, y: i32, t: u32) -> Outcome {
        c.pointer(Some(true), x, y, t);
        c.pointer(Some(false), x, y, t + 60)
    }

    #[test]
    fn a_tap_on_the_bar_opens_the_panel_and_a_tap_below_it_closes_it() {
        for &(w, h) in SCREENS {
            let mut c = Center::new(w, h);
            assert_eq!(c.pointer(Some(true), w / 2, h / 2, 0), Outcome::Pass, "{w}x{h}: the rest of the screen is not ours while closed");
            let (bx, by) = c.bar_center();
            assert_eq!(tap(&mut c, bx, by, 0), Outcome::Used);
            assert!(c.is_open());
            let p = c.panel();
            assert!(p.h < h, "{w}x{h}: the panel leaves some of the screen");
            for i in 0..QUICK.len() {
                assert!(p.contains_rect(&c.tile_rect(i)), "{w}x{h}: tile {i} inside the panel");
            }
            assert_eq!(tap(&mut c, w / 2, (p.bottom() + h) / 2, 100), Outcome::Used);
            assert!(!c.is_open(), "{w}x{h}: closed by a tap below");
        }
    }

    #[test]
    fn a_pull_down_opens_it_and_a_swipe_up_closes_it() {
        let mut c = Center::new(540, 1100);
        c.pointer(Some(true), 200, 10, 0);
        assert_eq!(c.pointer(None, 200, 100, 20), Outcome::Used);
        c.pointer(Some(false), 200, 300, 40);
        assert!(c.is_open());
        c.pointer(Some(true), 200, 400, 100);
        c.pointer(Some(false), 200, 300, 140);
        assert!(!c.is_open());
    }

    #[test]
    fn settings_and_switch_user_are_one_tap_the_others_two() {
        for &(w, h) in SCREENS {
            let mut c = Center::new(w, h);
            let at = |c: &Center, a: Action| c.tile_center(QUICK.iter().position(|q| q.1 == a).unwrap());
            for (a, t) in [(Action::OpenSettings, 1000), (Action::SwitchUser, 2000)] {
                c.open();
                let (x, y) = at(&c, a);
                assert_eq!(tap(&mut c, x, y, t), Outcome::Act(a), "{w}x{h}");
                assert!(!c.is_open(), "{w}x{h}: an action closes the panel");
            }
            for (a, t) in [(Action::Logout, 10_000), (Action::Shutdown, 20_000), (Action::Bootloader, 30_000)] {
                c.open();
                let (x, y) = at(&c, a);
                assert_eq!(tap(&mut c, x, y, t), Outcome::Used, "{w}x{h}: {a:?} arms");
                assert!(c.is_open());
                assert_eq!(tap(&mut c, x, y, t + 500), Outcome::Act(a), "{w}x{h}: and the second tap does it");
            }
            // a lapsed arming starts over, and arming another forgets the first
            c.open();
            let (lx, ly) = at(&c, Action::Logout);
            let (sx, sy) = at(&c, Action::Shutdown);
            tap(&mut c, lx, ly, 40_000);
            assert!(c.tick(40_060 + ARM_MS));
            assert_eq!(tap(&mut c, lx, ly, 40_000 + ARM_MS + 100), Outcome::Used);
            tap(&mut c, sx, sy, 50_000);
            assert_eq!(tap(&mut c, lx, ly, 50_100), Outcome::Used);
            assert_eq!(tap(&mut c, sx, sy, 50_200), Outcome::Used, "{w}x{h}: arming log out forgot shut down");
        }
    }

    #[test]
    fn a_larger_text_size_makes_the_bar_taller_and_the_panel_bigger() {
        for &(w, h) in SCREENS {
            let mut c = Center::new(w, h);
            let (bar, panel) = (c.bar.h, c.panel().h);
            c.set_look(Palette::DARK, 0, 2);
            assert!(c.bar.h > bar, "{w}x{h}: bar {} -> {}", bar, c.bar.h);
            assert!(c.panel().h > panel, "{w}x{h}: panel");
            assert!(c.panel().h < h, "{w}x{h}: still leaves some of the screen");
            for i in 0..QUICK.len() {
                assert!(c.panel().contains_rect(&c.tile_rect(i)));
            }
            c.set_look(Palette::DARK, 0, 0);
            assert_eq!(c.bar.h, bar, "{w}x{h}: and back");
        }
    }

    #[test]
    fn the_bar_shows_the_time_at_the_left_and_the_name_at_the_right() {
        for &(w, h) in SCREENS {
            let mut c = Center::new(w, h);
            let draw = |c: &Center| {
                let mut px = vec![0u32; (w * h) as usize];
                c.draw_bar(&mut Canvas::new(&mut px, w, h, w));
                let b = c.bar;
                let half = |from: i32, to: i32| (b.y..b.bottom()).flat_map(move |y| (from..to).map(move |x| (y * w + x) as usize)).collect::<alloc::vec::Vec<_>>();
                let (l, r) = (half(0, w / 2), half(w / 2, w));
                (l.iter().any(|&i| px[i] != 0), r.iter().any(|&i| px[i] != 0))
            };
            c.set_name("");
            assert_eq!(draw(&c), (false, false), "{w}x{h}: nothing to show");
            c.set_name("pocket");
            assert_eq!(draw(&c), (false, true), "{w}x{h}: the name, no time yet");
            assert!(c.set_time(Some(("13:05".into(), "Wednesday 9 December 2026".into()))));
            assert!(!c.set_time(Some(("13:05".into(), "Wednesday 9 December 2026".into()))));
            assert_eq!(draw(&c), (true, true), "{w}x{h}: and the time");
            // the panel draws without going off the screen
            c.open();
            let mut px = vec![0u32; (w * h) as usize];
            c.draw_panel(&mut Canvas::new(&mut px, w, h, w), h);
        }
    }
}
