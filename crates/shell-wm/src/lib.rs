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
use eclipse_proto::{keymap::mods, state, want};
use eclipse_server::{AgentRequest, Ctl, Policy, Rect, WinId};
use metallium_gfx::Canvas;
use nav::{Button, Nav};

pub mod nav;
pub mod osk;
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
    /// The on-screen keyboard is up (a page asked for text input), its layer, and the key the pointer is on.
    kbd: bool,
    kbd_state: osk::State,
    kbd_down: Option<osk::Key>,
    /// When the held key last repeated (ms), for Backspace held down.
    kbd_repeat: u64,
    /// The user's accent colour (an index), as the compositor last told us.
    accent: usize,
}

impl PagePolicy {
    pub fn new(w: i32, h: i32) -> PagePolicy {
        let nav = Nav::new(w, h);
        let u = nav.usable();
        PagePolicy { shell: Shell::new(u.w, u.h), pages: Vec::new(), home: true, exec: Vec::new(), edge: None, down: false, nav, pressed: None, recents: false, titles: Vec::new(), kbd: false, kbd_state: osk::State::default(), kbd_down: None, kbd_repeat: 0, accent: 0 }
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

    /// Where pages go: above the navigation bar, and above the keyboard when it is up.
    fn page_area(&self) -> Rect {
        let u = self.nav.usable();
        if self.kbd {
            Rect::new(0, 0, u.w, u.h - osk::height(self.nav.bar.w, self.nav.bar.bottom()))
        } else {
            u
        }
    }

    fn kbd_area(&self) -> Rect {
        let h = osk::height(self.nav.bar.w, self.nav.bar.bottom());
        Rect::new(0, self.nav.bar.y - h, self.nav.bar.w, h)
    }

    /// Show or hide the keyboard: the pages shrink to what is left of the screen (they are told, and draw again).
    fn set_keyboard(&mut self, c: &mut Ctl<'_>, on: bool) {
        if self.kbd == on {
            return;
        }
        self.kbd = on;
        if !on {
            // the page that had the keyboard is told, so a text field can finish (and save) what it was editing
            if let Some(top) = self.pages.last().copied() {
                c.send_event(top, eclipse_proto::ev::TEXT_INPUT_END);
            }
        }
        self.kbd_down = None;
        self.kbd_state = osk::State::default();
        let area = self.page_area();
        for p in self.pages.clone() {
            c.place(p, area, 0, state::FULLSCREEN);
        }
        self.redraw(c);
    }

    fn redraw(&self, c: &mut Ctl<'_>) {
        let s = c.screen();
        c.damage(s);
    }

    /// Show `id` on top of everything: the other pages are hidden, it has the keyboard.
    fn show(&mut self, c: &mut Ctl<'_>, id: WinId) {
        if self.pages.last() != Some(&id) {
            self.set_keyboard(c, false);
        }
        for p in self.pages.clone() {
            c.set_hidden(p, p != id);
        }
        self.pages.retain(|p| *p != id);
        self.pages.push(id);
        c.raise(id);
        c.focus(Some(id));
        self.home = false;
        self.recents = false;
        self.redraw(c);
    }

    fn go_home(&mut self, c: &mut Ctl<'_>) {
        self.set_keyboard(c, false);
        for p in self.pages.clone() {
            c.set_hidden(p, true);
        }
        c.focus(None);
        self.home = true;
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
        if self.kbd {
            self.set_keyboard(c, false); // Back hides the keyboard first
        } else if self.recents {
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

    /// A key of the on-screen keyboard went down or up. Shift and the layer key change the panel; the others reach the top page as KEY events, the character
    /// with them (shift is one-shot, as on a phone).
    fn kbd_press(&mut self, c: &mut Ctl<'_>, k: osk::Key, down: bool) {
        let area = self.kbd_area();
        match k {
            osk::Key::Shift if down => self.kbd_state.shift = !self.kbd_state.shift,
            osk::Key::Layer if down => {
                self.kbd_state.symbols = !self.kbd_state.symbols;
                self.kbd_state.shift = false;
            }
            _ => {
                if let (Some(top), Some((code, m, ch))) = (self.pages.last().copied(), osk::event_for(k)) {
                    let m = if matches!(k, osk::Key::Ch(_)) { m } else { 0 } & !mods::CAPS;
                    c.send_key(top, code, if down { 1 } else { 0 }, m, if down { ch } else { 0 });
                }
                if down && matches!(k, osk::Key::Ch(_)) && self.kbd_state.shift {
                    self.kbd_state.shift = false;
                }
            }
        }
        c.damage(area);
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
            // (a program with more than one ability: the tile names which one, as `id#n`)
            let ability = self.shell.ability(i);
            self.exec.push(AgentRequest::Exec(if ability == 0 { String::from(id) } else { alloc::format!("{id}#{ability}") }));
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
        c.place(id, self.page_area(), 0, state::FULLSCREEN);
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

    fn wants(&mut self, c: &mut Ctl<'_>, id: WinId, what: u32) {
        let top = self.pages.last() == Some(&id) && !self.home;
        match what {
            want::TEXT_INPUT if top => self.set_keyboard(c, true),
            want::NO_TEXT_INPUT if top => self.set_keyboard(c, false),
            _ => {}
        }
    }

    fn setting_changed(&mut self, c: &mut Ctl<'_>, key: u32) {
        if key == eclipse_proto::setting::ACCENT {
            self.accent = c.accent() as usize;
            self.shell.set_accent(self.accent);
            self.redraw(c);
        }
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
        if self.kbd && !self.home {
            let area = self.kbd_area();
            if down && area.contains(x, y) {
                if let Some((_, k)) = osk::hit(area, self.kbd_state, x, y) {
                    self.kbd_press(c, k, true);
                    self.kbd_down = Some(k);
                    self.kbd_repeat = c.now_ms() + 400;
                }
                c.damage(area);
                return true;
            }
            if !down && self.kbd_down.is_some() {
                if let Some(k) = self.kbd_down.take() {
                    self.kbd_press(c, k, false);
                }
                c.damage(area);
                return true;
            }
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
        if self.kbd_down == Some(osk::Key::Back) && now_ms >= self.kbd_repeat {
            self.kbd_repeat = now_ms + 60;
            self.kbd_press(c, osk::Key::Back, true); // a held Backspace repeats
        }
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
            nav::draw_recents(&mut canvas, self.nav.usable(), &refs, &eclipse_ui::fonts::Fonts::for_metrics(m));
        } else {
            self.shell.draw(&mut canvas);
        }
        true
    }

    fn paint_overlay(&mut self, fb: &mut [u32], stride: i32, clip: Rect) {
        let kbd = self.kbd_area();
        let show_kbd = self.kbd && !self.home;
        if !clip.overlaps(&self.nav.bar) && !(show_kbd && clip.overlaps(&kbd)) {
            return;
        }
        let mut canvas = Canvas::new(fb, self.nav.bar.w, self.nav.bar.bottom(), stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        if show_kbd {
            osk::draw(&mut canvas, kbd, self.kbd_state, self.kbd_down, &eclipse_ui::fonts::Fonts::for_metrics(self.shell.metrics()), eclipse_ui::theme::ACCENTS[self.accent % eclipse_ui::theme::ACCENTS.len()]);
        }
        self.nav.draw(&mut canvas, self.pressed, self.kbd);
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
