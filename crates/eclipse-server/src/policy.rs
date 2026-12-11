//! The seam between the compositor and the window manager (`PLAN.md` §3.1): the compositor tells a [`Policy`] what happens, and
//! the policy acts through a [`Ctl`].
use crate::{Conf, Host, Program, Rect, State, WinId};
use alloc::string::String;
use alloc::vec::Vec;
use eclipse_proto::{ev, state, want, Event};

/// What the policy may know about a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinInfo {
    pub id: WinId,
    pub program: Program,
    /// The client's number for it.
    pub num: u8,
    pub parent: Option<WinId>,
    pub title: String,
    pub outer: Rect,
    pub border: i32,
    /// The size the client asked for when it made the window.
    pub requested: (u32, u32),
    /// Smallest and largest client size (0: no limit).
    pub min: (u32, u32),
    pub max: (u32, u32),
    /// It has drawn something (committed).
    pub mapped: bool,
    pub hidden: bool,
    pub state: u32,
}

/// What the window manager needs the desktop-role program (`eclipsed`) to do: things that need the program manager or the file
/// system, which the compositor does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentRequest {
    /// Start this program (or, if it runs, ask it for another window).
    Exec(String),
    /// Read the config file again and upload it.
    Reload,
    /// Switch the machine off.
    Exit,
    /// Restart into the boot loader (fastboot).
    Bootloader,
    /// End this session (the screen task goes back to the login).
    Logout,
    /// Go to another login, leaving this session running.
    SwitchUser,
}

/// The window manager. Every method has a default that does nothing, so a policy implements what it needs.
pub trait Policy {
    /// A window was made: place it (with [`Ctl::place`]) and decide the focus. A window the policy does not place gets its
    /// requested size, centred.
    fn created(&mut self, c: &mut Ctl<'_>, id: WinId);
    /// A window went (destroyed by its client, or its program ended).
    fn destroyed(&mut self, c: &mut Ctl<'_>, id: WinId);
    /// A key, before any program sees it; return true to keep it from the focused window. `mods`: `eclipse_proto::keymap::mods`.
    fn key(&mut self, _c: &mut Ctl<'_>, _code: u16, _down: bool, _repeat: bool, _mods: u32) -> bool {
        false
    }
    /// A pointer button, before the window under the pointer sees it; return true to keep it.
    fn button(&mut self, _c: &mut Ctl<'_>, _button: u8, _down: bool, _x: i32, _y: i32, _mods: u32) -> bool {
        false
    }
    /// The pointer moved; return true to keep it from the windows (while the policy drags something).
    fn motion(&mut self, _c: &mut Ctl<'_>, _x: i32, _y: i32) -> bool {
        false
    }
    /// A window would like something (`eclipse_proto::want`).
    fn wants(&mut self, _c: &mut Ctl<'_>, _id: WinId, _what: u32) {}
    fn title_changed(&mut self, _c: &mut Ctl<'_>, _id: WinId) {}
    fn tick(&mut self, _c: &mut Ctl<'_>, _now_ms: u64) {}
    /// A new configuration, as text (`file` names it in messages). On an error the policy keeps what it had and returns the
    /// first error's (line, column, message); it shows the error bar itself.
    fn config_text(&mut self, _c: &mut Ctl<'_>, _file: &str, _text: &str) -> Result<(), (u32, u32, String)> {
        Ok(())
    }
    /// What the desktop-role program has to do, taken (the compositor passes it on).
    fn take_agent_requests(&mut self) -> Vec<AgentRequest> {
        Vec::new()
    }
    /// Paint the part `clip` of the screen behind the windows (the shell's home screen); `fb` is the whole screen, `stride` pixels a row. Return false to have the
    /// compositor fill it with the background colour.
    fn paint_background(&mut self, _fb: &mut [u32], _stride: i32, _clip: Rect) -> bool {
        false
    }
    /// Paint over the windows (the system bars): the part `clip` of the screen, after every window and before the pointer.
    fn paint_overlay(&mut self, _fb: &mut [u32], _stride: i32, _clip: Rect) {}
    /// What came of starting a program the policy asked for (`AgentRequest::Exec`): whether it runs, and a line to tell the user.
    fn launch_result(&mut self, _c: &mut Ctl<'_>, _program: &str, _ok: bool, _text: &str) {}
    /// The desktop role told the compositor a program's id (for rules that match on it).
    fn program_named(&mut self, _program: Program, _name: &str) {}
    /// Which program may change the system settings (the accent colour, the device name): its id, as the program manager knows it. `None`: any program with a
    /// display connection may.
    fn settings_authority(&self) -> Option<&'static str> {
        None
    }
    /// A system setting changed (`eclipse_proto::setting`): the policy reads the new value from the `Ctl`.
    fn setting_changed(&mut self, _c: &mut Ctl<'_>, _key: u32) {}
}

/// The policy's handle on the compositor.
pub struct Ctl<'a> {
    pub(crate) st: &'a mut State,
    pub(crate) host: &'a mut dyn Host,
}

impl Ctl<'_> {
    pub fn screen(&self) -> Rect {
        Rect::new(0, 0, self.st.screen.0, self.st.screen.1)
    }
    pub fn now_ms(&self) -> u64 {
        self.host.now_ms()
    }
    /// The wall clock (ms since 1970, UTC), if the machine knows it.
    pub fn wall_ms(&self) -> Option<u64> {
        self.host.wall_ms()
    }
    pub fn pointer(&self) -> (i32, i32) {
        self.st.pointer
    }
    /// Send a KEY event to a window as if a keyboard made it (the on-screen keyboard): `st` 0 up, 1 down, 2 repeat; `ch` the character (0: none).
    pub fn send_key(&mut self, id: WinId, code: u16, st: u32, mods: u32, ch: u32) {
        self.st.send_to(self.host, id, eclipse_proto::Event { kind: eclipse_proto::ev::KEY, a: code as u32, b: st, c: mods, d: ch, ..Default::default() });
    }
    /// Send a window an event of the policy's own making (`TEXT_INPUT_END`).
    pub fn send_event(&mut self, id: WinId, kind: u32) {
        self.st.send_to(self.host, id, eclipse_proto::Event { kind, ..Default::default() });
    }
    /// The accent colour's index.
    pub fn accent(&self) -> u32 {
        self.st.values[eclipse_proto::setting::ACCENT as usize]
    }
    /// A numeric system setting (`eclipse_proto::setting`); 0 for an unknown key.
    pub fn setting(&self, key: u32) -> u32 {
        self.st.values.get(key as usize).copied().unwrap_or(0)
    }
    /// The device name.
    pub fn device_name(&self) -> String {
        let (b, n) = eclipse_proto::setting::name_bytes(self.st.name);
        String::from_utf8_lossy(&b[..n]).into_owned()
    }
    pub fn focused(&self) -> Option<WinId> {
        self.st.focus
    }
    pub fn window_at(&self, x: i32, y: i32) -> Option<WinId> {
        self.st.window_at(x, y)
    }

    pub fn info(&self, id: WinId) -> Option<WinInfo> {
        let w = self.st.win(id)?;
        Some(WinInfo {
            id: w.id,
            program: self.st.sessions.get(w.sess).and_then(|s| s.as_ref()).map_or(0, |s| s.program),
            num: w.num,
            parent: w.parent,
            title: w.title.clone(),
            outer: w.outer,
            border: w.border,
            requested: w.requested,
            min: w.min,
            max: w.max,
            mapped: w.mapped,
            hidden: w.hidden,
            state: w.state,
        })
    }

    /// A small picture of a window's last committed frame: `dw` x `dh` pixels, the window scaled to cover that and cut off at the bottom and right (the recents view's
    /// previews). None if the window has no frame yet. Each pixel averages four samples.
    pub fn thumbnail(&mut self, id: WinId, dw: usize, dh: usize) -> Option<Vec<u32>> {
        let w = self.st.win(id)?;
        if dw == 0 || dh == 0 {
            return None;
        }
        if let Some((frame, _)) = &w.list {
            // a window drawn by a command list: draw it once into a picture of its client area (on the background), then shrink that
            let client = w.client_rect();
            let (cw, ch) = (client.w.max(0) as usize, client.h.max(0) as usize);
            if cw == 0 || ch == 0 {
                return None;
            }
            let mut px = alloc::vec![self.st.look.background; cw * ch];
            let mut canvas = metallium_gfx::Canvas::new(&mut px, cw as i32, ch as i32, cw as i32);
            metallium_draw_soft::render_at(&frame.list, &metallium_draw::NoImages, &mut canvas, 0, 0);
            return Some(shrink(&px, 0, cw, ch, dw, dh));
        }
        let buf = w.shown?;
        let (bw, bh) = (buf.w as usize, buf.h as usize);
        if bw == 0 || bh == 0 {
            return None;
        }
        let base = buf.offset as usize * 1024 + w.front as usize * bw * bh;
        let pool = self.st.pool_shm(w.sess, buf.pool)?;
        let px = self.host.shm(pool)?;
        Some(shrink(px, base, bw, bh, dw, dh))
    }

    /// Every window, bottom to top.
    pub fn windows(&self) -> Vec<WinId> {
        self.st.windows.iter().map(|w| w.id).collect()
    }

    /// Put a window at `outer` (border included) with a `border` of that many pixels and these state bits. The client is asked
    /// for the new size (a CONFIGURE) only when its size or state changes; a move alone is immediate.
    pub fn place(&mut self, id: WinId, outer: Rect, border: i32, st: u32) {
        let Some(w) = self.st.win_mut(id) else { return };
        let border = border.clamp(0, (outer.w.min(outer.h) / 2 - 1).max(0));
        let old = w.outer;
        let visible = w.visible();
        w.outer = outer;
        w.border = border;
        let client = w.client_rect();
        let clamp = |v: i32, lo: u32, hi: u32| {
            let v = v.max(1) as u32;
            let v = if hi > 0 { v.min(hi) } else { v };
            // a minimum larger than the tile wins: the client keeps it and is drawn clipped (PLAN.md §4.2)
            v.max(lo).clamp(1, eclipse_proto::MAX_SIDE)
        };
        let (cw, ch) = (clamp(client.w, w.min.0, w.max.0), clamp(client.h, w.min.1, w.max.1));
        let current = w.conf.map(|c| (c.w, c.h, c.state));
        if visible && old != outer {
            self.st.damage.add(old);
            self.st.damage.add(outer);
        }
        if current != Some((cw, ch, st)) {
            let serial = self.st.next_serial();
            let w = self.st.win_mut(id).expect("still there");
            w.conf = Some(Conf { serial, w: cw, h: ch, state: st });
            w.state = st;
            self.st.write_table(self.host, id);
            self.st.send_to(self.host, id, Event { kind: ev::CONFIGURE, serial, a: cw, b: ch, c: st, ..Default::default() });
        }
    }

    /// Show a hidden (or new) page with a transition: it slides up a little while it fades in. Without animations it is just shown.
    pub fn appear(&mut self, id: WinId) {
        let animate = self.st.animations();
        let Some(w) = self.st.win_mut(id) else { return };
        w.hidden = false;
        w.fx = animate.then_some(crate::Fx { out: false, start: None });
        let o = w.outer;
        self.st.damage.add(o);
    }

    /// Hide a page with a transition: it fades out, then is hidden. Without animations it is hidden at once.
    pub fn vanish(&mut self, id: WinId) {
        let animate = self.st.animations();
        let Some(w) = self.st.win_mut(id) else { return };
        if w.hidden {
            return;
        }
        if animate && w.visible() {
            w.fx = Some(crate::Fx { out: true, start: None });
        } else {
            w.hidden = true;
            w.fx = None;
        }
        let o = w.outer;
        self.st.damage.add(o);
    }

    pub fn set_hidden(&mut self, id: WinId, hidden: bool) {
        let Some(w) = self.st.win_mut(id) else { return };
        w.fx = None;
        if w.hidden != hidden {
            w.hidden = hidden;
            let o = w.outer;
            self.st.damage.add(o);
        }
    }

    /// Give the keyboard to a window (or to nobody). The windows hear about it (FOCUS), and their borders change colour.
    pub fn focus(&mut self, id: Option<WinId>) {
        let id = id.filter(|i| self.st.win(*i).is_some());
        let old = self.st.focus;
        if old == id {
            return;
        }
        self.st.focus = id;
        for (w, on) in [(old, 0), (id, 1)] {
            if let Some(w) = w {
                if let Some(o) = self.st.win(w).map(|x| x.outer) {
                    self.st.damage.add(o);
                }
                self.st.send_to(self.host, w, Event { kind: ev::FOCUS, a: on, ..Default::default() });
            }
        }
    }

    /// Put a window (and its dialogs) on top.
    pub fn raise(&mut self, id: WinId) {
        let Some(i) = self.st.win_index(id) else { return };
        let w = self.st.windows.remove(i);
        let o = w.outer;
        self.st.windows.push(w);
        // its dialogs stay above it
        let kids: Vec<WinId> = self.st.windows.iter().filter(|c| c.parent == Some(id)).map(|c| c.id).collect();
        for k in kids {
            self.raise(k);
        }
        self.st.damage.add(o);
    }

    /// Ask a window's program to close it (CLOSE_REQUEST); the program decides.
    pub fn close(&mut self, id: WinId) {
        self.st.send_to(self.host, id, Event { kind: ev::CLOSE_REQUEST, ..Default::default() });
    }

    /// The pointer moved in the policy's name (a drag): redraw the cursor.
    pub fn damage(&mut self, r: Rect) {
        self.st.damage.add(r);
    }

    /// Show the error bar with this text, or take it away.
    pub fn set_error(&mut self, text: Option<&str>) {
        let new = text.map(String::from);
        if self.st.error != new {
            self.st.error = new;
            let bar = crate::render::error_bar(self.st.screen.0);
            self.st.damage.add(bar);
        }
    }

    pub fn set_look(&mut self, l: crate::Look) {
        if self.st.look != l {
            self.st.look = l;
            let s = self.screen();
            self.st.damage.add(s);
        }
    }
}

/// A plain floating window manager: new windows at their requested size, centred (cascading), dialogs over their owner; click to
/// focus and raise; fullscreen on request. The compositor's own default, and the reference for the `Policy` contract in tests.
#[derive(Default)]
pub struct FloatingPolicy {
    placed: u32,
    /// Where a fullscreen window was before.
    restore: Vec<(WinId, Rect)>,
}

pub const FLOATING_BORDER: i32 = 2;

impl Policy for FloatingPolicy {
    fn created(&mut self, c: &mut Ctl<'_>, id: WinId) {
        let Some(i) = c.info(id) else { return };
        let (w, h) = (i.requested.0 as i32 + 2 * FLOATING_BORDER, i.requested.1 as i32 + 2 * FLOATING_BORDER);
        let s = c.screen();
        let around = i.parent.and_then(|p| c.info(p)).map_or(s, |p| p.outer);
        let step = if i.parent.is_some() { 0 } else { (self.placed % 8) as i32 * 24 };
        self.placed += 1;
        let (cx, cy) = around.center();
        let r = Rect::new(cx - w / 2 + step, cy - h / 2 + step, w, h);
        c.place(id, r, FLOATING_BORDER, 0);
        c.focus(Some(id));
        c.raise(id);
    }

    fn destroyed(&mut self, c: &mut Ctl<'_>, id: WinId) {
        self.restore.retain(|(w, _)| *w != id);
        if c.focused().is_none() {
            let top = c.windows().into_iter().rev().find(|w| c.info(*w).is_some_and(|i| i.mapped && !i.hidden));
            c.focus(top);
        }
    }

    fn button(&mut self, c: &mut Ctl<'_>, _button: u8, down: bool, x: i32, y: i32, _mods: u32) -> bool {
        if down {
            if let Some(w) = c.window_at(x, y) {
                c.focus(Some(w));
                c.raise(w);
            }
        }
        false
    }

    fn wants(&mut self, c: &mut Ctl<'_>, id: WinId, what: u32) {
        let Some(i) = c.info(id) else { return };
        match what {
            want::FULLSCREEN if i.state & state::FULLSCREEN == 0 => {
                self.restore.push((id, i.outer));
                let s = c.screen();
                c.place(id, s, 0, state::FULLSCREEN);
                c.raise(id);
            }
            want::NOT_FULLSCREEN if i.state & state::FULLSCREEN != 0 => {
                let back = self.restore.iter().position(|(w, _)| *w == id).map(|p| self.restore.remove(p).1);
                c.place(id, back.unwrap_or(i.outer), FLOATING_BORDER, 0);
            }
            _ => {}
        }
    }
}

/// The `bw` x `bh` picture at `base` in `px`, scaled to cover `dw` x `dh` and cut off at the bottom and right. Each pixel averages four samples.
fn shrink(px: &[u32], base: usize, bw: usize, bh: usize, dw: usize, dh: usize) -> Vec<u32> {
    // source pixels per destination pixel, in 1/256ths: the larger of the two fits, so the picture is covered
    let step = (bw * 256 / dw).min(bh * 256 / dh).max(1);
    let at = |x: usize, y: usize| px.get(base + y.min(bh - 1) * bw + x.min(bw - 1)).copied().unwrap_or(0);
    let mut out = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        for x in 0..dw {
            let (sx0, sy0) = (x * step / 256, y * step / 256);
            let (sx1, sy1) = (((x * step) + step / 2) / 256, ((y * step) + step / 2) / 256);
            let mut sum = [0u32; 3];
            for c in [at(sx0, sy0), at(sx1, sy0), at(sx0, sy1), at(sx1, sy1)] {
                sum[0] += (c >> 16) & 255;
                sum[1] += (c >> 8) & 255;
                sum[2] += c & 255;
            }
            out.push(0xFF00_0000 | (sum[0] / 4) << 16 | (sum[1] / 4) << 8 | sum[2] / 4);
        }
    }
    out
}
