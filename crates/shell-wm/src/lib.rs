//! The shell's window policy: the page model.
//!
//! Every program's window is a **page**: it fills the screen. Pages stack; the one on top is shown. **Home** is the start screen (`shell-core`), drawn behind
//! the windows by the compositor's `paint_background` hook, and shown when no page is. Home key, the Super key, or a swipe up from the bottom edge goes home
//! (the pages stay, running); **Back** (Esc) asks the top page to close; a tile whose program already has a page brings that page back instead of starting it again.
//! A page is matched to its tile by its window title (the tile's name).
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use eclipse_proto::state;
use eclipse_server::{AgentRequest, Ctl, Policy, Rect, WinId};
use metallium_gfx::Canvas;
use nav::{Button, Nav};

pub mod nav;
use metallium_input::Phase;
use shell_core::{Action, Shell, APPS};

/// evdev key numbers, the numbering of the input driver.
pub mod keys {
    pub const ESC: u16 = 1;
    pub const TAB: u16 = 15;
    pub const HOME: u16 = 102;
    pub const LEFT_META: u16 = 125;
}

/// How far up (pixels) the swipe must go.
const SWIPE: i32 = 64;

pub struct PagePolicy {
    shell: Shell,
    /// The pages, bottom to top.
    pages: Vec<WinId>,
    home: bool,
    exec: Vec<AgentRequest>,
    /// A press at the bottom edge: where it began.
    edge: Option<i32>,
    /// The pointer is pressed on the home screen.
    down: bool,
    nav: Nav,
    /// The navigation button the pointer is pressed on.
    pressed: Option<Button>,
    /// The recents view is shown (only while home is).
    recents: bool,
    /// The pages' titles, for the recents view (which is drawn without a `Ctl`).
    titles: Vec<(WinId, String)>,
}

impl PagePolicy {
    pub fn new(w: i32, h: i32) -> PagePolicy {
        let nav = Nav::new(w, h);
        let u = nav.usable();
        PagePolicy { shell: Shell::new(u.w, u.h), pages: Vec::new(), home: true, exec: Vec::new(), edge: None, down: false, nav, pressed: None, recents: false, titles: Vec::new() }
    }

    pub fn at_home(&self) -> bool {
        self.home
    }

    pub fn shell(&self) -> &Shell {
        &self.shell
    }

    pub fn pages(&self) -> &[WinId] {
        &self.pages
    }

    fn redraw(&self, c: &mut Ctl<'_>) {
        let s = c.screen();
        c.damage(s);
    }

    /// Show `id` on top of everything: the other pages are hidden, it has the keyboard.
    fn show(&mut self, c: &mut Ctl<'_>, id: WinId) {
        for p in self.pages.clone() {
            c.set_hidden(p, p != id);
        }
        self.pages.retain(|p| *p != id);
        self.pages.push(id);
        c.raise(id);
        c.focus(Some(id));
        self.home = false;
        self.nav.recents_visible = false;
        self.recents = false;
        self.redraw(c);
    }

    fn go_home(&mut self, c: &mut Ctl<'_>) {
        for p in self.pages.clone() {
            c.set_hidden(p, true);
        }
        c.focus(None);
        self.home = true;
        self.nav.recents_visible = true;
        self.recents = false;
        self.edge = None;
        self.redraw(c);
    }

    fn open_recents(&mut self, c: &mut Ctl<'_>) {
        self.go_home(c);
        self.recents = true;
        self.redraw(c);
    }

    /// The pages in the recents view, newest first.
    fn recent_pages(&self) -> Vec<WinId> {
        self.pages.iter().rev().copied().collect()
    }

    fn back(&mut self, c: &mut Ctl<'_>) {
        if self.recents {
            self.go_home(c);
        } else if !self.home {
            if let Some(top) = self.pages.last().copied() {
                c.close(top); // the page decides
            }
        } else if self.shell.page() != 0 {
            self.shell.flip(c.now_ms() as u32);
            self.redraw(c);
        }
    }

    fn press(&mut self, c: &mut Ctl<'_>, b: Button) {
        match b {
            Button::Back => self.back(c),
            Button::Home => self.go_home(c),
            Button::Recents if self.recents => self.go_home(c),
            Button::Recents => self.open_recents(c),
        }
    }

    /// Tiles show which programs have a page.
    fn mark_running(&mut self, c: &Ctl<'_>) {
        self.titles = self.pages.iter().map(|p| (*p, c.info(*p).map(|w| w.title).unwrap_or_default())).collect();
        let mut on = alloc::vec![false; APPS.len()];
        for p in &self.pages {
            if let Some(i) = c.info(*p).and_then(|w| Shell::tile_named(&w.title)) {
                on[i] = true;
            }
        }
        for (i, on) in on.into_iter().enumerate() {
            self.shell.set_running(i, on);
        }
    }

    fn page_of_tile(&self, c: &Ctl<'_>, i: usize) -> Option<WinId> {
        self.pages.iter().rev().copied().find(|p| c.info(*p).is_some_and(|w| w.title == APPS[i].name))
    }

    fn tapped(&mut self, c: &mut Ctl<'_>, i: usize) {
        let now = c.now_ms() as u32;
        if let Some(page) = self.page_of_tile(c, i) {
            self.show(c, page); // it runs: back to its page
        } else if let Some(id) = self.shell.program(i) {
            self.exec.push(AgentRequest::Exec(String::from(id)));
        } else {
            self.shell.toast(alloc::format!("{} is not available yet", APPS[i].name), now);
        }
        self.redraw(c);
    }
}

impl Policy for PagePolicy {
    fn created(&mut self, c: &mut Ctl<'_>, id: WinId) {
        let Some(i) = c.info(id) else { return };
        if let Some(owner) = i.parent.and_then(|p| c.info(p)) {
            // a dialog: centred over its page, at the size it asked for
            let (w, h) = (i.requested.0 as i32, i.requested.1 as i32);
            let (cx, cy) = owner.outer.center();
            c.place(id, Rect::new(cx - w / 2, cy - h / 2, w, h), 0, 0);
            c.raise(id);
            c.focus(Some(id));
            return;
        }
        c.place(id, self.nav.usable(), 0, state::FULLSCREEN);
        self.show(c, id);
        self.mark_running(c);
    }

    fn destroyed(&mut self, c: &mut Ctl<'_>, id: WinId) {
        let was_top = self.pages.last() == Some(&id) && !self.home;
        self.pages.retain(|p| *p != id);
        self.mark_running(c);
        if was_top {
            match self.pages.last().copied() {
                Some(below) => self.show(c, below),
                None => self.go_home(c),
            }
        }
        self.redraw(c);
    }

    fn title_changed(&mut self, c: &mut Ctl<'_>, _id: WinId) {
        self.mark_running(c);
        if self.home {
            self.redraw(c);
        }
    }

    fn key(&mut self, c: &mut Ctl<'_>, code: u16, down: bool, repeat: bool, _mods: u32) -> bool {
        match code {
            keys::HOME | keys::LEFT_META => {
                if down && !repeat && !self.home {
                    self.go_home(c);
                }
                true
            }
            keys::ESC if !self.home || self.recents => {
                if down && !repeat {
                    self.back(c);
                }
                true
            }
            keys::TAB if self.home => {
                if down && !repeat {
                    self.shell.flip(c.now_ms() as u32);
                    self.redraw(c);
                }
                true
            }
            _ => self.home,
        }
    }

    fn button(&mut self, c: &mut Ctl<'_>, button: u8, down: bool, x: i32, y: i32, _mods: u32) -> bool {
        if button != 1 {
            return self.home;
        }
        let now = c.now_ms() as u32;
        // the navigation bar: a press on it is never the page's; a drag up from it goes home
        if down && self.nav.bar.contains(x, y) {
            self.pressed = self.nav.hit(x, y);
            self.edge = Some(y);
            c.damage(self.nav.bar);
            return true;
        }
        if !down && self.edge.take().is_some() {
            if let Some(b) = self.pressed.take() {
                c.damage(self.nav.bar);
                if self.nav.hit(x, y) == Some(b) {
                    self.press(c, b);
                }
            }
            return true;
        }
        if self.recents {
            if down {
                let titles = self.recent_pages();
                for (i, card) in nav::cards(self.nav.usable(), titles.len()).iter().enumerate() {
                    if card.close.contains(x, y) {
                        c.close(titles[i]);
                        break;
                    } else if card.card.contains(x, y) {
                        self.show(c, titles[i]);
                        break;
                    }
                }
            }
            return true;
        }
        if self.home {
            self.down = down;
            let phase = if down { Phase::Down } else { Phase::Up };
            if let Some(Action::Launch(i)) = self.shell.pointer(&shell_core::pointer(x, y, phase, now), now) {
                self.tapped(c, i);
            }
            self.redraw(c);
            return true;
        }
        false
    }

    fn motion(&mut self, c: &mut Ctl<'_>, x: i32, y: i32) -> bool {
        if let Some(y0) = self.edge {
            if y0 - y >= SWIPE && !self.home {
                self.pressed = None;
                self.go_home(c);
            }
            return true;
        }
        if self.recents {
            return true;
        }
        if self.home {
            if self.down {
                let now = c.now_ms() as u32;
                self.shell.pointer(&shell_core::pointer(x, y, Phase::Move, now), now);
                self.redraw(c);
            }
            return true;
        }
        false
    }

    fn tick(&mut self, c: &mut Ctl<'_>, now_ms: u64) {
        if self.home && self.shell.tick(now_ms as u32) {
            self.redraw(c);
        }
    }

    fn paint_background(&mut self, fb: &mut [u32], stride: i32, clip: Rect) -> bool {
        if !self.home {
            return false;
        }
        let m = self.shell.metrics();
        let mut canvas = Canvas::new(fb, m.w, m.h + self.nav.bar.h, stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        if self.recents {
            let titles: Vec<String> = self.recent_pages().iter().map(|p| self.titles.iter().find(|(w, _)| w == p).map(|(_, t)| t.clone()).unwrap_or_default()).collect();
            let refs: Vec<&str> = titles.iter().map(|t| t.as_str()).collect();
            nav::draw_recents(&mut canvas, self.nav.usable(), &refs, m.text_scale);
        } else {
            self.shell.draw(&mut canvas);
        }
        true
    }

    fn paint_overlay(&mut self, fb: &mut [u32], stride: i32, clip: Rect) {
        if !clip.overlaps(&self.nav.bar) {
            return;
        }
        let mut canvas = Canvas::new(fb, self.nav.bar.w, self.nav.bar.bottom(), stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        self.nav.draw(&mut canvas, self.pressed);
    }

    fn take_agent_requests(&mut self) -> Vec<AgentRequest> {
        core::mem::take(&mut self.exec)
    }

    fn launch_result(&mut self, c: &mut Ctl<'_>, program: &str, ok: bool, text: &str) {
        let now = c.now_ms() as u32;
        if let Some(i) = Shell::tile_of_program(program) {
            self.shell.launched(i, ok, String::from(text), now);
        } else {
            self.shell.toast(String::from(text), now);
        }
        if self.home {
            self.redraw(c);
        }
    }
}

#[cfg(test)]
mod tests;
