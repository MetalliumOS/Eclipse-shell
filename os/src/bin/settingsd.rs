//! settingsd: the Settings program's background ability, started at login. It reads what the user chose last time and tells the compositor, which tells every program (SETTING events);
//! then it is done (the page, the other ability, keeps them current from then on).
#![no_std]
#![no_main]
extern crate alloc;

use eclipse_app::OsTransport;
use eclipse_client::Connection;
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../conf.rs"]
mod conf;

program!("settingsd", |_c| {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[settingsd] no display endpoint yet (the console gives the manager its own a moment after login): trying again");
        // (the manager restarts an ability that fails; a pause keeps its three tries within a few seconds, not a few milliseconds)
        metallium_programs::sleep(700);
        return 1;
    };
    let c = conf::Conf::load();
    let name = c.name();
    let mut ok = conn.set_name(&mut t, &name).is_ok();
    for (_, key) in conf::NUMBERS {
        ok &= conn.set_setting(&mut t, key, c.number(key)).is_ok();
    }
    println!(
        "[settingsd] name {name}, accent {}, theme {}, text {}, timeout {}s: {}",
        c.number(eclipse_proto::setting::ACCENT),
        c.number(eclipse_proto::setting::THEME),
        c.number(eclipse_proto::setting::TEXT_SIZE),
        c.number(eclipse_proto::setting::SCREEN_TIMEOUT),
        if ok { "applied" } else { "refused" }
    );
    0
});
