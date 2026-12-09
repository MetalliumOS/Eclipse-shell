//! The shell's state and drawing: a panorama of two pages (the start screen of tiles, the app list), swiped with a finger or dragged with a mouse. The start screen and
//! the list scroll down; every size comes from `eclipse_ui::metrics::Metrics`, so the same code lays out a phone, a tablet and a monitor.
//! No system calls: the boot crate feeds it pointer events and the time, starts programs, and presents the pixels. Host-tested.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::fonts::Fonts;
use eclipse_ui::theme::{Palette, ACCENTS, ON_ACCENT};
use eclipse_ui::tile::{self, Cell, TileSize};
use metallium_gfx::{Canvas, Rect};
use metallium_input::{Fx, Gesture, Phase, Pointer, Recognizer};

/// A tile: its name, size and colour, and the program it starts (a program manager id), if it has one yet.
pub struct App {
    pub name: &'static str,
    pub tile: TileSize,
    pub accent: usize,
    pub program: Option<&'static str>,
    /// Which of the program's abilities the tile starts (a program may have a background ability of its own before its page).
    pub ability: usize,
}

pub const APPS: &[App] = &[
    App { name: "Terminal", tile: TileSize::Wide, accent: 0, program: Some("terminal"), ability: 0 },
    App { name: "Welcome", tile: TileSize::Medium, accent: 3, program: Some("welcome"), ability: 0 },
    App { name: "Settings", tile: TileSize::Medium, accent: 4, program: Some("settings"), ability: 1 },
    App { name: "Files", tile: TileSize::Medium, accent: 6, program: Some("files"), ability: 0 },
    App { name: "Network", tile: TileSize::Small, accent: 2, program: None, ability: 0 },
    App { name: "Clock", tile: TileSize::Small, accent: 1, program: None, ability: 0 },
    App { name: "Store", tile: TileSize::Medium, accent: 5, program: None, ability: 0 },
    App { name: "Notes", tile: TileSize::Small, accent: 7, program: None, ability: 0 },
    App { name: "Photos", tile: TileSize::Wide, accent: 2, program: None, ability: 0 },
    App { name: "Music", tile: TileSize::Medium, accent: 4, program: None, ability: 0 },
];

/// The accent index of tile `i`.
pub fn accent(i: usize) -> usize {
    APPS[i].accent
}

/// What a touch asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(usize),
    /// End this session (asked twice: the first tap arms it).
    Logout,
    /// Leave this session running and go to another login.
    SwitchUser,
    /// Switch the machine off (asked twice).
    Shutdown,
    /// Restart into the boot loader (fastboot) where the machine has one (asked twice).
    Bootloader,
}

/// The session buttons along the bottom of the app list, left to right.
pub const SESSION_BUTTONS: [(&str, Action); 4] = [("Log out", Action::Logout), ("Switch user", Action::SwitchUser), ("Shut down", Action::Shutdown), ("Boot loader", Action::Bootloader)];

/// How long the first tap on Log out or Shut down stays armed (ms).
const ARM_MS: u32 = 3000;

/// How long a status line stays (ms).
const TOAST_MS: u32 = 3500;

pub struct Shell {
    m: Metrics,
    /// The two pages side by side: horizontal, snapping to a page.
    pan: Scroller,
    /// The start screen and the app list each scroll down.
    start: Scroller,
    list: Scroller,
    rec: Recognizer,
    /// Which way the current drag goes, decided by its first move: true = across (pages), false = down (scrolling). A diagonal flick does not move both.
    axis: Option<bool>,
    cells: Vec<Cell>,
    grid_rows: i32,
    running: Vec<bool>,
    toast: Option<(String, u32)>,
    /// The user's accent colour (an index into the palette).
    accent_index: usize,
    /// The device name, shown in the footer of the start screen.
    name: String,
    /// A session button tapped once, waiting for the second tap, and when it lapses.
    armed: Option<(Action, u32)>,
    /// The user's colours and text size.
    pal: Palette,
    text_size: u32,
    /// The time, shown at the right of the footer of the start screen (none where the machine does not know it).
    clock: Option<String>,
}

pub use eclipse_ui::time::clock_text;

impl Shell {
    pub fn new(w: i32, h: i32) -> Shell {
        let m = Metrics::for_screen(w, h);
        let sizes: Vec<TileSize> = APPS.iter().map(|a| a.tile).collect();
        let mut cells = alloc::vec![Cell { col: 0, row: 0 }; sizes.len()];
        let grid_rows = tile::pack_rows(m.cols, &sizes, &mut cells);
        let pitch = m.unit + m.gutter;
        Shell {
            pan: Scroller::new(2 * m.w, m.w, m.w),
            start: Scroller::new(m.top + grid_rows * pitch + m.bottom, m.h, 0),
            list: Scroller::new(m.top + APPS.len() as i32 * m.row + m.bottom + m.row, m.h, 0),
            rec: Recognizer::new(),
            axis: None,
            cells,
            grid_rows,
            running: alloc::vec![false; APPS.len()],
            toast: None,
            accent_index: 0,
            name: String::from("metallium"),
            armed: None,
            pal: Palette::DARK,
            text_size: 0,
            clock: None,
            m,
        }
    }

    pub fn metrics(&self) -> &Metrics {
        &self.m
    }

    /// 0 = the start screen, 1 = the app list (the one the panorama is nearest to).
    pub fn page(&self) -> usize {
        (-self.pan.pos + 128 * self.m.w) as usize / (256 * self.m.w as usize)
    }

    pub fn animating(&self) -> bool {
        self.pan.moving() || self.start.moving() || self.list.moving() || self.toast.is_some()
    }

    /// Switch page with the keyboard (Tab).
    pub fn flip(&mut self, now: u32) {
        let v = if self.page() == 0 { -2500 } else { 2500 };
        self.pan.release(v, now);
    }

    /// The program a tile starts.
    pub fn program(&self, i: usize) -> Option<&'static str> {
        APPS[i].program
    }

    /// The ability of tile `i`'s program that the tile starts.
    pub fn ability(&self, i: usize) -> usize {
        APPS[i].ability
    }

    /// The user's accent colour changed.
    pub fn set_accent(&mut self, index: usize) {
        self.accent_index = index % ACCENTS.len();
    }

    /// The user's colours (theme, contrast) and text size changed.
    pub fn set_look(&mut self, pal: Palette, text_size: u32) {
        self.pal = pal;
        self.text_size = text_size;
    }

    /// The clock's text (`None`: no clock). Returns whether it changed.
    pub fn set_clock(&mut self, text: Option<String>) -> bool {
        let changed = self.clock != text;
        self.clock = text;
        changed
    }

    /// The faces the shell draws with, at the user's text size.
    pub fn fonts(&self) -> Fonts {
        Fonts::sized(&self.m, self.text_size)
    }

    pub fn palette(&self) -> Palette {
        self.pal
    }

    /// The device name changed.
    pub fn set_name(&mut self, name: &str) {
        self.name = String::from(name);
    }

    /// The tile that starts program `id`, or the tile named `name`.
    pub fn tile_of_program(id: &str) -> Option<usize> {
        APPS.iter().position(|a| a.program == Some(id))
    }
    pub fn tile_named(name: &str) -> Option<usize> {
        APPS.iter().position(|a| a.name == name)
    }

    /// Where the middle of tile `i` is on the screen now.
    pub fn tile_center(&self, i: usize) -> (i32, i32) {
        let r = self.tile_rect(i, self.pan.pixel());
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// A tile shows that its program has a page (or has not any more).
    pub fn set_running(&mut self, i: usize, on: bool) {
        self.running[i] = on;
    }

    /// Say something at the bottom of the screen for a moment.
    pub fn toast(&mut self, text: String, now: u32) {
        self.toast = Some((text, now + TOAST_MS));
    }

    /// The boot crate reports what happened to a launch: the tile shows it runs, and the user is told either way.
    pub fn launched(&mut self, i: usize, ok: bool, text: String, now: u32) {
        self.running[i] = ok;
        self.toast(text, now);
    }

    /// A pointer event. Returns an action if it was a tap on a tile or a list row.
    pub fn pointer(&mut self, p: &Pointer, now: u32) -> Option<Action> {
        if p.phase == Phase::Down {
            self.axis = None;
        }
        match self.rec.event(p)? {
            Gesture::Pan { dx, dy, .. } => {
                let across = *self.axis.get_or_insert(dx.abs() >= dy.abs());
                if across {
                    self.pan.drag(dx.0, now);
                } else if self.page() == 0 {
                    self.start.drag(dy.0, now);
                } else {
                    self.list.drag(dy.0, now);
                }
                None
            }
            Gesture::PanEnd { vx, vy } => {
                match self.axis.take() {
                    Some(true) => self.pan.release(vx, now),
                    Some(false) if self.page() == 0 => self.start.release(vy, now),
                    Some(false) => self.list.release(vy, now),
                    None => {}
                }
                None
            }
            Gesture::Tap { x, y } => {
                let action = self.tap(x.round(), y.round())?;
                if !matches!(action, Action::Logout | Action::Shutdown | Action::Bootloader) {
                    self.armed = None;
                    return Some(action);
                }
                // the first tap arms the button, the second (within a few seconds) does it
                if matches!(self.armed, Some((a, until)) if a == action && now < until) {
                    self.armed = None;
                    Some(action)
                } else {
                    self.armed = Some((action, now + ARM_MS));
                    None
                }
            }
            _ => None,
        }
    }

    /// Advance the animations. Returns true while the screen changes.
    pub fn tick(&mut self, now: u32) -> bool {
        let moved = [self.pan.tick(now), self.start.tick(now), self.list.tick(now)].contains(&true);
        let gone = matches!(&self.toast, Some((_, until)) if now >= *until);
        if gone {
            self.toast = None;
        }
        let lapsed = matches!(self.armed, Some((_, until)) if now >= until);
        if lapsed {
            self.armed = None;
        }
        moved || gone || lapsed
    }

    fn tap(&self, x: i32, y: i32) -> Option<Action> {
        let ox = self.pan.pixel();
        match self.page() {
            0 => (0..APPS.len()).find(|&i| self.tile_rect(i, ox).contains(x, y)).map(Action::Launch),
            _ => {
                if let Some(i) = self.button_at(x, y, ox) {
                    return Some(SESSION_BUTTONS[i].1);
                }
                let row = (y - self.m.top - self.list.pixel()).div_euclid(self.m.row);
                let on_list = (0..APPS.len() as i32).contains(&row) && y >= self.m.top && y < self.bar().y && x >= self.m.w + ox + self.m.margin;
                on_list.then_some(Action::Launch(row as usize))
            }
        }
    }

    /// The strip of session buttons, pinned above the footer of the app list page.
    fn bar(&self) -> Rect {
        Rect::new(0, self.m.h - self.m.bottom - self.m.row, self.m.w, self.m.row)
    }

    fn button_rect(&self, i: usize, ox: i32) -> Rect {
        let b = self.bar();
        let w = b.w / SESSION_BUTTONS.len() as i32;
        Rect::new(b.x + self.m.w + ox + i as i32 * w, b.y, w, b.h)
    }

    /// The middle of session button `i` while the list page is showing.
    pub fn button_center(&self, i: usize) -> (i32, i32) {
        let r = self.button_rect(i, -self.m.w);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    fn button_at(&self, x: i32, y: i32, ox: i32) -> Option<usize> {
        (0..SESSION_BUTTONS.len()).find(|&i| self.button_rect(i, ox).contains(x, y))
    }

    fn tile_rect(&self, i: usize, ox: i32) -> Rect {
        let m = &self.m;
        let (x, y, w, h) = tile::rect(self.cells[i], APPS[i].tile, m.unit, m.gutter);
        Rect::new(m.margin + x + ox, m.top + y + self.start.pixel(), w, h)
    }

    pub fn draw(&self, c: &mut Canvas) {
        let m = &self.m;
        let f = self.fonts();
        let pal = self.pal;
        c.fill(c.bounds(), pal.background);
        let ox = self.pan.pixel();
        // the start screen
        for (i, app) in APPS.iter().enumerate() {
            let r = self.tile_rect(i, ox);
            if r.right() < 0 || r.x > m.w || r.bottom() < 0 || r.y > m.h {
                continue;
            }
            c.fill(r, ACCENTS[app.accent % ACCENTS.len()]);
            let face = if app.tile == TileSize::Small { f.small } else { f.body };
            c.label(r.x + m.gutter + 4, r.bottom() - face.line_height() - m.gutter, face, ON_ACCENT, 255, app.name);
        }
        // the app list: a page to the right
        let lx = m.w + ox;
        if lx < m.w {
            let oy = self.list.pixel();
            let icon = m.row - 16;
            for (i, app) in APPS.iter().enumerate() {
                let y = m.top + oy + i as i32 * m.row;
                if y < m.top - m.row || y > m.h {
                    continue;
                }
                c.fill(Rect::new(m.margin + lx, y + 8, icon, icon), ACCENTS[app.accent % ACCENTS.len()]);
                eclipse_ui::fonts::text_at(c, m.margin + lx + icon + m.margin / 2, y + m.row / 2, f.title, pal.foreground, app.name);
            }
        }
        // the session buttons, pinned at the bottom of the list page: the first tap on Log out or Shut down arms it
        if lx < m.w {
            let b = self.bar();
            c.fill(Rect::new(lx, b.y, b.w, b.h), pal.background);
            c.fill(Rect::new(lx, b.y, b.w, 1), pal.line);
            for (i, (label, action)) in SESSION_BUTTONS.iter().enumerate() {
                let r = self.button_rect(i, ox);
                let armed = matches!(self.armed, Some((a, _)) if a == *action);
                if armed {
                    c.fill(Rect::new(r.x + 4, r.y + 6, r.w - 8, r.h - 12), ACCENTS[self.accent_index]);
                }
                let text = if armed { "Tap again" } else { *label };
                // (the buttons share the width four ways: at a large text size the normal face keeps the labels inside them)
                let face = if f.body.width(text) + 8 > r.w { Fonts::for_metrics(m).body } else { f.body };
                let tw = face.width(text);
                eclipse_ui::fonts::text_at(c, r.x + (r.w - tw) / 2, r.y + r.h / 2, face, if armed { ON_ACCENT } else { pal.foreground }, text);
            }
        }
        // the footer: a strip the tiles scroll under, with the page dots
        c.fill(Rect::new(0, m.h - m.bottom, m.w, m.bottom), pal.background);
        for k in 0..2 {
            let on = k == self.page();
            let d = (m.bottom / 5).max(6);
            c.fill(Rect::new(m.w / 2 - d * 3 / 2 + k as i32 * d * 2, m.h - m.bottom / 2 - d / 2, d, d), if on { ACCENTS[self.accent_index] } else { pal.line });
        }
        // the device name, in the accent colour, at the left of the footer (only on the start screen: it slides away with the page)
        if ox > -m.w / 2 && !self.name.is_empty() {
            let max = m.w / 2 - d_half(m) - m.margin;
            let n = f.small.fit(&self.name, max.max(0));
            let shown: String = self.name.chars().take(n).collect();
            eclipse_ui::fonts::text_at(c, m.margin + ox, m.h - m.bottom / 2, f.small, ACCENTS[self.accent_index], &shown);
        }
        // the clock, at the right of the footer (also only on the start screen)
        if let Some(t) = self.clock.as_deref().filter(|_| ox > -m.w / 2) {
            let tw = f.small.width(t);
            if tw <= m.w / 2 - d_half(m) - m.margin {
                eclipse_ui::fonts::text_at(c, m.w - m.margin - tw + ox, m.h - m.bottom / 2, f.small, pal.foreground, t);
            }
        }
        // the status line
        if let Some((text, _)) = &self.toast {
            let h = f.body.line_height() + 2 * m.gutter + 8;
            let r = Rect::new(0, m.h - m.bottom - h, m.w, h);
            c.fill(r, pal.panel);
            eclipse_ui::fonts::text_at(c, m.margin, r.y + h / 2, f.body, pal.foreground, text);
        }
    }

    pub fn grid_rows(&self) -> i32 {
        self.grid_rows
    }
}

/// A pointer event for the recogniser from the boot crate's decoded input.
/// Half the width of the page dots, so the device name stops short of them.
fn d_half(m: &Metrics) -> i32 {
    (m.bottom / 5).max(6) * 3 / 2
}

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
