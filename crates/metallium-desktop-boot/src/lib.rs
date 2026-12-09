//! eclipse-shell's side of the Metallium-OS desktop contract (metallium-os `docs/DESKTOP-INTERFACE.md`).
//!
//! With `make run-window DESKTOP=<this repository>` the screen task calls [`metallium_desktop_run`] instead of starting its console and never gets control back. The
//! shell is a compositor (`eclipse-os` runs it on the machine, `eclipse-server` is the compositor) with a page policy (`shell-wm`): every program is a full-screen page,
//! and the start screen (`shell-core`) is home.
#![no_std]
extern crate alloc;

use alloc::boxed::Box;
use eclipse_os::{run, Config};
use shell_wm::PagePolicy;

/// Take over the screen. `display` is the endpoint programs with `permission = display` open pages on; `control` a send capability to the program manager (0: none);
/// `manager` is its task id (0: none); `power` the power right's slot (0: none); `sessions` the session service's (0: none), told the user's look for the login screen.
pub fn metallium_desktop_run(display: u64, gpu: u64, input: u64, framebuffer: u64, fb_handle: usize, manager: u32, power: u64, control: u64, sessions: u64) {
    // This crate's copy of `metallium-driver-rt` has its own statics: like every boot service, the screen task lets the kernel choose mapping addresses.
    metallium_driver_rt::auto_maps();
    let cfg = Config { display, gpu, input, framebuffer, fb_handle, manager: (manager != 0).then_some(manager), power: (power != 0).then_some(power), control, sessions };
    run(cfg, |w, h| Box::new(PagePolicy::new(w, h)))
}
