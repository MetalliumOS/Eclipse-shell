//! settingsd: the Settings program's background ability, started at login. It reads what the user chose last time and tells the compositor, which tells every program (SETTING events);
//! then it is done (the page, the other ability, keeps them current from then on).
#![no_std]
#![no_main]
extern crate alloc;

use eclipse_app::OsTransport;
use eclipse_client::Connection;
use metallium_programs::*;

#[allow(dead_code)]
#[path = "../store.rs"]
mod store;

program!("settingsd", |_c| {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[settingsd] no display endpoint yet (the console gives the manager its own a moment after login): trying again");
        // (the manager restarts an ability that fails; a pause keeps its three tries within a few seconds, not a few milliseconds)
        metallium_programs::sleep(700);
        return 1;
    };
    let accent = store::load_accent();
    let name = store::load_name();
    let ok = conn.set_accent(&mut t, accent as u32).is_ok() && conn.set_name(&mut t, &name).is_ok();
    println!(
        "[settingsd] accent {accent}, name {name}: {}",
        if ok { "applied" } else { "refused" }
    );
    0
});
