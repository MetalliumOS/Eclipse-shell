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
use metallium_input::Phase;
use shell_core::{Action, Shell, APPS};

/// evdev key numbers, the numbering of the input driver.
pub mod keys {
    pub const ESC: u16 = 1;
    pub const TAB: u16 = 15;
    pub const HOME: u16 = 102;
    pub const LEFT_META: u16 = 125;
}

/// A press this close to the bottom edge (pixels) can start a swipe home.
const EDGE: i32 = 28;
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
}

impl PagePolicy {
    pub fn new(w: i32, h: i32) -> PagePolicy {
        PagePolicy { shell: Shell::new(w, h), pages: Vec::new(), home: true, exec: Vec::new(), edge: None, down: false }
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
        self.redraw(c);
    }

    fn go_home(&mut self, c: &mut Ctl<'_>) {
        for p in self.pages.clone() {
            c.set_hidden(p, true);
        }
        c.focus(None);
        self.home = true;
        self.edge = None;
        self.redraw(c);
    }

    /// Tiles show which programs have a page.
    fn mark_running(&mut self, c: &Ctl<'_>) {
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
        let s = c.screen();
        c.place(id, s, 0, state::FULLSCREEN);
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
            keys::ESC if !self.home => {
                if down && !repeat {
                    if let Some(top) = self.pages.last().copied() {
                        c.close(top); // Back: the page decides
                    }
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
        if self.home {
            self.down = down;
            let phase = if down { Phase::Down } else { Phase::Up };
            if let Some(Action::Launch(i)) = self.shell.pointer(&shell_core::pointer(x, y, phase, now), now) {
                self.tapped(c, i);
            }
            self.redraw(c);
            return true;
        }
        // a page: a press at the bottom edge is the start of a swipe home, not the page's
        if down && y >= c.screen().h - EDGE {
            self.edge = Some(y);
            return true;
        }
        if !down && self.edge.take().is_some() {
            return true;
        }
        false
    }

    fn motion(&mut self, c: &mut Ctl<'_>, x: i32, y: i32) -> bool {
        if self.home {
            if self.down {
                let now = c.now_ms() as u32;
                self.shell.pointer(&shell_core::pointer(x, y, Phase::Move, now), now);
                self.redraw(c);
            }
            return true;
        }
        match self.edge {
            Some(y0) => {
                if y0 - y >= SWIPE {
                    self.go_home(c);
                }
                true
            }
            None => false,
        }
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
        let mut canvas = Canvas::new(fb, m.w, m.h, stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        self.shell.draw(&mut canvas);
        true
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
