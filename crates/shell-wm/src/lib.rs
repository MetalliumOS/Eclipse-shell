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
use metallium_draw::{CommandList, Frame, Images, NoImages};
use metallium_draw_soft::{render, SoftMeasure};
use metallium_gfx::Canvas;
use nav::{Button, Nav};

pub mod nav;
pub mod osk;
use metallium_input::Phase;
use shell_core::center::{self, Center, Outcome};
use eclipse_ui::theme::ACCENTS;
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
/// How far up a recents card must be dragged to be dismissed, and how little still counts as a tap.
const CARD_SWIPE: i32 = 80;
const SLOP: i32 = 12;

/// A press in the recents view.
#[derive(Clone, Copy, Debug)]
struct RDrag {
    /// The card it began on, if any.
    card: Option<usize>,
    x0: i32,
    y0: i32,
    scroll0: i32,
    mode: RMode,
    /// How far the card has been lifted (pixels, 0 or more).
    up: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RMode {
    Tap,
    Scroll,
    Lift,
}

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
    /// A press in the recents view (a tap until it moves; then a sideways scroll or a card lifted up).
    rdrag: Option<RDrag>,
    /// How far the recents row is scrolled to the left (pixels; 0 puts the newest page in the middle).
    rscroll: i32,
    /// The user's colours and text size, for the recents view.
    pal: eclipse_ui::theme::Palette,
    text_size: u32,
    /// The pages' titles, for the recents view (which is drawn without a `Ctl`).
    titles: Vec<(WinId, String)>,
    /// What each page looked like when the recents view was opened, for its card.
    thumbs: Vec<(WinId, nav::Thumb)>,
    /// What the background was last known to show (the list drawn for it, with each command's rectangle), so a redraw damages only what changed. None when the
    /// background is not known (pages show, or something was painted that no redraw described): the next redraw then damages the whole screen.
    frame: Option<Frame>,
    /// The on-screen keyboard is up (a page asked for text input), its layer, and the key the pointer is on.
    kbd: bool,
    kbd_state: osk::State,
    kbd_down: Option<osk::Key>,
    /// When the held key last repeated (ms), for Backspace held down.
    kbd_repeat: u64,
    /// The user's accent colour (an index), as the compositor last told us.
    accent: usize,
    /// The status bar across the top and the action center that comes down from it.
    center: Center,
    /// Whether the action center was down at the last `redraw`: the start screen's redraw only repaints what its own drawing changed, and the panel is drawn over it
    /// (`paint_overlay`), so the panel's area has to be damaged when it goes down and when it goes up.
    center_shown: bool,
}

impl PagePolicy {
    pub fn new(w: i32, h: i32) -> PagePolicy {
        let nav = Nav::new(w, h);
        let u = nav.usable();
        let sb = center::bar_height(u.w, u.h, 0);
        PagePolicy {
            shell: Shell::with_inset(u.w, u.h, sb),
            center: Center::new(u.w, u.h),
            center_shown: false,
            pages: Vec::new(),
            home: true,
            exec: Vec::new(),
            edge: None,
            down: false,
            nav,
            pressed: None,
            recents: false,
            rdrag: None,
            rscroll: 0,
            pal: eclipse_ui::theme::Palette::DARK,
            text_size: 0,
            titles: Vec::new(),
            thumbs: Vec::new(),
            frame: None,
            kbd: false,
            kbd_state: osk::State::default(),
            kbd_down: None,
            kbd_repeat: 0,
            accent: 0,
        }
    }

    pub fn center(&self) -> &Center {
        &self.center
    }

    /// Where the recents view's cards go: between the status bar and the navigation bar.
    pub fn recents_area(&self) -> Rect {
        let u = self.nav.usable();
        let top = self.center.bar.h;
        Rect::new(0, top, u.w, u.h - top)
    }

    /// The recents view's layout, at the user's text size.
    pub fn strip(&self) -> nav::Strip {
        let m = self.shell.metrics();
        let f = eclipse_ui::fonts::Fonts::sized(m, self.text_size);
        nav::Strip::new(self.recents_area(), (f.body.line_height() + 20).max(44))
    }

    /// The recents view's cards for `n` pages as they are now (scrolled).
    pub fn recent_cards(&self, n: usize) -> Vec<nav::Card> {
        self.strip().cards(n, self.rscroll)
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

    /// Where pages go: below the status bar, above the navigation bar, and above the keyboard when it is up.
    pub fn page_area(&self) -> Rect {
        let u = self.nav.usable();
        let top = self.center.bar.h;
        let kbd = if self.kbd { osk::height(self.nav.bar.w, self.nav.bar.bottom()) } else { 0 };
        Rect::new(0, top, u.w, u.h - top - kbd)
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

    /// The home screen or the recents view has changed: damage what looks different now. The background is recorded as a command list and compared with the one
    /// the last redraw recorded (`Frame::diff`): a tile's running marker or a toast damages its own rectangle, not the screen. With pages showing there is no list, and
    /// the whole screen is damaged as before.
    fn redraw(&mut self, c: &mut Ctl<'_>) {
        let screen = c.screen();
        let open = self.center.is_open();
        if open || self.center_shown {
            let p = self.center.panel();
            c.damage(Rect::new(p.x, p.y, p.w, p.h));
        }
        self.center_shown = open;
        let new = self.with_background(|l, images| Frame::new(l.clone(), images, &SoftMeasure));
        match (&self.frame, &new) {
            (Some(old), Some(new)) => {
                let bounds = metallium_draw::Rect::new(screen.x, screen.y, screen.w, screen.h);
                for r in old.diff(new) {
                    let r = r.intersect(&bounds);
                    if !r.is_empty() {
                        c.damage(Rect::new(r.x, r.y, r.w, r.h));
                    }
                }
            }
            _ => c.damage(screen),
        }
        self.frame = new;
    }

    /// What the background shows now, recorded as a command list, given to `f` with the images its blits use; None when pages show (the background is hidden).
    fn with_background<R>(&self, f: impl FnOnce(&CommandList, &dyn Images) -> R) -> Option<R> {
        if !self.home {
            return None;
        }
        let m = self.shell.metrics();
        let mut l = CommandList::new();
        if self.recents {
            let pages = self.recent_pages();
            let titles: Vec<String> = pages.iter().map(|p| self.titles.iter().find(|(w, _)| w == p).map(|(_, t)| t.clone()).unwrap_or_default()).collect();
            let entries: Vec<nav::Entry<'_>> = pages
                .iter()
                .zip(&titles)
                .map(|(p, t)| nav::Entry {
                    title: t.as_str(),
                    // the colour of the program's tile, or the user's accent for a page without one
                    colour: ACCENTS[APPS.iter().find(|a| a.name == t.as_str()).map_or(self.accent, |a| a.accent) % ACCENTS.len()],
                    thumb: self.thumbs.iter().find(|(w, _)| w == p).map(|(_, th)| th),
                })
                .collect();
            let lift = self.rdrag.filter(|d| d.mode == RMode::Lift).and_then(|d| d.card.map(|i| (i, d.up)));
            let fonts = eclipse_ui::fonts::Fonts::sized(m, self.text_size);
            let _ = nav::record_recents(&mut l, &self.strip(), &entries, self.rscroll, lift, &fonts, &self.pal);
            Some(f(&l, &nav::Thumbs(&entries)))
        } else {
            let _ = self.shell.record(&mut l, metallium_gfx::Rect::new(0, 0, m.w, m.h + self.nav.bar.h));
            Some(f(&l, &NoImages))
        }
    }

    /// Show `id` on top of everything: the other pages are hidden, it has the keyboard. The page slides up and fades in, and the page that was on top fades
    /// out under it.
    fn show(&mut self, c: &mut Ctl<'_>, id: WinId) {
        self.show_with(c, id, true);
    }

    fn show_with(&mut self, c: &mut Ctl<'_>, id: WinId, animate: bool) {
        let was_top = if self.home { None } else { self.pages.last().copied() };
        if self.pages.last() != Some(&id) {
            self.set_keyboard(c, false);
        }
        for p in self.pages.clone() {
            if p == id {
                continue;
            }
            if animate && was_top == Some(p) {
                c.vanish(p);
            } else {
                c.set_hidden(p, true);
            }
        }
        // (a page that is already the visible top one is not animated again)
        if animate && was_top != Some(id) {
            c.appear(id);
        } else {
            c.set_hidden(id, false);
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
        self.go_home_with(c, true);
    }

    fn go_home_with(&mut self, c: &mut Ctl<'_>, animate: bool) {
        let top = if self.home { None } else { self.pages.last().copied() };
        self.set_keyboard(c, false);
        for p in self.pages.clone() {
            if animate && top == Some(p) {
                c.vanish(p);
            } else {
                c.set_hidden(p, true);
            }
        }
        c.focus(None);
        self.home = true;
        self.recents = false;
        self.edge = None;
        self.redraw(c);
    }

    fn open_recents(&mut self, c: &mut Ctl<'_>) {
        // (before the pages are put away: the pictures are their last frames)
        let pages = self.recent_pages();
        self.rscroll = 0;
        self.rdrag = None;
        let cards = self.recent_cards(pages.len());
        self.thumbs.clear();
        for (id, k) in pages.iter().zip(&cards) {
            let (w, h) = (k.card.w as usize, k.card.h as usize);
            if let Some(px) = c.thumbnail(*id, w, h) {
                self.thumbs.push((*id, nav::Thumb { w, h, px }));
            }
        }
        self.go_home(c);
        self.recents = true;
        self.redraw(c);
    }

    /// The pages in the recents view, newest first.
    fn recent_pages(&self) -> Vec<WinId> {
        self.pages.iter().rev().copied().collect()
    }

    /// Set the start screen's clock from the wall clock and the user's time settings. Returns whether its text changed (once a minute).
    fn update_clock(&mut self, c: &mut Ctl<'_>) -> bool {
        use eclipse_proto::setting as k;
        let zone = k::zone_minutes(c.setting(k::TIME_ZONE));
        let text = c.wall_ms().map(|ms| (shell_core::clock_text(ms, zone, c.setting(k::CLOCK_24H) != 0), eclipse_ui::time::date_text(ms, zone)));
        self.center.set_time(text)
    }

    fn back(&mut self, c: &mut Ctl<'_>) {
        if self.center.is_open() {
            self.center.close();
            self.redraw(c);
        } else if self.kbd {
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
            osk::Key::Layer | osk::Key::More if down => self.kbd_state.press(k),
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
        if self.center.is_open() && b != Button::Back {
            // Home or Recents with the action center down: it goes up first, and the button then does what it does
            self.center.close();
        }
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

impl PagePolicy {
    /// Do what a tile, a list row or a quick action asked for.
    fn act(&mut self, c: &mut Ctl<'_>, a: Action) {
        match a {
            Action::Launch(i) => self.tapped(c, i),
            Action::OpenSettings => {
                if let Some(i) = Shell::tile_of_program("settings") {
                    self.tapped(c, i);
                }
            }
            Action::Logout => self.exec.push(AgentRequest::Logout),
            Action::SwitchUser => self.exec.push(AgentRequest::SwitchUser),
            Action::Shutdown => self.exec.push(AgentRequest::Exit),
            Action::Bootloader => self.exec.push(AgentRequest::Bootloader),
        }
    }

    /// The colours the shell and the status bar draw with, from the compositor's settings.
    fn apply_look(&mut self, c: &mut Ctl<'_>) {
        use eclipse_proto::setting as k;
        let pal = eclipse_ui::theme::Palette::new(c.setting(k::THEME), c.setting(k::HIGH_CONTRAST) != 0);
        let text = c.setting(k::TEXT_SIZE);
        self.shell.set_look(pal, text);
        self.pal = pal;
        self.text_size = text;
        let before = self.center.bar.h;
        self.center.set_look(pal, self.accent, text);
        if self.center.bar.h != before {
            // a taller or shorter status bar: the start screen and the pages move to stay below it
            self.shell.set_inset(self.center.bar.h);
            let area = self.page_area();
            for p in self.pages.clone() {
                c.place(p, area, 0, state::FULLSCREEN);
            }
        }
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
                // (the page that closed is gone: the one below comes back at once)
                Some(below) => self.show_with(c, below, false),
                None => self.go_home_with(c, false),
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

    fn settings_authority(&self) -> Option<&'static str> {
        Some("settings")
    }

    fn setting_changed(&mut self, c: &mut Ctl<'_>, key: u32) {
        use eclipse_proto::setting as k;
        match key {
            k::ACCENT => {
                self.accent = c.accent() as usize;
                self.shell.set_accent(self.accent);
                self.apply_look(c);
            }
            k::THEME | k::HIGH_CONTRAST | k::TEXT_SIZE => self.apply_look(c),
            k::CLOCK_24H | k::TIME_ZONE => {
                self.update_clock(c);
            }
            _ => return,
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
                if down && !repeat && self.center.is_open() {
                    self.center.close();
                    self.redraw(c);
                }
                if down && !repeat && !self.home {
                    self.go_home(c);
                }
                true
            }
            keys::ESC if !self.home || self.recents || self.center.is_open() => {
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
        // the status bar and the action center come before the keyboard, the start screen and the pages
        match self.center.pointer(Some(down), x, y, now) {
            Outcome::Pass => {}
            Outcome::Used => {
                self.redraw(c);
                return true;
            }
            Outcome::Act(a) => {
                self.act(c, a);
                self.redraw(c);
                return true;
            }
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
            let pages = self.recent_pages();
            let strip = self.strip();
            let cards = strip.cards(pages.len(), self.rscroll);
            if down {
                self.rdrag = None;
                if pages.len() > 1 && strip.close_all.contains(x, y) {
                    for &id in &pages {
                        c.close(id); // each page decides
                    }
                    return true;
                }
                if let Some(i) = cards.iter().position(|k| k.close.contains(x, y)) {
                    c.close(pages[i]);
                    return true;
                }
                let card = cards.iter().position(|k| k.card.contains(x, y) || k.label.contains(x, y));
                self.rscroll = self.rscroll.clamp(0, strip.max_scroll(pages.len())); // (pages may have closed since)
                self.rdrag = Some(RDrag { card, x0: x, y0: y, scroll0: self.rscroll, mode: RMode::Tap, up: 0 });
            } else if let Some(d) = self.rdrag.take() {
                match d.mode {
                    RMode::Lift if d.up >= CARD_SWIPE => {
                        if let Some(&id) = d.card.and_then(|i| pages.get(i)) {
                            c.close(id); // flicked away
                        }
                    }
                    RMode::Lift => {} // a short lift springs back
                    RMode::Scroll => self.rscroll = strip.snap(self.rscroll, pages.len()),
                    RMode::Tap => match d.card.and_then(|i| pages.get(i)) {
                        Some(&id) => self.show(c, id),
                        None => self.go_home(c), // a tap beside the cards
                    },
                }
                self.redraw(c);
            }
            return true;
        }
        if self.home {
            self.down = down;
            let phase = if down { Phase::Down } else { Phase::Up };
            if let Some(a) = self.shell.pointer(&shell_core::pointer(x, y, phase, now), now) {
                self.act(c, a);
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
        if self.center.pointer(None, x, y, c.now_ms() as u32) != Outcome::Pass {
            return true;
        }
        if self.recents {
            let n = self.recent_pages().len();
            let strip = self.strip();
            if let Some(d) = self.rdrag.as_mut() {
                let (dx, dy) = (x - d.x0, y - d.y0);
                if d.mode == RMode::Tap && (dx.abs() > SLOP || dy.abs() > SLOP) {
                    // the first real move decides: up on a card lifts it, anything else scrolls the row
                    d.mode = if dy < 0 && dy.abs() > dx.abs() && d.card.is_some() { RMode::Lift } else { RMode::Scroll };
                }
                match d.mode {
                    RMode::Lift => d.up = (d.y0 - y).max(0),
                    RMode::Scroll => self.rscroll = (d.scroll0 - dx).clamp(0, strip.max_scroll(n)),
                    RMode::Tap => return true,
                }
                self.redraw(c);
            }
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
        if self.update_clock(c) {
            // the time in the status bar (and in the open panel)
            let r = if self.center.is_open() { self.center.panel() } else { self.center.bar };
            c.damage(Rect::new(r.x, r.y, r.w, r.h));
        }
        if self.center.tick(now_ms as u32) {
            let p = self.center.panel();
            c.damage(Rect::new(p.x, p.y, p.w, p.h));
        }
        if self.kbd_down == Some(osk::Key::Back) && now_ms >= self.kbd_repeat {
            self.kbd_repeat = now_ms + 60;
            self.kbd_press(c, osk::Key::Back, true); // a held Backspace repeats
        }
        if self.home && self.shell.tick(now_ms as u32) {
            self.redraw(c);
        }
    }

    fn paint_background(&mut self, fb: &mut [u32], stride: i32, clip: Rect) -> bool {
        let m = self.shell.metrics();
        let mut canvas = Canvas::new(fb, m.w, m.h + self.nav.bar.h, stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        let known = self.frame.as_ref();
        let painted = self.with_background(|l, images| {
            render(l, images, &mut canvas);
            known.is_some_and(|f| f.list.same_commands(l))
        });
        match painted {
            None => {
                self.frame = None;
                false
            }
            Some(matches) => {
                // (what was painted is not what the last redraw recorded: the screen no longer shows that, so the next redraw starts from nothing)
                if !matches {
                    self.frame = None;
                }
                true
            }
        }
    }

    fn paint_overlay(&mut self, fb: &mut [u32], stride: i32, clip: Rect) {
        let kbd = self.kbd_area();
        let show_kbd = self.kbd && !self.home;
        let bar = self.center.bar;
        let bar = Rect::new(bar.x, bar.y, bar.w, bar.h);
        if !clip.overlaps(&self.nav.bar) && !(show_kbd && clip.overlaps(&kbd)) && !clip.overlaps(&bar) && !self.center.is_open() {
            return;
        }
        let mut canvas = Canvas::new(fb, self.nav.bar.w, self.nav.bar.bottom(), stride);
        canvas.set_clip(metallium_gfx::Rect::new(clip.x, clip.y, clip.w, clip.h));
        if show_kbd {
            osk::draw(&mut canvas, kbd, self.kbd_state, self.kbd_down, &eclipse_ui::fonts::Fonts::for_metrics(self.shell.metrics()), &self.pal, eclipse_ui::theme::ACCENTS[self.accent % eclipse_ui::theme::ACCENTS.len()]);
        }
        self.nav.draw(&mut canvas, self.pressed, self.kbd, &self.pal);
        self.center.draw_bar(&mut canvas);
        self.center.draw_panel(&mut canvas, self.nav.bar.y);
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
