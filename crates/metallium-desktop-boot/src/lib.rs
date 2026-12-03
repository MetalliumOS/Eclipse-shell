//! eclipse-shell's side of the Metallium-OS desktop contract (metallium-os `docs/DESKTOP-INTERFACE.md`).
//!
//! With `make run-window DESKTOP=<this repository>` the screen task calls [`metallium_desktop_run`] instead of starting its console and never gets control
//! back. The shell's behaviour is in `shell-core` (host-tested); this crate reads the input driver, draws into the scanout buffer and presents it.
#![no_std]
extern crate alloc;

use alloc::format;
use alloc::string::String;

use metallium_driver_rt::proto::gpu::{GPU_FLUSH2, GPU_INFO};
use metallium_driver_rt::proto::input::{ev, INPUT_POLL, KBD_POLL};
use metallium_driver_rt::{call, mem_map, println, sleep, va};
use metallium_gfx::Canvas;
use metallium_input::Phase;
use shell_core::{Action, Shell, APPS};

/// `ev::FRONT` (this tty came to the front: repaint); defined here because older copies of the runtime lack it.
const FRONT: u64 = 5;

// The program manager's control protocol (metallium-os docs/PROGRAMS.md): w0 = op | ability << 8, w1 and w2 = the program id (up to 16 bytes); the reply's w0 is a status.
const OP_INSTALL: u64 = 1;
const OP_START: u64 = 3;
const E_NOAPP: u64 = 1;
const E_STATE: u64 = 3; // already running

fn ask(control: u64, op: u64, id: &str) -> u64 {
    let mut b = [0u8; 16];
    let n = id.len().min(16);
    b[..n].copy_from_slice(&id.as_bytes()[..n]);
    let (a, c) = (u64::from_le_bytes(b[..8].try_into().unwrap()), u64::from_le_bytes(b[8..].try_into().unwrap()));
    match call(control, [op, a, c]) {
        (0, r) => r[0],
        (e, _) => 1000 + (-e) as u64, // the call itself failed
    }
}

/// Start program `id` through the program manager, installing it first if the manager does not know it (a program of the system image is installed by a link).
/// Returns whether it runs now, and a line to show.
fn launch(control: u64, name: &str, id: &str) -> (bool, String) {
    if control == 0 {
        return (false, format!("{name}: there is no program manager"));
    }
    let mut r = ask(control, OP_START, id);
    if r == E_NOAPP && ask(control, OP_INSTALL, id) == 0 {
        r = ask(control, OP_START, id);
    }
    match r {
        0 => (true, format!("{name} started")),
        E_STATE => (true, format!("{name} is already running")),
        E_NOAPP => (false, format!("{name}: not installed")),
        e => (false, format!("{name}: could not start (status {e})")),
    }
}

/// Take over the screen. `control` is a send capability to the program manager (0 if there is none). `display` (the window protocol's endpoint), `manager` and `power` are
/// not used yet: the shell has no windows of its own to give programs.
pub fn metallium_desktop_run(_display: u64, gpu: u64, input: u64, framebuffer: u64, fb_handle: usize, _manager: u32, _power: u64, control: u64) -> ! {
    // This crate's copy of `metallium-driver-rt` has its own statics: like every boot service, the screen task lets the kernel choose mapping addresses.
    metallium_driver_rt::auto_maps();
    let (st, r) = call(gpu, [GPU_INFO, 0, 0]);
    let (w, h) = if st == 0 && r[0] != 0 { ((r[0] & 0xFFFF_FFFF) as usize, (r[0] >> 32) as usize) } else { (1024, 768) };
    // The screen task has not mapped the scanout buffer (it does that only for the console): the desktop maps it, at the handle the contract gives.
    if mem_map(framebuffer, fb_handle, true) != 0 {
        println!("[eclipse-shell] cannot map the framebuffer");
        metallium_driver_rt::exit(1);
    }
    // SAFETY: the mapping above is the scanout buffer, read-write: `w * h` 32-bit words (the display driver's `GPU_INFO` size); the shell is the only code that draws
    // while it runs (the screen task called this and never gets control back).
    let fb = unsafe { core::slice::from_raw_parts_mut(va(fb_handle) as *mut u32, w * h) };
    let mut shell = Shell::new(w as i32, h as i32);
    let (mut px, mut py, mut down) = (0i32, 0i32, false);
    let mut dirty = true;
    println!("[eclipse-shell] up ({w}x{h}, {} apps)", APPS.len());
    loop {
        let now = (metallium_driver_rt::ticks() * 10) as u32; // ms
        // pointer events: a mouse, a tablet or a touch screen all arrive as absolute positions and a left button
        loop {
            let (st, r) = call(input, [INPUT_POLL, 0, 0]);
            let n = if st == 0 { (r[0] & 0xFF) as usize } else { 0 };
            if n == 0 {
                break;
            }
            for e in r[1..1 + n.min(2)].iter() {
                let (kind, code, value) = (e & 0xFF, ((e >> 8) & 0xFFFF) as u16, (e >> 32) as u32 as i32);
                let phase = match kind {
                    ev::MOVE => {
                        px = ((value as u32 & 0xFFFF) as usize * (w - 1) / 32767) as i32;
                        py = ((value as u32 >> 16) as usize * (h - 1) / 32767) as i32;
                        if down { Phase::Move } else { Phase::Enter }
                    }
                    ev::BUTTON if code == 1 => {
                        down = value != 0;
                        if down { Phase::Down } else { Phase::Up }
                    }
                    FRONT => {
                        dirty = true;
                        continue;
                    }
                    _ => continue,
                };
                if phase == Phase::Enter {
                    continue; // a hover: nothing to do yet
                }
                if let Some(Action::Launch(i)) = shell.pointer(&shell_core::pointer(px, py, phase, now), now) {
                    let (ok, text) = match shell.program(i) {
                        Some(id) => launch(control, APPS[i].name, id),
                        None => (false, format!("{} is not available yet", APPS[i].name)),
                    };
                    println!("[eclipse-shell] launch {}: {text}", APPS[i].name);
                    shell.launched(i, ok, text, now);
                }
                dirty = true;
            }
        }
        // keyboard (for testing in QEMU): Tab flips between the pages
        let (st, r) = call(input, [KBD_POLL, 0, 0]);
        let n = if st == 0 { r[0].min(16) } else { 0 };
        for i in 0..n {
            if (r[1 + i as usize / 8] >> (8 * (i % 8))) as u8 == b'\t' {
                shell.flip(now);
                dirty = true;
            }
        }
        if shell.tick(now) || dirty {
            shell.draw(&mut Canvas::new(fb, w as i32, h as i32, w as i32));
            let _ = call(gpu, [GPU_FLUSH2, (w as u64) << 32 | (h as u64) << 48, 0]);
            dirty = shell.animating();
        } else {
            sleep(1);
        }
    }
}
