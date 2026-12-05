//! The navigation bar (Back triangle, Home dot, Recents square) and the recents view.
use alloc::vec::Vec;
use eclipse_ui::theme::{self, ACCENTS};
use eclipse_server::Rect;
use metallium_gfx::{Canvas, Rect as G};

fn g(r: Rect) -> G {
    G::new(r.x, r.y, r.w, r.h)
}

fn inflate(r: Rect, d: i32) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d)
}

/// A point in sixteenths of a pixel, which is what the canvas's polygon, line and disc take.
fn p(x: i32, y: i32) -> (i32, i32) {
    (x * 16, y * 16)
}

pub const BAR_BG: u32 = 0x000000;
const ICON: u32 = 0xE6E6E6;
const PRESSED: u32 = 0x3A3A3A;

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
    pub fn draw(&self, c: &mut Canvas, pressed: Option<Button>, keyboard: bool) {
        c.fill(g(self.bar), BAR_BG);
        for b in [Button::Back, Button::Home, Button::Recents] {
            let cell = self.cell(b);
            if pressed == Some(b) {
                c.fill_round(g(inflate(cell, -(cell.h / 8))), cell.h / 3, PRESSED, 255);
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
                    c.fill_poly(&poly, ICON, 255);
                }
                Button::Home => c.fill_disc(p(cx, cy), r * 9 / 10 * 16, ICON, 255),
                Button::Recents => {
                    let sq = Rect::new(cx - r, cy - r, 2 * r, 2 * r);
                    c.fill_round(g(sq), r / 4, ICON, 255);
                }
            }
        }
    }
}

/// One card of the recents view.
pub struct Card {
    pub card: Rect,
    pub close: Rect,
}

/// Lay out `n` cards in the area `area`: a grid, two columns on a tall screen and three on a wide one, each card the shape of the page it shows (the area's), so the preview is the whole page.
pub fn cards(area: Rect, n: usize) -> Vec<Card> {
    let cols = if area.w > area.h { 3 } else { 2 } as i32;
    let margin = (area.w / 24).max(12);
    let top = (area.w / 24).max(12);
    let w = (area.w - margin * (cols + 1)) / cols;
    let h = (w * area.h / area.w.max(1)).max(1);
    (0..n as i32)
        .map(|i| {
            let (col, row) = (i % cols, i / cols);
            let card = Rect::new(area.x + margin + col * (w + margin), area.y + top + row * (h + margin), w, h);
            let s = (w / 6).max(28);
            Card { card, close: Rect::new(card.right() - s, card.y, s, s) }
        })
        .collect()
}

/// A page's picture for its card: `w` x `h` pixels (the card's size when it was taken).
pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// Draw the recents view: the running pages, newest first, as cards (a small picture of the page, its title along the bottom).
/// `lift` is a card being dragged up: its index and how far (pixels); it follows the finger.
pub fn draw_recents(c: &mut Canvas, area: Rect, titles: &[&str], thumbs: &[Option<&Thumb>], lift: Option<(usize, i32)>, f: &eclipse_ui::fonts::Fonts) {
    c.fill(g(area), theme::BACKGROUND);
    if titles.is_empty() {
        c.label(area.w / 24 + 12, (area.w / 24).max(12), f.body, theme::SUBTLE, 255, "No pages are running.");
        return;
    }
    for (i, (card, t)) in cards(area, titles.len()).iter().zip(titles).enumerate() {
        let up = match lift {
            Some((k, up)) if k == i => up,
            _ => 0,
        };
        let (k, x) = (card.card, card.close);
        let card = &Card { card: Rect::new(k.x, k.y - up, k.w, k.h), close: Rect::new(x.x, x.y - up, x.w, x.h) };
        let k = card.card;
        c.fill(g(k), ACCENTS[(i * 3 + 1) % ACCENTS.len()]);
        let thumb = thumbs.get(i).copied().flatten().filter(|t| t.w == k.w as usize && t.h == k.h as usize);
        if let Some(t) = thumb {
            c.blit(&t.px, t.w as i32, t.h as i32, t.w as i32, k.x, k.y);
            // the title on a dark band so it reads over any picture
            let band = f.body.line_height() + 16;
            c.fill_blend(G::new(k.x, k.bottom() - band, k.w, band), 0x000000, 170);
        }
        // an outline in the card's colour, so a dark page still has an edge
        let ink = ACCENTS[(i * 3 + 1) % ACCENTS.len()];
        for r in [G::new(k.x, k.y, k.w, 2), G::new(k.x, k.bottom() - 2, k.w, 2), G::new(k.x, k.y, 2, k.h), G::new(k.right() - 2, k.y, 2, k.h)] {
            c.fill(r, ink);
        }
        c.label(k.x + 12, k.bottom() - f.body.line_height() - 8, f.body, theme::FOREGROUND, 255, t);
        let x = card.close;
        let (cx, cy, r) = (x.x + x.w / 2, x.y + x.h / 2, x.w / 5);
        for (a, b) in [((cx - r, cy - r), (cx + r, cy + r)), ((cx - r, cy + r), (cx + r, cy - r))] {
            c.line(p(a.0, a.1), p(b.0, b.1), 3 * 16, theme::FOREGROUND, 255);
        }
    }
}
