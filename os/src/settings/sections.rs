//! The sections of Settings and the rows of each. A row that changes something real carries an [`Id`]; a setting the system cannot do yet is shown dimmed with
//! a note that says so (`Row::unavailable`), and is never tappable.
use alloc::string::String;
use alloc::vec::Vec;
use eclipse_proto::setting as k;
use eclipse_ui::form::{Control, Row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Personalise,
    Display,
    Sound,
    Network,
    Battery,
    DateTime,
    Accessibility,
    Security,
    Location,
    Notifications,
    Programs,
    Storage,
    Power,
    About,
}

pub const ALL: [Section; 14] = [
    Section::Personalise,
    Section::Display,
    Section::Sound,
    Section::Network,
    Section::Battery,
    Section::DateTime,
    Section::Accessibility,
    Section::Security,
    Section::Location,
    Section::Notifications,
    Section::Programs,
    Section::Storage,
    Section::Power,
    Section::About,
];

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Personalise => "Personalise",
            Section::Display => "Display",
            Section::Sound => "Sound",
            Section::Network => "Network & internet",
            Section::Battery => "Battery",
            Section::DateTime => "Date & time",
            Section::Accessibility => "Accessibility",
            Section::Security => "Security & accounts",
            Section::Location => "Location",
            Section::Notifications => "Notifications",
            Section::Programs => "Programs",
            Section::Storage => "Storage & memory",
            Section::Power => "Power",
            Section::About => "About",
        }
    }
}

/// What a tappable row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    None,
    Open(Section),
    Theme,
    Timeout,
    TextSize,
    ReduceMotion,
    HighContrast,
    Clock24,
    Zone,
    /// A program in the list of programs: its page.
    Program(usize),
    /// One permission (a bit of `ctl::PERMISSIONS`) of the program whose page is open.
    Perm(u8),
    Restart,
    ShutDown,
    /// Security: open the page that changes the user's passphrase.
    ChangePassphrase,
    /// Date & time: open the page that sets the date and time by hand.
    SetTime,
    /// Network: open the page that sets the address by hand.
    StaticIp,
}

pub const TIMEOUTS: [(u32, &str); 6] = [(30, "30 s"), (60, "1 min"), (120, "2 min"), (300, "5 min"), (600, "10 min"), (0, "Never")];
const TIMEOUT_LABELS: [&str; 6] = ["30 s", "1 min", "2 min", "5 min", "10 min", "Never"];
const THEMES: [&str; 2] = ["Dark", "Light"];
const TEXT_SIZES: [&str; 3] = ["Normal", "Large", "Larger"];

// The notes under settings that do nothing yet.
const NO_BACKLIGHT: &str = "Not implemented yet: there is no backlight driver for this device.";
const NO_LIGHT_SENSOR: &str = "Not implemented yet: there is no light sensor driver.";
const NO_ROTATION: &str = "Not implemented yet: there is no rotation sensor driver.";
const NO_AUDIO: &str = "Not implemented yet: there is no audio driver for this device.";
const NO_VIBRATOR: &str = "Not implemented yet: there is no vibration motor driver.";
const NO_WIFI: &str = "Not implemented yet: there is no Wi-Fi driver.";
const NO_BLUETOOTH: &str = "Not implemented yet: there is no Bluetooth driver.";
const NO_MODEM: &str = "Not implemented yet: there is no modem driver.";
const NO_RADIOS: &str = "Not implemented yet: there are no radio drivers to switch off.";
const NO_BATTERY: &str = "Not implemented yet: there is no battery driver for this device.";
const NO_GPS: &str = "Not implemented yet: there is no location driver.";
const NO_FINGERPRINT: &str = "Not implemented yet: there is no fingerprint sensor driver.";
const NOT_YET: &str = "Not implemented yet.";

/// An installed program and what it may do.
pub struct Program {
    pub id: String,
    pub name: String,
    /// The permissions its manifest declares (bits of `ctl::PERMISSIONS`) and those the user has taken away.
    pub declared: u8,
    pub off: u8,
    /// What it may do, in words.
    pub may: String,
}

/// The values the rows show that come from the system, made fresh when a section opens (and the clock each minute).
#[derive(Default)]
pub struct Facts {
    /// "14:05" and "Wednesday 9 December 2026", or none where the machine does not know the date.
    pub time: Option<(String, String)>,
    pub zone: String,
    /// The Ethernet connection: (label, value) rows.
    pub ethernet: Vec<(&'static str, String)>,
    /// The data partition: (free bytes, total bytes), if the file service answered.
    pub space: Option<(u64, u64)>,
    /// `space` as text ("1.2 GiB of 8.0 GiB").
    pub space_text: String,
    /// The installed programs, from the program manager. None where it could not be asked.
    pub programs: Option<Vec<Program>>,
    /// The power row that was tapped once and waits for a second tap, and whether the compositor refused the last request.
    pub armed: Option<Id>,
    pub power_refused: bool,
    /// What the machine is (`sysinfo::rows`).
    pub about: Vec<(&'static str, String)>,
}

/// The rows of `s`. `v` reads a numeric setting.
pub fn rows<'a>(s: Section, v: &dyn Fn(u32) -> u32, facts: &'a Facts) -> Vec<(Id, Row<'a>)> {
    let on = |key: u32| v(key) != 0;
    let plain = |r: Row<'a>| (Id::None, r);
    let mut out: Vec<(Id, Row<'a>)> = Vec::new();
    match s {
        Section::Personalise => {
            // (the name field and the accent swatches are drawn above these rows by the page)
            out.push((Id::Theme, Row::new("Theme", Control::Choice { options: &THEMES, selected: v(k::THEME) as usize })));
        }
        Section::Display => {
            out.push(plain(Row::new("Brightness", Control::Slider(80)).unavailable(NO_BACKLIGHT)));
            out.push(plain(Row::new("Adaptive brightness", Control::Switch(false)).unavailable(NO_LIGHT_SENSOR)));
            out.push((Id::Timeout, Row::new("Screen timeout", Control::Choice { options: &TIMEOUT_LABELS, selected: timeout_index(v(k::SCREEN_TIMEOUT)) })));
            out.push((Id::TextSize, Row::new("Text size", Control::Choice { options: &TEXT_SIZES, selected: v(k::TEXT_SIZE) as usize })));
            out.push(plain(Row::new("Auto-rotate", Control::Switch(false)).unavailable(NO_ROTATION)));
        }
        Section::Sound => {
            out.push(plain(Row::new("Media volume", Control::Slider(60)).unavailable(NO_AUDIO)));
            out.push(plain(Row::new("Ring and notification volume", Control::Slider(60)).unavailable(NO_AUDIO)));
            out.push(plain(Row::new("Alarm volume", Control::Slider(60)).unavailable(NO_AUDIO)));
            out.push(plain(Row::new("Silent mode", Control::Switch(false)).unavailable(NO_AUDIO)));
            out.push(plain(Row::new("Touch sounds", Control::Switch(false)).unavailable(NO_AUDIO)));
            out.push(plain(Row::new("Vibrate on touch", Control::Switch(false)).unavailable(NO_VIBRATOR)));
        }
        Section::Network => {
            out.push(plain(Row::heading("Ethernet")));
            for (label, value) in &facts.ethernet {
                out.push(plain(Row::new(label, Control::Value(value))));
            }
            out.push((Id::StaticIp, Row::new("Static address and name server", Control::Link)));
            out.push(plain(Row::heading("Wireless")));
            out.push(plain(Row::new("Wi-Fi", Control::Switch(false)).unavailable(NO_WIFI)));
            out.push(plain(Row::new("Bluetooth", Control::Switch(false)).unavailable(NO_BLUETOOTH)));
            out.push(plain(Row::new("Mobile data", Control::Switch(false)).unavailable(NO_MODEM)));
            out.push(plain(Row::new("Hotspot", Control::Switch(false)).unavailable(NO_WIFI)));
            out.push(plain(Row::new("Airplane mode", Control::Switch(false)).unavailable(NO_RADIOS)));
        }
        Section::Battery => {
            out.push(plain(Row::new("Battery level", Control::Value("Unknown")).unavailable(NO_BATTERY)));
            out.push(plain(Row::new("Battery saver", Control::Switch(false)).unavailable(NO_BATTERY)));
            out.push(plain(Row::new("Show percentage", Control::Switch(false)).unavailable(NO_BATTERY)));
        }
        Section::DateTime => {
            match &facts.time {
                Some((t, d)) => out.push(plain(Row::new(t, Control::Value(d)))),
                None => out.push(plain(Row::new("Time", Control::Value("This machine does not know the date.")))),
            }
            out.push((Id::Clock24, Row::new("24-hour clock", Control::Switch(on(k::CLOCK_24H)))));
            out.push((Id::Zone, Row::new("Time zone", Control::Stepper(&facts.zone))));
            out.push(plain(Row::new("Set automatically", Control::Value("From the network (NTP), by the network service"))));
            out.push((Id::SetTime, Row::new("Set date and time by hand", Control::Link).note("Read in the time zone above. The network service sets it again when it next reaches a time server.")));
        }
        Section::Accessibility => {
            out.push((Id::TextSize, Row::new("Text size", Control::Choice { options: &TEXT_SIZES, selected: v(k::TEXT_SIZE) as usize })));
            out.push((Id::ReduceMotion, Row::new("Reduce motion", Control::Switch(on(k::REDUCE_MOTION))).note("No page transitions.")));
            out.push((Id::HighContrast, Row::new("High contrast", Control::Switch(on(k::HIGH_CONTRAST))).note("Text in full colour, stronger lines and panels.")));
            out.push(plain(Row::new("Screen reader", Control::Switch(false)).unavailable(NOT_YET)));
            out.push(plain(Row::new("Magnification", Control::Switch(false)).unavailable(NOT_YET)));
        }
        Section::Security => {
            out.push((Id::ChangePassphrase, Row::new("Change passphrase", Control::Link).note("Needs the current one. Your files stay as they are.")));
            out.push(plain(Row::new("Users", Control::Link).unavailable(NOT_YET)));
            out.push(plain(Row::new("Screen lock", Control::Switch(false)).unavailable(NOT_YET)));
            out.push(plain(Row::new("Fingerprint", Control::Link).unavailable(NO_FINGERPRINT)));
            out.push(plain(Row::new("Encryption", Control::Value("Your data is on an encrypted volume where the machine has one"))));
        }
        Section::Location => {
            out.push(plain(Row::new("Use location", Control::Switch(false)).unavailable(NO_GPS)));
        }
        Section::Notifications => {
            out.push(plain(Row::new("Do not disturb", Control::Switch(false)).unavailable(NOT_YET)));
            out.push(plain(Row::new("Notifications on the start screen", Control::Switch(false)).unavailable(NOT_YET)));
        }
        Section::Programs => {
            out.push(plain(Row::heading("Installed")));
            match &facts.programs {
                Some(list) => {
                    for (i, p) in list.iter().enumerate() {
                        out.push((Id::Program(i), Row::new(&p.name, Control::Link).note(&p.may)));
                    }
                }
                None => out.push(plain(Row::new("Installed programs", Control::Value("The program manager did not answer.")))),
            }
            out.push(plain(Row::new("Default programs", Control::Link).unavailable(NOT_YET)));
        }
        Section::Storage => {
            for (label, value) in facts.about.iter().filter(|(l, _)| matches!(*l, "RAM" | "STORAGE")) {
                let label = if *label == "RAM" { "Memory in use" } else { "Storage device" };
                out.push(plain(Row::new(label, Control::Value(value))));
            }
            match facts.space {
                Some(_) => out.push(plain(Row::new("Space used", Control::Value(&facts.space_text)).note("Counts what has been written and not yet cleaned up, so it can look larger than your files."))),
                None => out.push(plain(Row::new("Space used", Control::Value("The file service did not answer.")))),
            }
        }
        Section::Power => {
            // (the first tap arms a row, the second does it: a stray tap must not switch the machine off)
            let row = |id: Id, idle: &'static str, armed: &'static str, note: &'static str| {
                let (label, note) = if facts.armed == Some(id) { (armed, "Tap again to do it. Every user's programs stop.") } else { (idle, note) };
                (id, Row::new(label, Control::Button).note(note))
            };
            out.push(row(Id::Restart, "Restart", "Restart now?", "Restarts the machine."));
            out.push(row(Id::ShutDown, "Shut down", "Shut down now?", "Switches the machine off."));
            if facts.power_refused {
                out.push(plain(Row::new("Not allowed here", Control::Value("The compositor does not hold the right to switch the machine off or restart it."))));
            }
        }
        Section::About => {
            for (label, value) in &facts.about {
                out.push(plain(Row::new(label, Control::Value(value))));
            }
        }
    }
    out
}

/// The rows of a program's page: a switch for each permission its manifest declares (on: the program may). Settings' own permissions cannot be changed from
/// Settings: taking away its window or its link to the program manager would leave it unable to give them back.
pub fn program_rows(p: &Program) -> Vec<(Id, Row<'_>)> {
    let mut out: Vec<(Id, Row<'_>)> = Vec::new();
    let own = p.id == "settings";
    for (bit, name, what) in eclipse_ui_perms() {
        if p.declared & bit == 0 {
            continue;
        }
        let on = p.off & bit == 0;
        if own {
            // (a dimmed switch would look off: say what it is)
            out.push((Id::None, Row::new(name, Control::Value(if on { "Allowed" } else { "Not allowed" })).note("Settings cannot change its own permissions.")));
        } else {
            out.push((Id::Perm(bit), Row::new(name, Control::Switch(on)).note(what)));
        }
    }
    if out.is_empty() {
        out.push((Id::None, Row::new("Permissions", Control::Value("This program asks for none."))));
    }
    out.push((Id::None, Row::new("When it takes effect", Control::Value("The next time the program starts."))));
    out
}

fn eclipse_ui_perms() -> impl Iterator<Item = (u8, &'static str, &'static str)> {
    metallium_programs::ctl::PERMISSIONS.iter().copied()
}

/// The rows of the first page: one link a section.
pub fn index<'a>() -> Vec<(Id, Row<'a>)> {
    ALL.iter().map(|s| (Id::Open(*s), Row::new(s.title(), Control::Link))).collect()
}

/// Which of [`TIMEOUTS`] a number of seconds is (an unknown value shows as the nearest longer one, or Never).
pub fn timeout_index(secs: u32) -> usize {
    if secs == 0 {
        return TIMEOUTS.len() - 1;
    }
    TIMEOUTS.iter().position(|(s, _)| *s != 0 && *s >= secs).unwrap_or(TIMEOUTS.len() - 1)
}
