//! The shell's state and drawing: a panorama of two pages, the start screen of tiles and the list of every program, swiped with a finger or dragged with a mouse.
//! Both scroll down. A status bar runs across the top of the screen (the device name and the time); a tap or a pull down on it opens the action center (`center`),
//! where the session's actions are (Settings, Switch user, Log out, Shut down, Boot loader). Every size comes from `eclipse_ui::metrics::Metrics`, so the same code
//! lays out a phone, a tablet and a monitor.
//! No system calls: the boot crate feeds it pointer events and the time, starts programs, and presents the pixels. Host-tested.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod center;

use alloc::string::String;
use alloc::vec::Vec;
use eclipse_ui::fonts::Fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::metro;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::{Palette, ACCENTS, ON_ACCENT};
use eclipse_ui::tile::{self, Cell, TileSize};
use eclipse_ui::metro::face_of;
use metallium_draw::{CommandList, Full, NoImages};
use metallium_draw_soft::render;
use metallium_gfx::typeface::Face;
use metallium_gfx::{Canvas, Rect};
use metallium_input::{Fx, Gesture, Phase, Pointer, Recognizer};

pub use eclipse_ui::time::clock_text;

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
];

/// The accent index of tile `i`.
pub fn accent(i: usize) -> usize {
    APPS[i].accent
}

/// What a touch asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(usize),
    /// Open the Settings program (from the action center).
    OpenSettings,
    /// End this session (asked twice).
    Logout,
    /// Leave this session running and go to another login.
    SwitchUser,
    /// Switch the machine off (asked twice).
    Shutdown,
    /// Restart into the boot loader (fastboot) where the machine has one (asked twice).
    Bootloader,
}

/// How long a status line stays (ms).
const TOAST_MS: u32 = 3500;

pub struct Shell {
    m: Metrics,
    /// Room kept at the top for the status bar (pixels); the content starts below it.
    inset: i32,
    /// The two pages side by side: horizontal, snapping to a page.
    pan: Scroller,
    /// The start screen and the program list each scroll down.
    start: Scroller,
    list: Scroller,
    rec: Recognizer,
    /// Which way the current drag goes, decided by its first move: true = across (pages), false = down (scrolling). A diagonal flick does not move both.
    axis: Option<bool>,
    cells: Vec<Cell>,
    grid_rows: i32,
    /// The tiles in the order of the program list (by name).
    order: Vec<usize>,
    running: Vec<bool>,
    toast: Option<(String, u32)>,
    /// The user's accent colour (an index into the palette).
    accent_index: usize,
    /// The user's colours and text size.
    pal: Palette,
    text_size: u32,
}

impl Shell {
    pub fn new(w: i32, h: i32) -> Shell {
        Shell::with_inset(w, h, 0)
    }

    /// A shell for an area `w` x `h` whose top `inset` pixels are covered (by the status bar).
    pub fn with_inset(w: i32, h: i32, inset: i32) -> Shell {
        let m = Metrics::for_screen(w, h);
        let sizes: Vec<TileSize> = APPS.iter().map(|a| a.tile).collect();
        let mut cells = alloc::vec![Cell { col: 0, row: 0 }; sizes.len()];
        let grid_rows = tile::pack_rows(m.cols, &sizes, &mut cells);
        let mut order: Vec<usize> = (0..APPS.len()).collect();
        order.sort_by_key(|&i| APPS[i].name);
        let mut s = Shell {
            pan: Scroller::new(2 * m.w, m.w, m.w),
            start: Scroller::new(0, m.h, 0),
            list: Scroller::new(0, m.h, 0),
            rec: Recognizer::new(),
            axis: None,
            cells,
            grid_rows,
            order,
            running: alloc::vec![false; APPS.len()],
            toast: None,
            accent_index: 0,
            pal: Palette::DARK,
            text_size: 0,
            inset,
            m,
        };
        s.fit();
        s
    }

    /// The scrollers' content heights for the current layout.
    fn fit(&mut self) {
        let start = self.arrow(0).bottom() - self.start.pixel() + self.m.bottom;
        let list = self.list_top() + APPS.len() as i32 * self.row_h() + self.m.bottom;
        self.start.set_content(start, self.m.h);
        self.list.set_content(list, self.m.h);
    }

    pub fn metrics(&self) -> &Metrics {
        &self.m
    }

    /// Where content starts: below the status bar, with the page's margin.
    fn top(&self) -> i32 {
        self.inset + self.m.top
    }

    /// 0 = the start screen, 1 = the program list (the one the panorama is nearest to).
    pub fn page(&self) -> usize {
        (-self.pan.pos + 128 * self.m.w) as usize / (256 * self.m.w as usize)
    }

    pub fn animating(&self) -> bool {
        self.pan.moving() || self.start.moving() || self.list.moving() || self.toast.is_some()
    }

    /// Switch page (Tab, Back on the list, the arrow under the tiles).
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
        self.fit();
    }

    /// The status bar's height changed (the text size): the content moves down or up to stay below it.
    pub fn set_inset(&mut self, inset: i32) {
        self.inset = inset;
        self.fit();
    }

    /// The faces the shell draws with, at the user's text size.
    pub fn fonts(&self) -> Fonts {
        Fonts::sized(&self.m, self.text_size)
    }

    pub fn palette(&self) -> Palette {
        self.pal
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
                let (x, y) = (x.round(), y.round());
                if self.page() == 0 && self.arrow(self.pan.pixel()).inflate(8).contains(x, y) {
                    self.flip(now);
                    return None;
                }
                self.tap(x, y)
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
        moved || gone
    }

    fn tap(&self, x: i32, y: i32) -> Option<Action> {
        let ox = self.pan.pixel();
        match self.page() {
            0 => (0..APPS.len()).find(|&i| self.tile_rect(i, ox).contains(x, y)).map(Action::Launch),
            _ => (0..APPS.len()).find(|&k| self.row_rect(k, ox).contains(x, y)).map(|k| Action::Launch(self.order[k])),
        }
    }

    fn tile_rect(&self, i: usize, ox: i32) -> Rect {
        let m = &self.m;
        let (x, y, w, h) = tile::rect(self.cells[i], APPS[i].tile, m.unit, m.gutter);
        Rect::new(m.margin + x + ox, self.top() + y + self.start.pixel(), w, h)
    }

    /// The "all programs" button under the tiles: a ring with an arrow, at the right.
    fn arrow(&self, ox: i32) -> Rect {
        let m = &self.m;
        let d = (m.unit * 2 / 5).clamp(40, 64);
        let y = self.top() + self.grid_rows * (m.unit + m.gutter) + m.gutter * 2;
        Rect::new(m.margin + m.grid_w() - d + ox, y + self.start.pixel(), d, d)
    }

    /// The middle of the "all programs" button while the start screen shows.
    pub fn arrow_center(&self) -> (i32, i32) {
        let r = self.arrow(self.pan.pixel());
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// The program list's title, as every page's title is (`eclipse_ui::metro`): large and lowercase.
    const LIST_TITLE: &'static str = "Programs";

    fn list_top(&self) -> i32 {
        metro::header(&self.m, &self.fonts(), self.top(), None, Self::LIST_TITLE).bottom
    }

    /// A list row: room for a name in the body face (as every list in the system has), growing with the text size.
    fn row_h(&self) -> i32 {
        (self.fonts().body.line_height() + 34).max(56)
    }

    /// Row `k` of the program list (in name order).
    fn row_rect(&self, k: usize, ox: i32) -> Rect {
        let y = self.list_top() + self.list.pixel() + k as i32 * self.row_h();
        Rect::new(self.m.w + ox + self.m.margin, y, self.m.w - 2 * self.m.margin, self.row_h())
    }

    /// The middle of the program list's row for tile `i` while the list shows.
    pub fn row_center(&self, i: usize) -> (i32, i32) {
        let k = self.order.iter().position(|&t| t == i).unwrap_or(0);
        let r = self.row_rect(k, -self.m.w);
        (r.x + r.w / 4, r.y + r.h / 2)
    }

    pub fn draw(&self, c: &mut Canvas) {
        let mut l = CommandList::new();
        let _ = self.record(&mut l, c.bounds());
        render(&l, &NoImages, c);
    }

    /// Records the shell's screen, `bounds` big, into a command list (see `metallium-draw`).
    pub fn record(&self, l: &mut CommandList, bounds: Rect) -> Result<(), Full> {
        let m = &self.m;
        let f = self.fonts();
        let pal = self.pal;
        let accent = ACCENTS[self.accent_index];
        l.fill(d(bounds), pal.background)?;
        let ox = self.pan.pixel();
        // the start screen: the tiles, then the button to the program list
        for (i, app) in APPS.iter().enumerate() {
            let r = self.tile_rect(i, ox);
            if r.right() < 0 || r.x > m.w || r.bottom() < 0 || r.y > m.h {
                continue;
            }
            l.fill(d(r), ACCENTS[app.accent % ACCENTS.len()])?;
            let face = if app.tile == TileSize::Small { f.small } else { f.body };
            l.label(r.x + m.gutter + 4, r.bottom() - face.line_height() - m.gutter, face_of(face), ON_ACCENT, 255, app.name)?;
            if self.running[i] {
                // a page is open: a small bar in the top right corner
                l.fill(d(Rect::new(r.right() - m.gutter - 14, r.y + m.gutter + 2, 14, 3)), ON_ACCENT)?;
            }
        }
        let a = self.arrow(ox);
        if a.right() > 0 && a.x < m.w {
            record_arrow(l, a, pal.foreground, pal.background)?;
        }
        // the program list: a page to the right
        let lx = m.w + ox;
        if lx < m.w {
            let t = metro::lower(Self::LIST_TITLE);
            l.label(lx + m.margin - 2, self.top() + self.list.pixel(), face_of(metro::title_face(&t, m.w - 2 * m.margin)), pal.foreground, 255, &t)?;
            let icon = (self.row_h() - 16).min(56);
            for (k, &i) in self.order.iter().enumerate() {
                let r = self.row_rect(k, ox);
                if r.bottom() < 0 || r.y > m.h {
                    continue;
                }
                let app = &APPS[i];
                let sq = Rect::new(r.x, r.y + (r.h - icon) / 2, icon, icon);
                l.fill(d(sq), ACCENTS[app.accent % ACCENTS.len()])?;
                let initial: String = app.name.chars().take(1).collect();
                centered(l, sq, f.small, ON_ACCENT, &initial)?;
                let tx = sq.right() + m.margin / 2 + 4;
                eclipse_ui::fonts::record_text_at(l, tx, r.y + r.h / 2, f.body, pal.foreground, app.name)?;
                if app.program.is_none() {
                    let w = f.body.width(app.name);
                    eclipse_ui::fonts::record_text_at(l, tx + w + 12, r.y + r.h / 2 + 2, f.small, pal.subtle, "coming soon")?;
                }
            }
        }
        // the status line
        if let Some((text, _)) = &self.toast {
            let h = f.body.line_height() + 2 * m.gutter + 8;
            let r = Rect::new(0, m.h - h, m.w, h);
            l.fill(d(r), pal.panel)?;
            l.fill(d(Rect::new(0, r.y, 4, h)), accent)?;
            eclipse_ui::fonts::record_text_at(l, m.margin, r.y + h / 2, f.body, pal.foreground, text)?;
        }
        Ok(())
    }

    pub fn grid_rows(&self) -> i32 {
        self.grid_rows
    }
}

/// A point in sixteenths of a pixel (the canvas's polygons, lines and discs).
fn pt(x: i32, y: i32) -> (i32, i32) {
    (x * 16, y * 16)
}

/// The "all programs" button: a ring with an arrow pointing right.
fn record_arrow(l: &mut CommandList, r: Rect, ink: u32, bg: u32) -> Result<(), Full> {
    let (cx, cy, rr) = (r.x + r.w / 2, r.y + r.h / 2, r.w / 2);
    l.disc(pt(cx, cy), rr * 16, ink, 255)?;
    l.disc(pt(cx, cy), (rr - 3) * 16, bg, 255)?;
    let a = rr / 2;
    l.line(pt(cx - a, cy), pt(cx + a - 2, cy), 3 * 16, ink, 255)?;
    l.poly(&[pt(cx + a - 8, cy - 7), pt(cx + a + 2, cy), pt(cx + a - 8, cy + 7)], ink, 255)
}

/// A rectangle for the command list.
pub(crate) fn d(r: Rect) -> metallium_draw::Rect {
    metallium_draw::Rect::new(r.x, r.y, r.w, r.h)
}

/// `s` in `face` centred in `r` (as `Canvas::label_centered` does).
fn centered(l: &mut CommandList, r: Rect, face: &Face, color: u32, s: &str) -> Result<(), Full> {
    l.label(r.x + (r.w - face.width(s)) / 2, r.y + (r.h - face.line_height()) / 2, face_of(face), color, 255, s)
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
