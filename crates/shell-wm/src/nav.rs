//! The navigation bar (Back triangle, Home dot, Recents square) and the recents view.
use alloc::vec::Vec;
use eclipse_ui::theme;
use eclipse_server::Rect;
use metallium_draw::{CommandList, Full, NoImages};
use metallium_draw_soft::render;
use metallium_gfx::{Canvas, Rect as G};

fn g(r: Rect) -> G {
    G::new(r.x, r.y, r.w, r.h)
}

fn d(r: Rect) -> metallium_draw::Rect {
    metallium_draw::Rect::new(r.x, r.y, r.w, r.h)
}

fn inflate(r: Rect, d: i32) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d)
}

/// A point in sixteenths of a pixel, which is what the canvas's polygon, line and disc take.
fn p(x: i32, y: i32) -> (i32, i32) {
    (x * 16, y * 16)
}

/// The bar's colours in the dark theme (a light theme takes them from its palette: see [`bar_colours`]).
pub const BAR_BG: u32 = 0x000000;
const ICON: u32 = 0xE6E6E6;
const PRESSED: u32 = 0x3A3A3A;

/// (background, icons, a pressed button) for a palette: fixed in the dark theme, the page's own colours in a light one, so the bar is part of the page in both.
pub fn bar_colours(pal: &theme::Palette) -> (u32, u32, u32) {
    if pal.background & 0xFF > 0x80 {
        (pal.background, pal.foreground, pal.panel_active)
    } else {
        (BAR_BG, ICON, PRESSED)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Back,
    Home,
    Recents,
}

/// The bar's height for a screen `h` pixels tall: big enough for a thumb, small enough to leave the screen to the page.
pub fn bar_height(h: i32) -> i32 {
    (h / 14).clamp(40, 96)
}

pub struct Nav {
    pub bar: Rect,
}

impl Nav {
    pub fn new(w: i32, h: i32) -> Nav {
        let b = bar_height(h);
        Nav { bar: Rect::new(0, h - b, w, b) }
    }

    /// The rectangle pages and the start screen use: everything above the bar.
    pub fn usable(&self) -> Rect {
        Rect::new(0, 0, self.bar.w, self.bar.y)
    }

    fn cell(&self, b: Button) -> Rect {
        let spread = (self.bar.w / 3).min(self.bar.h * 4);
        let cx = match b {
            Button::Back => self.bar.w / 2 - spread,
            Button::Home => self.bar.w / 2,
            Button::Recents => self.bar.w / 2 + spread,
        };
        let w = spread.min(self.bar.h * 2);
        Rect::new(cx - w / 2, self.bar.y, w, self.bar.h)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Button> {
        [Button::Back, Button::Home, Button::Recents].into_iter().find(|b| self.cell(*b).contains(x, y))
    }

    /// `keyboard`: the on-screen keyboard is up, and Back will hide it (the triangle points down meanwhile).
    pub fn draw(&self, c: &mut Canvas, pressed: Option<Button>, keyboard: bool, pal: &theme::Palette) {
        let mut l = CommandList::new();
        let _ = self.record(&mut l, pressed, keyboard, pal);
        render(&l, &NoImages, c);
    }

    /// [`draw`](Self::draw) recorded into a command list (see `metallium-draw`).
    pub fn record(&self, l: &mut CommandList, pressed: Option<Button>, keyboard: bool, pal: &theme::Palette) -> Result<(), Full> {
        let (bg, icon, pressed_bg) = bar_colours(pal);
        l.fill(d(self.bar), bg)?;
        for b in [Button::Back, Button::Home, Button::Recents] {
            let cell = self.cell(b);
            if pressed == Some(b) {
                l.fill_round(d(inflate(cell, -(cell.h / 8))), cell.h / 3, pressed_bg, 255)?;
            }
            let (cx, cy) = (cell.x + cell.w / 2, cell.y + cell.h / 2);
            let r = (self.bar.h / 5).max(7);
            match b {
                Button::Back => {
                    let poly = if keyboard {
                        [p(cx - r, cy - r * 2 / 3), p(cx + r, cy - r * 2 / 3), p(cx, cy + r)]
                    } else {
                        [p(cx + r * 2 / 3, cy - r), p(cx + r * 2 / 3, cy + r), p(cx - r, cy)]
                    };
                    l.poly(&poly, icon, 255)?;
                }
                Button::Home => l.disc(p(cx, cy), r * 9 / 10 * 16, icon, 255)?,
                Button::Recents => {
                    let sq = Rect::new(cx - r, cy - r, 2 * r, 2 * r);
                    l.fill_round(d(sq), r / 4, icon, 255)?;
                }
            }
        }
        Ok(())
    }
}

/// One card of the recents view: the page's picture, the line above it with the program's name, and the cross at the end of that line.
pub struct Card {
    pub card: Rect,
    pub label: Rect,
    pub close: Rect,
}

/// How the recents view is laid out: a row of cards, one in the middle and the next ones beside it, scrolled sideways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub area: Rect,
    /// A card's size, the gap between cards, and the height of the name line above each.
    pub w: i32,
    pub h: i32,
    pub gap: i32,
    pub label_h: i32,
    /// The top of the name lines.
    pub top: i32,
    /// "CLOSE ALL" at the bottom.
    pub close_all: Rect,
}

impl Strip {
    /// The layout for `area` with name lines `label_h` tall. Each card is the shape of the page it shows (the area's): about two thirds of the width on a
    /// tall screen, a third on a wide one, never taller than there is room for.
    pub fn new(area: Rect, label_h: i32) -> Strip {
        let gap = (area.w / 28).max(12);
        let close_h = label_h.max(44);
        let room = area.h - label_h - close_h - 2 * gap;
        let mut w = if area.h > area.w { area.w * 64 / 100 } else { area.w * 36 / 100 };
        let mut h = w * area.h / area.w.max(1);
        if h > room {
            h = room.max(1);
            w = h * area.w / area.h.max(1);
        }
        let block = label_h + h;
        let top = area.y + (area.h - close_h - block) / 2;
        let close_all = Rect::new(area.x + area.w / 4, area.bottom() - close_h - gap / 2, area.w / 2, close_h);
        Strip { area, w: w.max(1), h, gap, label_h, top, close_all }
    }

    /// How far the row can scroll: until the last card is in the middle.
    pub fn max_scroll(&self, n: usize) -> i32 {
        (n as i32 - 1).max(0) * (self.w + self.gap)
    }

    /// The scroll that puts the card nearest the middle exactly there.
    pub fn snap(&self, scroll: i32, n: usize) -> i32 {
        let step = self.w + self.gap;
        ((scroll + step / 2).div_euclid(step) * step).clamp(0, self.max_scroll(n))
    }

    /// The `n` cards, newest first, scrolled `scroll` pixels to the left.
    pub fn cards(&self, n: usize, scroll: i32) -> Vec<Card> {
        let x0 = self.area.x + (self.area.w - self.w) / 2 - scroll.clamp(0, self.max_scroll(n));
        (0..n as i32)
            .map(|i| {
                let x = x0 + i * (self.w + self.gap);
                let label = Rect::new(x, self.top, self.w, self.label_h);
                Card { card: Rect::new(x, self.top + self.label_h, self.w, self.h), close: Rect::new(label.right() - self.label_h, label.y, self.label_h, self.label_h), label }
            })
            .collect()
    }
}

/// A page's picture for its card: `w` x `h` pixels (the card's size when it was taken).
pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// What one card shows: the program's name and colour, and its picture if there is one.
pub struct Entry<'a> {
    pub title: &'a str,
    pub colour: u32,
    pub thumb: Option<&'a Thumb>,
}

/// Draw the recents view laid out by `strip`, scrolled `scroll`: the running pages, newest first. `lift` is a card being dragged up (its index and how far,
/// pixels): it follows the finger and fades.
pub fn draw_recents(c: &mut Canvas, strip: &Strip, entries: &[Entry<'_>], scroll: i32, lift: Option<(usize, i32)>, f: &eclipse_ui::fonts::Fonts, pal: &theme::Palette) {
    let area = strip.area;
    c.fill(g(area), pal.background);
    if entries.is_empty() {
        let t = "No programs are running";
        c.label(area.x + (area.w - f.body.width(t)) / 2, area.y + (area.h - f.body.line_height()) / 2, f.body, pal.subtle, 255, t);
        return;
    }
    for (i, (card, e)) in strip.cards(entries.len(), scroll).iter().zip(entries).enumerate() {
        if card.card.right() < area.x || card.card.x > area.right() {
            continue;
        }
        let up = match lift {
            Some((k, up)) if k == i => up,
            _ => 0,
        };
        let fade = (255 - up * 255 / (2 * strip.h.max(1))).clamp(60, 255) as u32;
        let (l, k, x) = (card.label, card.card, card.close);
        let (l, k, x) = (Rect::new(l.x, l.y - up, l.w, l.h), Rect::new(k.x, k.y - up, k.w, k.h), Rect::new(x.x, x.y - up, x.w, x.h));
        // the name line: the program's colour as a small square with its initial, its name, and the cross
        let sq = (l.h * 3 / 5).max(16);
        let sr = G::new(l.x, l.y + (l.h - sq) / 2, sq, sq);
        c.fill_blend(sr, e.colour, fade);
        let initial: alloc::string::String = e.title.chars().take(1).collect();
        c.label_centered(sr, f.small, theme::ON_ACCENT, fade, &initial);
        let tx = sr.right() + 10;
        let n = f.body.fit(e.title, (x.x - tx - 4).max(0));
        let shown: alloc::string::String = e.title.chars().take(n).collect();
        c.label(tx, l.y + (l.h - f.body.line_height()) / 2, f.body, pal.foreground, fade, &shown);
        let (cx, cy, r) = (x.x + x.w / 2, x.y + x.h / 2, (x.w / 6).max(5));
        for (a, b) in [((cx - r, cy - r), (cx + r, cy + r)), ((cx - r, cy + r), (cx + r, cy - r))] {
            c.line(p(a.0, a.1), p(b.0, b.1), 2 * 16 + 8, pal.foreground, fade);
        }
        // the picture, or the program's colour where there is none
        match e.thumb.filter(|t| t.w == k.w as usize && t.h == k.h as usize) {
            Some(t) if fade == 255 => c.blit(&t.px, t.w as i32, t.h as i32, t.w as i32, k.x, k.y),
            Some(t) => {
                c.blit(&t.px, t.w as i32, t.h as i32, t.w as i32, k.x, k.y);
                c.fill_blend(g(k), pal.background, 255 - fade);
            }
            None => {
                c.fill_blend(g(k), pal.panel, fade);
                c.label_centered(g(k), f.title, pal.subtle, fade, e.title);
            }
        }
        // a hairline, so a page the colour of the background still has an edge
        for r in [G::new(k.x, k.y, k.w, 1), G::new(k.x, k.bottom() - 1, k.w, 1), G::new(k.x, k.y, 1, k.h), G::new(k.right() - 1, k.y, 1, k.h)] {
            c.fill(r, pal.line);
        }
    }
    if entries.len() > 1 {
        let t = "CLOSE ALL";
        let r = strip.close_all;
        c.label(r.x + (r.w - f.small.width(t)) / 2, r.y + (r.h - f.small.line_height()) / 2, f.small, pal.foreground, 255, t);
    }
}

#[cfg(test)]
mod draw_tests {
    use super::*;

    /// The bar in every state on a canvas, hashed: taken from the code that drew straight on the canvas, before the bar was recorded into a command list.
    #[test]
    fn drawing_the_bar_is_pixel_for_pixel_what_it_was() {
        let mut all = Vec::new();
        for (w, h) in [(360, 640), (1080, 2340), (200, 90)] {
            let nav = Nav::new(w, h);
            for pal in [theme::Palette::DARK, theme::Palette::LIGHT] {
                for pressed in [None, Some(Button::Back), Some(Button::Home), Some(Button::Recents)] {
                    for kbd in [false, true] {
                        let mut px = alloc::vec![0x404040u32; (w * h) as usize];
                        nav.draw(&mut Canvas::new(&mut px, w, h, w), pressed, kbd, &pal);
                        all.extend(px);
                    }
                }
            }
        }
        assert_eq!(all.iter().fold(0xcbf29ce484222325u64, |h, &p| (h ^ p as u64).wrapping_mul(0x100000001b3)), 7110110146433160155);
    }
}
