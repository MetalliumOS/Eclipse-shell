//! What the Settings program keeps: one file, `/data/settings.conf`, in its own data directory, `key = value` a line. One file, not one per setting, because a
//! program may have only 12 files and folders. The background ability (`settingsd`) reads it at login and tells the compositor, which tells every program
//! (SETTING events); the page writes it and tells the compositor too.
//!
//! Older versions kept the name and the accent in two files (`device-name`, `accent`): the first load reads them, and the first save replaces them.
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use eclipse_proto::setting as k;
use metallium_programs::fs;

const PATH: &str = "/data/settings.conf";
const OLD_NAME: &str = "/data/device-name";
const OLD_ACCENT: &str = "/data/accent";

pub const NAME_MAX: usize = k::NAME_MAX;
pub const DEFAULT_NAME: &str = "metallium";

/// The numeric settings the compositor knows, by the name they have in the file.
pub const NUMBERS: [(&str, u32); 8] = [
    ("accent", k::ACCENT),
    ("theme", k::THEME),
    ("text-size", k::TEXT_SIZE),
    ("reduce-motion", k::REDUCE_MOTION),
    ("screen-timeout", k::SCREEN_TIMEOUT),
    ("clock-24h", k::CLOCK_24H),
    ("time-zone", k::TIME_ZONE),
    ("high-contrast", k::HIGH_CONTRAST),
];

/// What a new user starts with where it differs from the compositor's own default: the screen goes dark after two minutes.
fn first_value(key: u32) -> u32 {
    match key {
        k::SCREEN_TIMEOUT => 120,
        _ => k::default(key),
    }
}

pub struct Conf {
    lines: Vec<(String, String)>,
    /// Read from the old files: they go at the next save.
    migrated: bool,
}

impl Conf {
    pub fn load() -> Conf {
        if let Ok(text) = fs::read_to_string(PATH) {
            return Conf { lines: parse(&text), migrated: false };
        }
        let mut c = Conf { lines: Vec::new(), migrated: false };
        if let Ok(n) = fs::read_to_string(OLD_NAME) {
            c.put("name", n.trim());
            c.migrated = true;
        }
        if let Ok(a) = fs::read_to_string(OLD_ACCENT) {
            c.put("accent", a.trim());
            c.migrated = true;
        }
        c
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    fn put(&mut self, key: &str, value: &str) {
        match self.lines.iter_mut().find(|(k, _)| k == key) {
            Some(l) => l.1 = value.into(),
            None => self.lines.push((key.into(), value.into())),
        }
    }

    pub fn name(&self) -> String {
        self.get("name")
            .map(|s| s.trim().chars().take(NAME_MAX).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_NAME.to_string())
    }

    /// A numeric setting (`eclipse_proto::setting` key): what the file says if it is in range, else the default.
    pub fn number(&self, key: u32) -> u32 {
        let Some((file_key, _)) = NUMBERS.iter().find(|(_, kk)| *kk == key) else { return 0 };
        let max = k::max(key).unwrap_or(0);
        self.get(file_key).and_then(|v| v.trim().parse::<u32>().ok()).filter(|v| *v <= max).unwrap_or_else(|| first_value(key))
    }

    pub fn set_name(&mut self, name: &str) -> bool {
        self.put("name", name.trim());
        self.save()
    }

    pub fn set_number(&mut self, key: u32, value: u32) -> bool {
        let Some((file_key, _)) = NUMBERS.iter().find(|(_, kk)| *kk == key) else { return false };
        self.put(file_key, &value.to_string());
        self.save()
    }

    fn save(&mut self) -> bool {
        let mut text = String::from("# Settings: written by the Settings program\n");
        for (k, v) in &self.lines {
            text.push_str(k);
            text.push_str(" = ");
            text.push_str(v);
            text.push('\n');
        }
        match fs::write(PATH, text.as_bytes()) {
            Ok(()) => {
                if self.migrated {
                    let _ = fs::remove_file(OLD_NAME);
                    let _ = fs::remove_file(OLD_ACCENT);
                    self.migrated = false;
                }
                true
            }
            Err(e) => {
                metallium_programs::println!("[settings] cannot write {PATH}: {e:?}");
                false
            }
        }
    }
}

/// `key = value` lines; blank lines and `#` comments are skipped, a line without `=` too.
fn parse(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().into(), v.trim().into()))
        .collect()
}
