//! What the Settings program keeps, as two small files in its own data directory: the device name and the accent colour (an index into the theme's palette). The background
//! ability (`settingsd`) reads them at login and tells the compositor, which tells every program (SETTING events); the page writes them and tells the compositor too.
use alloc::string::{String, ToString};
use eclipse_ui::theme::ACCENTS;
use metallium_programs::fs;

const NAME: &str = "/data/device-name";
const ACCENT: &str = "/data/accent";

pub const NAME_MAX: usize = eclipse_proto::setting::NAME_MAX;
pub const DEFAULT_NAME: &str = "metallium";

pub fn load_name() -> String {
    fs::read_to_string(NAME)
        .ok()
        .map(|s| s.trim().chars().take(NAME_MAX).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_NAME.to_string())
}

pub fn save_name(name: &str) -> bool {
    save(NAME, name.trim().as_bytes())
}

fn save(path: &str, data: &[u8]) -> bool {
    match fs::write(path, data) {
        Ok(()) => true,
        Err(e) => {
            metallium_programs::println!("[settings] cannot write {path}: {e:?}");
            false
        }
    }
}

pub fn load_accent() -> usize {
    fs::read_to_string(ACCENT)
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|i| *i < ACCENTS.len())
        .unwrap_or(0)
}

pub fn save_accent(i: usize) -> bool {
    save(ACCENT, i.to_string().as_bytes())
}
