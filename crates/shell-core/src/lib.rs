//! The shell's state and drawing: a panorama of two pages (the start screen of tiles, the app list), swiped with a finger or dragged with a mouse.
//! No system calls: the boot crate feeds it pointer events and the time, and presents the pixels. Host-tested.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::vec::Vec;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::{self, ACCENTS, GUTTER, MARGIN, TILE_UNIT, TITLE_SCALE};
use eclipse_ui::tile::{self, Cell, TileSize};
use metallium_gfx::{Canvas, Rect};
use metallium_input::{Fx, Gesture, Phase, Pointer, Recognizer};

/// A program the shell can start (for now a fixed list: the program manager's list comes next).
pub struct App {
    pub name: &'static str,
    pub tile: TileSize,
    pub accent: usize,
}

pub const APPS: &[App] = &[
    App { name: "Terminal", tile: TileSize::Wide, accent: 0 },
    App { name: "Files", tile: TileSize::Medium, accent: 3 },
    App { name: "Settings", tile: TileSize::Medium, accent: 4 },
    App { name: "Network", tile: TileSize::Small, accent: 6 },
    App { name: "Clock", tile: TileSize::Small, accent: 1 },
    App { name: "Store", tile: TileSize::Small, accent: 2 },
    App { name: "Notes", tile: TileSize::Small, accent: 5 },
    App { name: "Photos", tile: TileSize::Medium, accent: 7 },
    App { name: "Music", tile: TileSize::Medium, accent: 2 },
];

/// What a touch asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(usize),
}

const ROW_H: i32 = 64;
const LIST_TOP: i32 = 120;

pub struct Shell {
    w: i32,
    h: i32,
    pan: Scroller,
    list: Scroller,
    rec: Recognizer,
    /// Which axis the current drag took: decided by the first pan, so a diagonal flick does not move both.
    axis: Option<bool>,
    cells: Vec<Cell>,
    rows: i32,
}

impl Shell {
    pub fn new(w: i32, h: i32) -> Shell {
        let rows = ((h - LIST_TOP - MARGIN + GUTTER) / (TILE_UNIT + GUTTER)).clamp(2, 6) & !1; // an even count: mediums and wides sit flush
        let sizes: Vec<TileSize> = APPS.iter().map(|a| a.tile).collect();
        let mut cells = alloc::vec![Cell { col: 0, row: 0 }; sizes.len()];
        tile::pack(rows, &sizes, &mut cells);
        Shell {
            w,
            h,
            pan: Scroller::new(2 * w, w, w),
            list: Scroller::new(LIST_TOP + APPS.len() as i32 * ROW_H + MARGIN, h, 0),
            rec: Recognizer::new(),
            axis: None,
            cells,
            rows,
        }
    }

    /// 0 = the start screen, 1 = the app list (the one the panorama is nearest to).
    pub fn page(&self) -> usize {
        (-self.pan.pos + 128 * self.w) as usize / (256 * self.w as usize)
    }

    pub fn animating(&self) -> bool {
        self.pan.moving() || self.list.moving()
    }

    /// Switch page with the keyboard (Tab).
    pub fn flip(&mut self, now: u32) {
        let v = if self.page() == 0 { -2500 } else { 2500 };
        self.pan.release(v, now);
    }

    /// A pointer event. Returns an action if it was a tap on a tile or a list row.
    pub fn pointer(&mut self, p: &Pointer, now: u32) -> Option<Action> {
        if p.phase == Phase::Down {
            self.axis = None;
        }
        match self.rec.event(p)? {
            Gesture::Pan { dx, dy, .. } => {
                let horizontal = *self.axis.get_or_insert(dx.abs() >= dy.abs());
                if horizontal {
                    self.pan.drag(dx.0, now);
                } else if self.page() == 1 {
                    self.list.drag(dy.0, now);
                }
                None
            }
            Gesture::PanEnd { vx, vy } => {
                match self.axis.take() {
                    Some(true) => self.pan.release(vx, now),
                    Some(false) => self.list.release(vy, now),
                    None => {}
                }
                None
            }
            Gesture::Tap { x, y } => self.tap(x.round(), y.round()),
            _ => None,
        }
    }

    /// Advance the animations. Returns true while the screen changes.
    pub fn tick(&mut self, now: u32) -> bool {
        let a = self.pan.tick(now);
        let b = self.list.tick(now);
        a || b
    }

    fn tap(&self, x: i32, y: i32) -> Option<Action> {
        let ox = self.pan.pixel();
        match self.page() {
            0 => (0..APPS.len()).find(|&i| self.tile_rect(i, ox).contains(x, y)).map(Action::Launch),
            _ => {
                let row = (y - LIST_TOP - self.list.pixel()).div_euclid(ROW_H);
                ((0..APPS.len() as i32).contains(&row) && y >= LIST_TOP && x >= self.w + ox + MARGIN).then_some(Action::Launch(row as usize))
            }
        }
    }

    fn tile_rect(&self, i: usize, ox: i32) -> Rect {
        let (x, y, w, h) = tile::rect(self.cells[i], APPS[i].tile, TILE_UNIT, GUTTER);
        Rect::new(MARGIN + x + ox, LIST_TOP + y, w, h)
    }

    pub fn draw(&self, c: &mut Canvas) {
        c.fill(c.bounds(), theme::BACKGROUND);
        let ox = self.pan.pixel();
        // the start screen
        c.text(MARGIN + ox, 28, TITLE_SCALE, theme::FOREGROUND, 255, "start");
        for (i, app) in APPS.iter().enumerate() {
            let r = self.tile_rect(i, ox);
            if r.right() < 0 || r.x > self.w {
                continue;
            }
            c.fill(r, ACCENTS[app.accent % ACCENTS.len()]);
            c.text(r.x + 10, r.bottom() - 26, 1, theme::FOREGROUND, 255, app.name);
        }
        // the app list: a page to the right
        let lx = self.w + ox;
        if lx < self.w {
            c.text(MARGIN + lx, 28, TITLE_SCALE, theme::FOREGROUND, 255, "apps");
            let oy = self.list.pixel();
            for (i, app) in APPS.iter().enumerate() {
                let y = LIST_TOP + oy + i as i32 * ROW_H;
                if y < LIST_TOP - ROW_H || y > self.h {
                    continue;
                }
                let r = Rect::new(MARGIN + lx, y + 8, 44, 44);
                c.fill(r, ACCENTS[app.accent % ACCENTS.len()]);
                c.text(MARGIN + lx + 64, y + 22, 2, theme::FOREGROUND, 255, app.name);
            }
        }
        // the page dots
        for k in 0..2 {
            let on = k == self.page();
            c.fill(Rect::new(self.w / 2 - 14 + k as i32 * 20, self.h - 18, 8, 8), if on { theme::FOREGROUND } else { 0x404040 });
        }
    }

    pub fn rows(&self) -> i32 {
        self.rows
    }
}

/// A pointer event for the recogniser from the boot crate's decoded input.
pub fn pointer(x: i32, y: i32, phase: Phase, now: u32) -> Pointer {
    let down = matches!(phase, Phase::Down | Phase::Move);
    Pointer {
        id: 0,
        kind: metallium_input::PointerKind::Mouse,
        phase,
        x: Fx::from_int(x),
        y: Fx::from_int(y),
        buttons: if down { 1 } else { 0 },
        button: if matches!(phase, Phase::Down | Phase::Up) { 1 } else { 0 },
        pressure: if down { 255 } else { 0 },
        time: now,
    }
}

#[cfg(test)]
mod tests;
