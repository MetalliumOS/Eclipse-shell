//! settings: the Settings page. A list of sections (Personalise, Display, Sound, Network, ...); a tap opens one, Back (or the "Settings" line over its title) comes
//! back. Each section is a form (`eclipse_ui::form`): what the system can do changes at once for every program (the compositor passes it on as SETTING events)
//! and is kept in `/data/settings.conf` (`conf`); what it cannot do yet is shown dimmed with a note saying so. The page scrolls by dragging.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::setting as k;
use eclipse_proto::{ev, want};
use eclipse_ui::fonts::Fonts;
use eclipse_ui::form::{Form, Hit, Row};
use eclipse_ui::metrics::Metrics;
use eclipse_ui::scroll::Scroller;
use eclipse_ui::theme::{Palette, ACCENTS, ON_ACCENT};
use eclipse_ui::widgets::{Outcome, TextField};
use eclipse_ui::metro::face_of;
use metallium_draw::{CommandList, Full, Rect as GRect};
use metallium_gfx::Rect;
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../conf.rs"]
mod conf;
#[allow(dead_code)]
#[path = "../settings/sections.rs"]
mod sections;
#[allow(dead_code)]
#[path = "../sysinfo.rs"]
mod sysinfo;

use sections::{Facts, Id, Section};

/// A press that moved less than this (pixels) is a tap, not the start of a scroll.
const SLOP: i32 = 12;
/// The time-zone stepper moves by half an hour.
const ZONE_STEP: i32 = 30;
/// How long a power row stays armed after its first tap (ms).
const ARMED_MS: u32 = 4000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Index,
    Section(Section),
    /// A program's page, from the list of programs (an index into `Facts::programs`).
    Program(usize),
    /// Security & accounts > Change passphrase.
    Passphrase,
    /// Date & time > Set date and time by hand.
    SetTime,
    /// Network & internet > Static address and name server.
    StaticIp,
}

impl View {
    /// Where Back goes.
    fn parent(self) -> Option<View> {
        match self {
            View::Index => None,
            View::Section(_) => Some(View::Index),
            View::Program(_) => Some(View::Section(Section::Programs)),
            View::Passphrase => Some(View::Section(Section::Security)),
            View::SetTime => Some(View::Section(Section::DateTime)),
            View::StaticIp => Some(View::Section(Section::Network)),
        }
    }
}

impl View {
    /// The headings over the text fields of a page that is a form (none: a list of rows).
    fn heads(self) -> &'static [&'static str] {
        match self {
            View::Passphrase => &["Current passphrase", "New passphrase", "New passphrase again"],
            View::SetTime => &["Date (year-month-day)", "Time (hour:minute, 24-hour)"],
            View::StaticIp => &["Address (like 192.168.1.20)", "Subnet mask (like 255.255.255.0)", "Gateway (empty: none)", "Name server (empty: none)"],
            _ => &[],
        }
    }

    fn button(self) -> &'static str {
        match self {
            View::SetTime => "Set date and time",
            View::StaticIp => "Use this address",
            _ => "Change passphrase",
        }
    }
}

/// What the passphrase page last said about the change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PassResult {
    Changed,
    Wrong,
    Mismatch,
    Empty,
    Refused,
    Failed,
    /// The time page: set, or not a date or time.
    TimeSet,
    TimeBad,
    /// The network page: set by hand, DHCP asked for again, not an address that can work.
    NetSet,
    NetDhcp,
    NetBad,
    /// Not an administrator's session: the clock and the network address are for administrators.
    AdminOnly,
}

/// The longest passphrase, in characters (the protocol limits it in bytes).
const PASS_CHARS: usize = 64;

struct Page {
    w: i32,
    h: i32,
    view: View,
    conf: conf::Conf,
    /// The numeric settings, by key (what the compositor was last told).
    values: [u32; k::KEY_LIMIT],
    name: TextField,
    /// The name as last saved and announced: the field is saved when it loses the keyboard if it differs.
    name_saved: String,
    saved: Option<bool>,
    /// The passphrase page: current, new and new again; which has the keyboard; what the last try said.
    pass: [TextField; 4],
    pass_focus: Option<usize>,
    pass_result: Option<PassResult>,
    facts: Facts,
    /// The minute the facts were made in (the clock is redrawn when it changes).
    facts_minute: u64,
    /// When the armed power row was armed (`sysinfo::now_ms`).
    armed_at: u32,
    scroll: Scroller,
    /// Where the pointer went down (page coordinates), whether it has become a scroll, and the last point and time for the speed.
    press: Option<(i32, i32)>,
    scrolling: bool,
    last: (i32, u32),
    speed: i32,
    /// The whole display (the page is the part above the bar).
    screen: (i32, i32),
}

/// The geometry of the page for the current size and view, with `y` still unscrolled.
struct Layout {
    m: Metrics,
    f: Fonts,
    /// The "Settings" line over a section's title (a tap goes back).
    crumb: Option<Rect>,
    title_y: i32,
    /// Personalise only: the name field and the accent swatches.
    field: Option<Rect>,
    swatches: Vec<Rect>,
    /// The passphrase page: its three fields and its button.
    pass_fields: Vec<Rect>,
    pass_button: Option<Rect>,
    /// The network page's second button (back to DHCP).
    pass_button2: Option<Rect>,
    /// Where the form starts.
    form_y: i32,
    content: i32,
}

/// Milliseconds since 1970 (UTC), if the machine knows the date.
fn wall_ms() -> Option<u64> {
    let t = metallium_programs::time::SystemTime::now()?;
    Some(t.duration_since(metallium_programs::time::UNIX_EPOCH).as_millis() as u64)
}

impl Page {
    fn v(&self, key: u32) -> u32 {
        self.values.get(key as usize).copied().unwrap_or(0)
    }

    fn pal(&self) -> Palette {
        Palette::new(self.v(k::THEME), self.v(k::HIGH_CONTRAST) != 0)
    }

    fn accent(&self) -> u32 {
        ACCENTS[self.v(k::ACCENT) as usize % ACCENTS.len()]
    }

    fn form(&self, l: &Layout) -> Form {
        Form { x: l.m.margin, w: self.w - 2 * l.m.margin, fonts: l.f, pal: self.pal(), accent: self.accent() }
    }

    fn rows(&self) -> Vec<(Id, Row<'_>)> {
        match self.view {
            View::Index => sections::index(),
            View::Section(s) => sections::rows(s, &|key| self.v(key), &self.facts),
            View::Passphrase | View::SetTime | View::StaticIp => Vec::new(),
            View::Program(i) => self.facts.programs.as_ref().and_then(|l| l.get(i)).map_or_else(Vec::new, sections::program_rows),
        }
    }

    fn layout(&self) -> Layout {
        let m = Metrics::for_screen(self.w, self.h);
        let f = Fonts::sized(&m, self.v(k::TEXT_SIZE));
        // the Metro header, as everywhere in the system: "SETTINGS" over a section's title (a tap on it goes back), the title alone on the index
        let title_y = m.margin;
        let h = eclipse_ui::metro::header(&m, &f, title_y, self.caps(), &self.title());
        let crumb = h.caps;
        let mut y = h.bottom;
        let mut field = None;
        let mut swatches = Vec::new();
        if self.view == View::Section(Section::Personalise) {
            y += f.small.line_height() + 6; // the "Device name" heading
            let field_h = (f.body.line_height() * 2).max(56);
            field = Some(Rect::new(m.margin, y, self.w - 2 * m.margin, field_h));
            y += field_h + f.small.line_height() + 8; // (room for "Saved" under it)
            y += f.small.line_height() + 6; // the "Accent colour" heading
            let per_row = if self.w > self.h { 8 } else { 4 };
            let size = ((self.w - 2 * m.margin - (per_row - 1) * m.gutter) / per_row).clamp(36, 96);
            for i in 0..ACCENTS.len() as i32 {
                let (col, row) = (i % per_row, i / per_row);
                swatches.push(Rect::new(m.margin + col * (size + m.gutter), y + row * (size + m.gutter), size, size));
            }
            y += (ACCENTS.len() as i32 + per_row - 1) / per_row * (size + m.gutter) - m.gutter + m.margin / 2;
        }
        let mut pass_fields = Vec::new();
        let mut pass_button = None;
        let mut pass_button2 = None;
        if !self.view.heads().is_empty() {
            let field_h = (f.body.line_height() * 2).max(56);
            for _ in self.view.heads() {
                y += f.small.line_height() + 6; // the heading over the field
                pass_fields.push(Rect::new(m.margin, y, self.w - 2 * m.margin, field_h));
                y += field_h + 10;
            }
            y += m.margin / 2;
            pass_button = Some(Rect::new(m.margin, y, self.w - 2 * m.margin, field_h));
            if self.view == View::StaticIp {
                y += field_h + 10;
                pass_button2 = Some(Rect::new(m.margin, y, self.w - 2 * m.margin, field_h));
            }
            y += field_h + 12 + f.small.line_height() * 2; // (room for what it says)
        }
        let mut l = Layout { m, f, crumb, title_y, field, swatches, pass_fields, pass_button, pass_button2, form_y: y, content: 0 };
        let rows = self.rows();
        let only: Vec<Row<'_>> = rows.iter().map(|(_, r)| *r).collect();
        l.content = y + self.form(&l).total(&only) + m.margin;
        l
    }

    /// The small line over the title: the program's name, on a section's page.
    fn caps(&self) -> Option<&'static str> {
        match self.view {
            View::Index => None,
            View::Section(_) => Some("Settings"),
            View::Program(_) => Some("Programs"),
            View::Passphrase => Some("Security"),
            View::SetTime => Some("Date & time"),
            View::StaticIp => Some("Network & internet"),
        }
    }

    fn title(&self) -> String {
        match self.view {
            View::Index => String::from("Settings"),
            View::Section(s) => String::from(s.title()),
            View::Program(i) => self.facts.programs.as_ref().and_then(|l| l.get(i)).map_or_else(|| String::from("Program"), |p| p.name.clone()),
            View::Passphrase => String::from("Passphrase"),
            View::SetTime => String::from("Set time"),
            View::StaticIp => String::from("Static address"),
        }
    }

    fn fit_scroll(&mut self) {
        let l = self.layout();
        self.scroll.set_content(l.content, self.h);
    }

    /// Read what the rows show from the system again.
    fn refresh_facts(&mut self) {
        let zone = k::zone_minutes(self.v(k::TIME_ZONE));
        let now = wall_ms();
        self.facts.time = now.map(|t| (eclipse_ui::time::clock_text(t, zone, self.v(k::CLOCK_24H) != 0), eclipse_ui::time::date_text(t, zone)));
        self.facts_minute = now.map_or(0, |t| t / 60_000);
        self.facts.zone = eclipse_ui::time::zone_text(zone);
        self.facts.about = sysinfo::rows(self.screen);
        self.facts.space = metallium_programs::fs::space().ok();
        self.facts.space_text = self.facts.space.map_or_else(String::new, |(free, total)| alloc::format!("{} of {}", size_text(total.saturating_sub(free)), size_text(total)));
        if self.view == View::Section(Section::Network) {
            self.facts.ethernet = ethernet();
        }
        if matches!(self.view, View::Section(Section::Programs) | View::Program(_)) {
            self.facts.programs = programs();
        }
    }

    fn open(&mut self, v: View) {
        self.view = v;
        self.facts.armed = None;
        self.facts.power_refused = false;
        self.forget_passphrases();
        self.refresh_facts();
        // the time page starts from what the clock says (in the zone)
        for (i, f) in self.pass.iter_mut().enumerate() {
            f.masked = v == View::Passphrase;
            let _ = i;
        }
        if v == View::StaticIp {
            if let Ok(c) = metallium_programs::net::config() {
                self.pass[0].set_text(&alloc::format!("{}", c.addr));
                self.pass[1].set_text(&alloc::format!("{}", c.mask));
                self.pass[2].set_text(&c.gateway.map_or(String::new(), |g| alloc::format!("{g}")));
                self.pass[3].set_text(&c.dns.map_or(String::new(), |d| alloc::format!("{d}")));
            }
        }
        if v == View::SetTime {
            let zone = k::zone_minutes(self.v(k::TIME_ZONE));
            if let Some(t) = wall_ms() {
                let date = eclipse_ui::time::date_iso(t, zone);
                let clock = eclipse_ui::time::clock_text(t, zone, true);
                self.pass[0].set_text(&date);
                self.pass[1].set_text(&clock);
            }
        }
        self.scroll = Scroller::new(0, self.h, 0);
        self.fit_scroll();
    }

    /// Forget what was typed on the passphrase page.
    fn forget_passphrases(&mut self) {
        for f in self.pass.iter_mut() {
            f.clear();
            f.focused = false;
        }
        self.pass_focus = None;
        self.pass_result = None;
    }

    /// A tap on the passphrase page: a field takes the keyboard, the button tries the change, the line over the title goes back. Returns whether the keyboard should be up.
    fn tap_passphrase(&mut self, conn: &mut Connection, t: &mut OsTransport, l: &Layout, x: i32, y: i32) -> bool {
        for (i, r) in l.pass_fields.iter().enumerate() {
            if r.contains(x, y) {
                for (j, f) in self.pass.iter_mut().enumerate() {
                    f.focused = j == i;
                }
                self.pass_focus = Some(i);
                self.pass[i].tap(l.f.body, x - r.x - r.h / 4);
                return true;
            }
        }
        self.pass_focus = None;
        self.pass.iter_mut().for_each(|f| f.focused = false);
        if l.crumb.is_some_and(|r| r.inflate(8).contains(x, y)) {
            if let Some(parent) = self.view.parent() {
                self.open(parent);
            }
        } else if l.pass_button.is_some_and(|b| b.contains(x, y)) {
            self.submit_form(conn, t);
        } else if l.pass_button2.is_some_and(|b| b.contains(x, y)) {
            self.use_dhcp();
        }
        false
    }

    /// The button (or Enter in the last field) of a form page.
    fn submit_form(&mut self, conn: &mut Connection, t: &mut OsTransport) {
        if self.view == View::StaticIp {
            self.set_static();
        } else if self.view == View::SetTime {
            self.set_time(conn, t);
        } else {
            self.change_passphrase(conn, t);
        }
    }

    /// Use the address typed on the network page (the network service checks that it can work).
    fn set_static(&mut self) {
        use metallium_programs::io::ErrorKind;
        use metallium_programs::net::{self, Ipv4Addr};
        let opt = |s: &str| -> Result<Option<Ipv4Addr>, ()> { if s.trim().is_empty() { Ok(None) } else { Ipv4Addr::parse(s.trim()).map(Some).ok_or(()) } };
        let parsed = (Ipv4Addr::parse(self.pass[0].text().trim()), Ipv4Addr::parse(self.pass[1].text().trim()), opt(self.pass[2].text()), opt(self.pass[3].text()));
        self.pass_result = Some(match parsed {
            (Some(addr), Some(mask), Ok(gateway), Ok(dns)) => match net::configure(Some(&net::Config { addr, mask, gateway, dns })) {
                Ok(()) => PassResult::NetSet,
                Err(e) if e.kind == ErrorKind::PermissionDenied => PassResult::AdminOnly,
                Err(_) => PassResult::NetBad,
            },
            _ => PassResult::NetBad,
        });
        self.refresh_facts();
    }

    /// Go back to an address from DHCP.
    fn use_dhcp(&mut self) {
        self.pass_result = Some(match metallium_programs::net::configure(None) {
            Ok(()) => PassResult::NetDhcp,
            Err(_) => PassResult::AdminOnly,
        });
        self.refresh_facts();
    }

    /// Set the machine's date and time from what was typed (read in the time zone shown).
    fn set_time(&mut self, conn: &mut Connection, t: &mut OsTransport) {
        let zone = k::zone_minutes(self.v(k::TIME_ZONE));
        self.pass_result = Some(match eclipse_ui::time::parse_local(self.pass[0].text(), self.pass[1].text(), zone) {
            None => PassResult::TimeBad,
            Some(ms) => match conn.set_time(t, ms) {
                Ok(()) => PassResult::TimeSet,
                Err(eclipse_proto::E_INVAL) => PassResult::TimeBad,
                Err(_) => PassResult::AdminOnly,
            },
        });
    }

    /// Ask the session service (through the compositor) to change the passphrase. What was typed is forgotten as soon as it has been sent.
    fn change_passphrase(&mut self, conn: &mut Connection, t: &mut OsTransport) {
        let (cur, new, again) = (self.pass[0].text(), self.pass[1].text(), self.pass[2].text());
        if cur.is_empty() || new.is_empty() {
            self.pass_result = Some(PassResult::Empty);
            return;
        }
        if new != again {
            self.pass_result = Some(PassResult::Mismatch);
            return;
        }
        let r = conn.change_passphrase(t, cur, new);
        self.pass_result = Some(match r {
            Ok(()) => PassResult::Changed,
            Err(eclipse_proto::E_AUTH) => PassResult::Wrong,
            Err(eclipse_proto::E_PERM) => PassResult::Refused,
            Err(_) => PassResult::Failed,
        });
        // (whatever the answer, the current passphrase is gone; after a success the new one is too)
        self.pass[0].clear();
        if r.is_ok() {
            self.pass[1].clear();
            self.pass[2].clear();
        }
    }

    /// The page as a command list, which the program sends to the compositor to draw.
    fn record(&self) -> Result<CommandList, Full> {
        let l = self.layout();
        let pal = self.pal();
        let accent = self.accent();
        let oy = self.scroll.pixel();
        let g = |r: Rect| GRect::new(r.x, r.y, r.w, r.h);
        let mut d = CommandList::new();
        d.fill(GRect::new(0, 0, self.w, self.h), pal.background)?;
        let h = eclipse_ui::metro::header(&l.m, &l.f, l.title_y + oy, self.caps(), &self.title());
        eclipse_ui::metro::record_header(&mut d, &l.m, &l.f, &pal, &h, l.title_y + oy, self.caps(), &self.title())?;
        if let Some(field) = l.field {
            let small = face_of(l.f.small);
            let heading = |d: &mut CommandList, y: i32, s: &str| d.label(l.m.margin, y + oy, small, accent, 255, s);
            heading(&mut d, field.y - l.f.small.line_height() - 6, "Device name")?;
            self.name.record_in(&mut d, field.translate(0, oy), l.f.body, accent, conf::DEFAULT_NAME, &pal)?;
            if let Some(ok) = self.saved {
                let s = if ok { "Saved" } else { "Could not save" };
                let x = self.w - l.m.margin - l.f.small.width(s);
                d.label(x, field.bottom() + 4 + oy, small, if ok { ACCENTS[1] } else { 0xE51400 }, 255, s)?;
            }
            if let Some(first) = l.swatches.first() {
                heading(&mut d, first.y - l.f.small.line_height() - 6, "Accent colour")?;
            }
            for (i, s) in l.swatches.iter().enumerate() {
                let r = s.translate(0, oy);
                d.fill(g(r), ACCENTS[i])?;
                if i == self.v(k::ACCENT) as usize {
                    // the chosen swatch: a frame in the text colour
                    let t = 3;
                    for b in [Rect::new(r.x, r.y, r.w, t), Rect::new(r.x, r.bottom() - t, r.w, t), Rect::new(r.x, r.y, t, r.h), Rect::new(r.right() - t, r.y, t, r.h)] {
                        d.fill(g(b), pal.foreground)?;
                    }
                }
            }
        }
        if !self.view.heads().is_empty() {
            let small = face_of(l.f.small);
            for (i, (r, head)) in l.pass_fields.iter().zip(self.view.heads().iter().copied()).enumerate() {
                d.label(l.m.margin, r.y - l.f.small.line_height() - 6 + oy, small, accent, 255, head)?;
                self.pass[i].record_in(&mut d, r.translate(0, oy), l.f.body, accent, "", &pal)?;
            }
            if let Some(b) = l.pass_button {
                let b = b.translate(0, oy);
                d.fill(g(b), accent)?;
                let w = l.f.body.width(self.view.button());
                d.label(b.x + (b.w - w) / 2, b.y + (b.h - l.f.body.line_height()) / 2, face_of(l.f.body), ON_ACCENT, 255, self.view.button())?;
                if let Some(b2) = l.pass_button2 {
                    let b2 = b2.translate(0, oy);
                    d.fill(g(b2), pal.panel_active)?;
                    let label = "Ask DHCP for an address instead";
                    let w = l.f.body.width(label);
                    d.label(b2.x + (b2.w - w) / 2, b2.y + (b2.h - l.f.body.line_height()) / 2, face_of(l.f.body), pal.foreground, 255, label)?;
                }
                if let Some(res) = self.pass_result {
                    let b = l.pass_button2.map_or(b, |b2| b2.translate(0, oy));
                    let (text, colour) = match res {
                        PassResult::Changed => ("Passphrase changed.", ACCENTS[1]),
                        PassResult::Wrong => ("The current passphrase is wrong.", 0xE51400),
                        PassResult::Mismatch => ("The two new passphrases are not the same.", 0xE51400),
                        PassResult::Empty => ("Type the current and the new passphrase.", 0xE51400),
                        PassResult::AdminOnly => ("Only an administrator can change this.", 0xE51400),
                        PassResult::Refused => ("Not allowed here.", 0xE51400),
                        PassResult::TimeSet => ("Date and time set.", ACCENTS[1]),
                        PassResult::TimeBad => ("That is not a date and time (2024 to 2100).", 0xE51400),
                        PassResult::NetSet => ("Address set. It is used at once.", ACCENTS[1]),
                        PassResult::NetDhcp => ("Asking for an address.", ACCENTS[1]),
                        PassResult::NetBad => ("That cannot work: check the address, the mask and that the gateway is on the same network.", 0xE51400),
                        PassResult::Failed => ("Could not change it (at most 64 bytes).", 0xE51400),
                    };
                    d.label(l.m.margin, b.bottom() + 8, small, colour, 255, text)?;
                }
            }
        }
        let rows = self.rows();
        let only: Vec<Row<'_>> = rows.iter().map(|(_, r)| *r).collect();
        self.form(&l).record(&mut d, &only, l.form_y + oy, Rect::new(0, 0, self.w, self.h))?;
        Ok(d)
    }

    /// A tap on Restart or Shut down: the first arms the row, a second on the same row within [`ARMED_MS`] does it. When it works the call does not return.
    fn power(&mut self, conn: &mut Connection, t: &mut OsTransport, id: Id, armed_before: Option<Id>) {
        let fresh = sysinfo::now_ms().wrapping_sub(self.armed_at) < ARMED_MS;
        if armed_before == Some(id) && fresh {
            let what = if id == Id::Restart { eclipse_proto::power::RESTART } else { eclipse_proto::power::OFF };
            self.facts.power_refused = conn.power(t, what).is_err();
        } else {
            self.facts.armed = Some(id);
            self.armed_at = sysinfo::now_ms();
            self.facts.power_refused = false;
        }
    }

    /// Flip one permission of the program whose page is open: the program manager keeps what the user takes away (from the program's next start).
    fn set_permission(&mut self, bit: u8) {
        let View::Program(i) = self.view else { return };
        let Some(p) = self.facts.programs.as_ref().and_then(|l| l.get(i)) else { return };
        let off = (p.off ^ bit) & p.declared;
        if !metallium_programs::ctl::set_policy(&p.id, off) {
            println!("[settings] the program manager refused to change {}", p.id);
        }
        // (what the manager says now, not what was asked: a refusal leaves the switch where it was)
        self.facts.programs = programs();
    }

    /// Change a numeric setting: keep it, and tell the compositor (which tells everyone).
    fn set(&mut self, conn: &mut Connection, t: &mut OsTransport, key: u32, value: u32) {
        if self.v(key) == value {
            return;
        }
        self.values[key as usize] = value;
        self.conf.set_number(key, value);
        if let Err(e) = conn.set_setting(t, key, value) {
            println!("[settings] the compositor refused setting {key} = {value}: {e}");
        }
        if matches!(key, k::TIME_ZONE | k::CLOCK_24H) {
            self.refresh_facts();
        }
    }

    /// A tap at page point (x, y). Returns whether the keyboard should be up, and whether the name field was left.
    fn tap(&mut self, conn: &mut Connection, t: &mut OsTransport, x: i32, y: i32) -> (bool, bool) {
        // (a power row armed by the last tap stays armed for this one only)
        let armed_before = self.facts.armed.take();
        let l = self.layout();
        let y = y - self.scroll.pixel();
        if !self.view.heads().is_empty() {
            let keyboard = self.tap_passphrase(conn, t, &l, x, y);
            self.fit_scroll();
            return (keyboard, false);
        }
        if let Some(f) = l.field.filter(|f| f.contains(x, y)) {
            self.name.focused = true;
            self.name.tap(l.f.body, x - f.x - f.h / 4);
            self.saved = None;
            return (true, false);
        }
        let leaving = self.name.focused;
        self.name.focused = false;
        if l.crumb.is_some_and(|r| r.inflate(8).contains(x, y)) {
            if let Some(parent) = self.view.parent() {
                self.open(parent);
            }
            return (false, leaving);
        }
        if let Some(i) = l.swatches.iter().position(|s| s.contains(x, y)) {
            self.set(conn, t, k::ACCENT, i as u32);
            return (false, leaving);
        }
        let found = {
            let rows = self.rows();
            let only: Vec<Row<'_>> = rows.iter().map(|(_, r)| *r).collect();
            self.form(&l).hit(&only, l.form_y, x, y).map(|(i, hit)| (rows[i].0, hit))
        };
        let Some((id, hit)) = found else { return (false, leaving) };
        let flip = |p: &Page, key: u32| (p.v(key) == 0) as u32;
        match (id, hit) {
            (Id::Open(s), _) => self.open(View::Section(s)),
            (Id::Program(i), _) => self.open(View::Program(i)),
            (Id::ChangePassphrase, _) => self.open(View::Passphrase),
            (Id::SetTime, _) => self.open(View::SetTime),
            (Id::StaticIp, _) => self.open(View::StaticIp),
            (Id::Perm(bit), Hit::Toggle) => self.set_permission(bit),
            (Id::Restart | Id::ShutDown, Hit::Row) => self.power(conn, t, id, armed_before),
            (Id::Theme, Hit::Choose(n)) => self.set(conn, t, k::THEME, n as u32),
            (Id::Timeout, Hit::Choose(n)) => self.set(conn, t, k::SCREEN_TIMEOUT, sections::TIMEOUTS[n].0),
            (Id::TextSize, Hit::Choose(n)) => self.set(conn, t, k::TEXT_SIZE, n as u32),
            (Id::ReduceMotion, Hit::Toggle) => self.set(conn, t, k::REDUCE_MOTION, flip(self, k::REDUCE_MOTION)),
            (Id::HighContrast, Hit::Toggle) => self.set(conn, t, k::HIGH_CONTRAST, flip(self, k::HIGH_CONTRAST)),
            (Id::Clock24, Hit::Toggle) => self.set(conn, t, k::CLOCK_24H, flip(self, k::CLOCK_24H)),
            (Id::Zone, Hit::Step(d)) => {
                let (lo, hi) = (k::zone_minutes(0), k::zone_minutes(k::ZONE_MAX));
                let next = eclipse_ui::time::zone_step(k::zone_minutes(self.v(k::TIME_ZONE)), d, ZONE_STEP, lo, hi);
                self.set(conn, t, k::TIME_ZONE, k::zone_value(next));
            }
            _ => {}
        }
        // (the text size changes every height on the page)
        self.fit_scroll();
        (false, leaving)
    }

    /// The field lost the keyboard (Enter, a tap elsewhere, Back, Home, closing): keep what was typed. Returns the name to tell the compositor, if it changed. An empty name
    /// puts the saved one back.
    fn commit_name(&mut self) -> Option<String> {
        self.name.focused = false;
        let typed: String = self.name.text().trim().into();
        if typed.is_empty() {
            self.name.set_text(&self.name_saved.clone());
            return None;
        }
        if typed == self.name_saved {
            return None;
        }
        let ok = self.conf.set_name(&typed);
        self.saved = Some(ok);
        if ok {
            self.name_saved = typed.clone();
            Some(typed)
        } else {
            None
        }
    }
}

/// The installed programs and what each may do (what its manifest declares less what the user has taken away), from the program manager.
fn programs() -> Option<Vec<sections::Program>> {
    use metallium_programs::ctl;
    let list = ctl::installed();
    if list.is_empty() {
        return None;
    }
    let names = |bits: u8| ctl::PERMISSIONS.iter().filter(|(b, _, _)| bits & b != 0).map(|(_, n, _)| *n).collect::<Vec<_>>().join(", ");
    Some(
        list.into_iter()
            .map(|(id, name)| {
                let (declared, off, may) = match ctl::policy(&id) {
                    Some(p) => {
                        let mut s = match p.effective() {
                            0 => String::from("Nothing"),
                            bits => names(bits),
                        };
                        if p.off != 0 {
                            s.push_str(&alloc::format!(" (taken away: {})", names(p.off)));
                        }
                        (p.declared, p.off, s)
                    }
                    None => (0, 0, String::from("Unknown")),
                };
                sections::Program { id, name, declared, off, may }
            })
            .collect(),
    )
}

/// The Ethernet connection as rows, from the network service.
fn ethernet() -> Vec<(&'static str, String)> {
    use metallium_programs::io::ErrorKind;
    match metallium_programs::net::config() {
        Ok(c) => {
            let prefix = u32::from_be_bytes(c.mask.0).count_ones();
            let mut rows = alloc::vec![("Status", String::from("Connected")), ("Address", alloc::format!("{}/{prefix}", c.addr))];
            rows.push(("Gateway", c.gateway.map_or(String::from("None"), |g| alloc::format!("{g}"))));
            rows.push(("Name server", c.dns.map_or(String::from("None"), |d| alloc::format!("{d}"))));
            rows.push(("Configured by", String::from(if metallium_programs::net::is_static().unwrap_or(false) { "You (static address)" } else { "DHCP" })));
            rows
        }
        Err(e) if e.kind == ErrorKind::AddrNotAvailable => alloc::vec![("Status", String::from("Waiting for an address (DHCP)"))],
        Err(e) if e.kind == ErrorKind::PermissionDenied => alloc::vec![("Status", String::from("Settings may not ask the network service"))],
        Err(e) => alloc::vec![("Status", alloc::format!("No network ({e:?})"))],
    }
}

/// A size as people read it: "812 MiB", "1.2 GiB".
fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    if bytes >= GIB {
        alloc::format!("{}.{} GiB", bytes / GIB, bytes % GIB * 10 / GIB)
    } else {
        alloc::format!("{} MiB", bytes / MIB)
    }
}

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[settings] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Settings");
    let conf = conf::Conf::load();
    let mut values = [0u32; k::KEY_LIMIT];
    for (_, key) in conf::NUMBERS {
        values[key as usize] = conf.number(key);
    }
    let name = conf.name();
    let mut page = Page {
        w: sw as i32,
        h: sh as i32,
        view: View::Index,
        conf,
        values,
        name: TextField::with_text(conf::NAME_MAX, &name),
        name_saved: name,
        saved: None,
        pass: [TextField::secret(PASS_CHARS), TextField::secret(PASS_CHARS), TextField::secret(PASS_CHARS), TextField::new(PASS_CHARS)],
        pass_focus: None,
        pass_result: None,
        facts: Facts::default(),
        facts_minute: 0,
        armed_at: 0,
        scroll: Scroller::new(0, sh as i32, 0),
        press: None,
        scrolling: false,
        last: (0, 0),
        speed: 0,
        screen: (sw as i32, sh as i32),
    };
    page.open(View::Index);
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            match e.kind {
                ev::CONFIGURE => {
                    page.w = e.a as i32;
                    page.h = e.b as i32;
                    page.fit_scroll();
                    redraw = true;
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    page.press = Some((e.c as i32, e.d as i32));
                    page.scrolling = false;
                    page.last = (e.d as i32, e.time);
                    page.speed = 0;
                }
                ev::POINTER_MOTION => {
                    if let Some((px, py)) = page.press {
                        let (x, y) = (e.a as i32, e.b as i32);
                        if !page.scrolling && ((y - py).abs() > SLOP || (x - px).abs() > SLOP) {
                            page.scrolling = true;
                        }
                        if page.scrolling {
                            let dt = e.time.saturating_sub(page.last.1).max(1) as i32;
                            page.speed = (y - page.last.0) * 1000 / dt;
                            page.scroll.drag((y - page.last.0) * 256, sysinfo::now_ms());
                            page.last = (y, e.time);
                            redraw = true;
                        }
                    }
                }
                ev::POINTER_BUTTON if e.a == 1 && e.b == 0 => {
                    if let Some((x, y)) = page.press.take() {
                        if page.scrolling {
                            page.scroll.release(page.speed, sysinfo::now_ms());
                        } else {
                            let (keyboard, left_field) = page.tap(&mut conn, &mut t, x, y);
                            if left_field {
                                // (the field was left without Enter: it is saved all the same)
                                page.name.focused = true;
                                if let Some(n) = page.commit_name() {
                                    let _ = conn.set_name(&mut t, &n);
                                }
                            }
                            let _ = conn.want(&mut t, num, if keyboard { want::TEXT_INPUT } else { want::NO_TEXT_INPUT });
                        }
                        redraw = true;
                    }
                }
                ev::POINTER_WHEEL => {
                    page.scroll.jump(e.a as i32 * 3 * 24);
                    redraw = true;
                }
                ev::KEY if e.b != 0 && !page.view.heads().is_empty() && page.pass_focus.is_some() => {
                    let i = page.pass_focus.unwrap_or(0);
                    match page.pass[i].key(e.a, e.d) {
                        // Enter: on to the next field, or (in the last) try the change
                        Outcome::Submit if i + 1 < page.view.heads().len() => {
                            page.pass[i].focused = false;
                            page.pass[i + 1].focused = true;
                            page.pass_focus = Some(i + 1);
                            redraw = true;
                        }
                        Outcome::Submit => {
                            page.pass[i].focused = false;
                            page.pass_focus = None;
                            let _ = conn.want(&mut t, num, want::NO_TEXT_INPUT);
                            page.submit_form(&mut conn, &mut t);
                            redraw = true;
                        }
                        Outcome::Changed => {
                            page.pass_result = None;
                            redraw = true;
                        }
                        Outcome::Ignored => {}
                    }
                }
                ev::KEY if e.b != 0 && page.name.focused => match page.name.key(e.a, e.d) {
                    Outcome::Submit => {
                        if let Some(n) = page.commit_name() {
                            let _ = conn.set_name(&mut t, &n);
                        }
                        let _ = conn.want(&mut t, num, want::NO_TEXT_INPUT);
                        redraw = true;
                    }
                    Outcome::Changed => {
                        page.saved = None;
                        redraw = true;
                    }
                    Outcome::Ignored => {}
                },
                // another program (settingsd at login) set something: show it
                ev::SETTING if e.a != k::NAME && (e.a as usize) < k::KEY_LIMIT => {
                    if page.values[e.a as usize] != e.b {
                        page.values[e.a as usize] = e.b;
                        page.fit_scroll();
                        redraw = true;
                    }
                }
                // the shell hid the keyboard (Back, Home, another page): the field is done
                ev::TEXT_INPUT_END => {
                    page.pass_focus = None;
                    page.pass.iter_mut().for_each(|f| f.focused = false);
                    if let Some(n) = page.commit_name() {
                        let _ = conn.set_name(&mut t, &n);
                    }
                    redraw = true;
                }
                ev::CLOSE_REQUEST => {
                    if let Some(n) = page.commit_name() {
                        let _ = conn.set_name(&mut t, &n);
                    }
                    if let Some(parent) = page.view.parent() {
                        // Back from a section: the list of sections (from a program's page: the list of programs)
                        page.open(parent);
                        redraw = true;
                    } else {
                        conn.destroy(&mut t, num);
                        return 0;
                    }
                }
                _ => {}
            }
        }
        // the clock on Date & time follows the minute
        if page.view == View::Section(Section::DateTime) && wall_ms().map_or(0, |t| t / 60_000) != page.facts_minute {
            page.refresh_facts();
            redraw = true;
        }
        // an armed power row that was not tapped again goes back to its name
        if page.facts.armed.is_some() && sysinfo::now_ms().wrapping_sub(page.armed_at) >= ARMED_MS {
            page.facts.armed = None;
            redraw = true;
        }
        let moving = page.scroll.tick(sysinfo::now_ms());
        if redraw || moving {
            // (a page too long for a list is not drawn again until something changes)
            if let Ok(list) = page.record() {
                let _ = conn.commit_list(&mut t, num, &list, false);
            }
            redraw = false;
        }
        let wait = if page.scroll.moving() {
            16
        } else if page.view == View::Section(Section::DateTime) {
            1000
        } else if page.facts.armed.is_some() {
            250
        } else {
            0
        };
        conn.wait(&mut t, wait);
    }
}

program!("settings", main);
