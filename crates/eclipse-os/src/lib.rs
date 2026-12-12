//! EclipseWM on Metallium-OS (`PLAN.md` §2.1): [`OsHost`] (the compositor's `Host` on system calls), [`run`] (the screen task's loop),
//! and [`OsTransport`] (the client side, for programs).
//!
//! This is the one crate with `unsafe`: memory the kernel mapped at an address is turned into slices. That memory is shared with
//! other programs, which may write to it at any time; the compositor treats everything in it as untrusted input and only reads and
//! writes whole words, and a program reads what the compositor writes the same way.
//!
//! System calls are metallium-os's (`docs/ABI.md`); the ones `metallium-driver-rt` has no constant for are named here.
#![no_std]
extern crate alloc;


use alloc::boxed::Box;
use alloc::vec::Vec;
use metallium_surface::{copy_rect, BufferDesc, Format, Note, Outcome, Presenter, Proto, Rect as SwRect, Transport};
use eclipse_server::{Host, Input, Limits, Policy, Program, Server, ShmId, Task};
use metallium_driver_rt::proto::gpu::{GPU_FLUSH2, GPU_INFO};
use metallium_driver_rt::proto::input::{ev, INPUT_POLL, INPUT_WAIT};
use metallium_driver_rt::{call, mem_map, svc, va, CAP_GRANT, CAP_REVOKE, CLOCK, IPC_RECV, IPC_REPLY, MEM_MAP, SLEEP, SLEEP_US, SYSINFO};

const WAIT_WORD: u64 = 32;
const WAKE_WORD: u64 = 33;
const SHM_CREATE: u64 = 37;
const SHM_INFO: u64 = 38;
const POWER: u64 = 42;
/// `INPUT_SWITCH` of the input driver (metallium-os `proto.rs`; defined here because the host build uses an older copy of that crate).
const INPUT_SWITCH: u64 = 75;
/// The protocol-version calls of the display and input drivers (metallium-os `proto.rs`, `GPU_HELLO` and `INPUT_HELLO`; defined here for the same reason as the line above)
/// and the versions of the protocols this build speaks. A driver answers `0` and its own version, or `HELLO_REFUSED` and its own for another.
const GPU_HELLO: u64 = 38;
const INPUT_HELLO: u64 = 76;
const GPU_PROTOCOL: u64 = 1;
const INPUT_PROTOCOL: u64 = 1;
const HELLO_REFUSED: u64 = 2;
/// Asynchronous presents (metallium-os `proto.rs`, `GPU_FENCE` and `PRESENT_ASYNC`; docs/DRIVER-PLAN.md, stage 7b): the display driver answers a present at once and raises a fence when the
/// host has the frame, so the compositor serves requests and input meanwhile and waits only before it draws again. The fence calls are the kernel's (`docs/ABI.md`).
const GPU_FENCE: u64 = 39;
/// Two buffers for tty 0 (`GPU_FLIP`, `BACK_BUFFER`, the driver's generation; docs/DRIVER-PLAN.md, stage 7c): the screen task's second buffer is its capability slot 14.
const GPU_FLIP: u64 = 40;
/// A rectangle filled with one colour by the display driver's GPU (`proto::gpu::GPU_FILL`, newer than the pinned driver library).
const GPU_FILL: u64 = 41;
const BACK_BUFFER: u64 = 12;
const BACK_SLOT: u64 = 14;
const BUFFER_SHIFT: u64 = 8;
/// (the second buffer's handle: the next 4 MiB after the first's, as the driver's own buffers are laid out)
const BACK_HANDLE_OFFSET: usize = 0x40_0000;
const PRESENT_ASYNC: u64 = 1 << 16;
const FENCE_CREATE: u64 = 50;
const FENCE_WAIT: u64 = 52;
/// The screen task's factory capability (the console's slot 9), which fences are made from; a task without one simply presents as before.
const FACTORY_SLOT: u64 = 9;
const GPU_ROLE: u64 = 12;
const R_SEND: u64 = 1;
/// How long to wait for the driver to finish a frame before giving up on fences (ticks of 10 ms): a healthy copy takes a few milliseconds.
const PRESENT_PATIENCE_TICKS: u64 = 20;

/// A fence the display driver raises when it has finished with a frame: made here, a copy that can only be raised given to the driver, and its slot told to the driver.
/// `None` (and the reason on the console) where any step is not possible: the compositor then presents as it always did.
fn open_present_fence(gpu: u64) -> Option<u64> {
    let f = svc(FENCE_CREATE, FACTORY_SLOT, 0, 0, 0, 0)[0] as i64;
    if f < 0 {
        metallium_driver_rt::println!("[eclipse] presents are synchronous: no fence ({f})");
        return None;
    }
    let f = f as u64;
    let driver = (0..64u64).find(|&t| {
        let r = svc(SYSINFO, 3, t, 0, 0, 0);
        r[0] as i64 == 0 && r[3] != 0 && r[5] == GPU_ROLE
    });
    let slot = driver.map_or(-1, |d| svc(CAP_GRANT, f, d, R_SEND, 0, 0)[0] as i64);
    let taken = slot >= 0 && matches!(call(gpu, [GPU_FENCE, slot as u64, 0]), (0, r) if r[0] == 0);
    if !taken {
        metallium_driver_rt::println!("[eclipse] presents are synchronous: the display driver did not take a fence (slot {slot})");
        svc(CAP_REVOKE, f, 1, 0, 0, 0);
        return None;
    }
    metallium_driver_rt::println!("[eclipse] presents are asynchronous: the display driver raises a fence per frame");
    Some(f)
}

/// Ask a driver whether it speaks our version of its protocol. `Err(its version)` only when it says it does not; a driver that does not answer (not there yet, or older than the call)
/// is taken as it was before the call existed: trusted.
fn driver_speaks(ep: u64, op: u64, ours: u64) -> Result<(), u64> {
    match call(ep, [op, ours, 0]) {
        (0, r) if r[0] == HELLO_REFUSED => Err(r[1]),
        _ => Ok(()),
    }
}
const E_AGAIN: i64 = -10;
/// What a program gets on its session page and pools: map and write, not the right to pass them on.
const R_MAP_WRITE: u64 = 8 | 16;

struct Mapping {
    slot: u64,
    addr: usize,
    words: usize,
}

/// A memory object the kernel mapped at `addr`, `words` 32-bit words long, as a slice.
///
/// # Safety
/// `addr` must be the address `MEM_MAP` returned for a writable mapping of at least `words` words that stays mapped for `'a`, and
/// no other Rust reference to that memory may be live during `'a`.
unsafe fn words<'a>(addr: usize, words: usize) -> &'a mut [u32] {
    // SAFETY: the caller's contract: a live, writable, word-aligned (page-aligned) mapping of that length, not otherwise borrowed.
    unsafe { core::slice::from_raw_parts_mut(addr as *mut u32, words) }
}

/// The compositor's `Host` on system calls. A `ShmId` is an index into this table (a capability slot can be reused; this is not
/// until the object is destroyed).
pub struct OsHost {
    objects: Vec<Option<Mapping>>,
    /// The right to switch the machine off or restart it (`R_POWER`), if the screen task was given one.
    pub power: Option<u64>,
    /// The input driver's endpoint (for `switch_user`), and whether the user asked to log out (the desktop is to return).
    input: u64,
    pub logout_asked: bool,
    /// A send capability to the program manager's control endpoint (0: none), for [`Host::is_program`].
    pub control: u64,
    /// The session service's endpoint (0: none), for [`Host::change_passphrase`].
    pub sessions: u64,
    /// The display driver's endpoint and the buffer the next frame is drawn in (0, or 1 for tty 0's twin), for [`Host::gpu_fill`]. `gpu_fill_ok` goes false at the
    /// first refusal (a machine whose driver has no GPU, or an older driver): the compositor then draws everything itself.
    pub gpu: u64,
    pub draw: u8,
    gpu_fill_ok: bool,
    gpu_fill_seen: bool,
}

impl OsHost {
    pub fn new(power: Option<u64>, control: u64, input: u64) -> OsHost {
        OsHost { objects: Vec::new(), power, control, input, logout_asked: false, sessions: 0, gpu: 0, draw: 0, gpu_fill_ok: true, gpu_fill_seen: false }
    }
}

impl Host for OsHost {
    fn gpu_fill(&mut self, r: eclipse_server::Rect, color: u32) -> bool {
        if !self.gpu_fill_ok || self.gpu == 0 {
            return false;
        }
        // (`GPU_FILL`: the driver's buffer number of tty 0's twin is 4; the rectangle as in `GPU_FLUSH2`)
        let buffer = if self.draw == 1 { 4 } else { 0 };
        let rect = r.x as u64 & 0xFFFF | (r.y as u64 & 0xFFFF) << 16 | (r.w as u64 & 0xFFFF) << 32 | (r.h as u64 & 0xFFFF) << 48;
        match call(self.gpu, [GPU_FILL | buffer << metallium_driver_rt::proto::gpu::BUFFER_SHIFT, rect, color as u64]) {
            (0, reply) if reply[0] == 0 => {
                if !self.gpu_fill_seen {
                    self.gpu_fill_seen = true;
                    metallium_driver_rt::println!("[eclipse] the GPU fills large rectangles ({}x{} at {},{})", r.w, r.h, r.x, r.y);
                }
                true
            }
            other => {
                metallium_driver_rt::println!("[eclipse] no GPU fills ({other:x?}): the compositor draws them itself");
                self.gpu_fill_ok = false;
                false
            }
        }
    }

    fn shm_create(&mut self, pages: usize) -> Result<ShmId, i64> {
        let slot = svc(SHM_CREATE, pages as u64, 0, 0, 0, 0)[0] as i64;
        if slot < 0 {
            return Err(slot);
        }
        // address 0: the kernel chooses (a random place, with an unmapped page after it)
        let addr = svc(MEM_MAP, slot as u64, 0, 1, 0, 0)[0] as i64;
        if addr <= 0 {
            svc(CAP_REVOKE, slot as u64, 1, 0, 0, 0);
            return Err(if addr < 0 { addr } else { eclipse_proto::E_NOMEM });
        }
        let m = Mapping { slot: slot as u64, addr: addr as usize, words: pages * 1024 };
        match self.objects.iter().position(|o| o.is_none()) {
            Some(i) => {
                self.objects[i] = Some(m);
                Ok(i as ShmId)
            }
            None => {
                self.objects.push(Some(m));
                Ok(self.objects.len() as ShmId - 1)
            }
        }
    }

    fn shm_grant(&mut self, shm: ShmId, task: Task) -> Result<u32, i64> {
        let m = self.objects.get(shm as usize).and_then(|o| o.as_ref()).ok_or(eclipse_proto::E_BADWIN)?;
        let r = svc(CAP_GRANT, m.slot, task as u64, R_MAP_WRITE, 0, 0)[0] as i64;
        if r < 0 {
            Err(r)
        } else {
            Ok(r as u32)
        }
    }

    fn shm_destroy(&mut self, shm: ShmId) {
        if let Some(m) = self.objects.get_mut(shm as usize).and_then(|o| o.take()) {
            // flag 1: the object itself goes, with every copy and every mapping of it (a program still touching it faults, alone)
            svc(CAP_REVOKE, m.slot, 1, 0, 0, 0);
        }
    }

    fn shm(&mut self, shm: ShmId) -> Option<&mut [u32]> {
        let m = self.objects.get(shm as usize)?.as_ref()?;
        // SAFETY: `addr` is the writable mapping MEM_MAP made for this object, `words` long; it stays mapped until `shm_destroy`
        // takes the entry out of the table, which needs `&mut self`, so the slice (borrowing `self`) cannot outlive it, and no other
        // slice of it can be live at the same time. Programs write to the same memory concurrently; the compositor only does word
        // reads and writes on it and checks what it reads.
        Some(unsafe { words(m.addr, m.words) })
    }

    fn wake(&mut self, shm: ShmId, word: usize) {
        if let Some(m) = self.objects.get(shm as usize).and_then(|o| o.as_ref()) {
            svc(WAKE_WORD, (m.addr + word * 4) as u64, u32::MAX as u64, 0, 0, 0);
        }
    }

    fn program_of(&self, task: Task) -> Program {
        // SYSINFO page 5: (session page, generation, the program the task belongs to, its parent)
        let r = svc(SYSINFO, 5, task as u64, 0, 0, 0);
        if r[0] as i64 == 0 {
            r[3] as Program
        } else {
            task
        }
    }

    fn is_program(&self, task: Task, id: &str) -> bool {
        // the manager lists each running ability of a program with its task (STATE: bits 32.. of the second reply word; 0 if it is not running): the caller is the
        // program if it belongs to the same program as one of those tasks
        if self.control == 0 {
            return false;
        }
        let mine = self.program_of(task);
        (0..MAX_ABILITIES).any(|ab| {
            // STATE: [status, state | restarts << 8 | running << 24 | permissions off << 25 | the ability's task << 32, last exit]
            let r = ask_all(self.control, OP_STATE | ab << 8, id);
            let task = (r[1] >> 32) as Task;
            r[0] == 0 && task != 0 && self.program_of(task) == mine
        })
    }

    fn task_alive(&self, task: Task) -> bool {
        // SYSINFO page 3: state 0 = free, 7 = dead
        let r = svc(SYSINFO, 3, task as u64, 0, 0, 0);
        r[0] as i64 == 0 && !matches!(r[3], 0 | 7)
    }

    fn now_ms(&self) -> u64 {
        svc(CLOCK, 0, 0, 0, 0, 0)[0] / 1_000_000
    }

    fn wall_ms(&self) -> Option<u64> {
        // CLOCK op 1: nanoseconds since 1970; negative where there is no real-time clock
        let ns = svc(CLOCK, 1, 0, 0, 0, 0)[0];
        ((ns as i64) > 0).then_some(ns / 1_000_000)
    }

    fn attention(&mut self) {
        metallium_driver_rt::println!("[eclipse] attention key");
    }

    fn logout(&mut self) -> bool {
        // (only where the session service runs; the screen task ends the session itself once the desktop has returned: `run` stops when this is set)
        let sessions = svc(SYSINFO, 2, 0, 0, 0, 0)[1] != 0;
        self.logout_asked |= sessions;
        sessions
    }

    fn switch_user(&mut self) -> bool {
        let (st, r) = call(self.input, [INPUT_SWITCH, 0, 0]);
        st == 0 && r[0] == 0
    }

    fn change_passphrase(&mut self, old: &[u8], new: &[u8]) -> i64 {
        use eclipse_proto::{E_AUTH, E_INVAL, E_PERM};
        // the session service (`CHANGE`, docs/MULTIUSER-PLAN.md in Metallium-kernel): BEGIN, then the secret (the current passphrase's length, it, the new one) in 16-byte chunks;
        // it finds the session this task logged in by the sender, and checks the current passphrase against the user's key slot before it sets the new one
        if self.sessions == 0 || old.is_empty() || new.is_empty() || 1 + old.len() + new.len() > 128 {
            return E_PERM;
        }
        let mut secret = [0u8; 128];
        secret[0] = old.len() as u8;
        secret[1..1 + old.len()].copy_from_slice(old);
        secret[1 + old.len()..1 + old.len() + new.len()].copy_from_slice(new);
        let total = 1 + old.len() + new.len();
        let (st, r) = call(self.sessions, [1 | 5 << 8, 0, 0]);
        let mut reply = if st == 0 && r[0] == 0 { Some(r[0]) } else { None };
        let mut off = 0;
        while reply.is_some() && off < total {
            let mut chunk = [0u8; 16];
            let n = (total - off).min(16);
            chunk[..n].copy_from_slice(&secret[off..off + n]);
            let w = [2 | (total as u64) << 8 | (off as u64) << 24, u64::from_le_bytes(chunk[..8].try_into().unwrap()), u64::from_le_bytes(chunk[8..].try_into().unwrap())];
            let (st, r) = call(self.sessions, w);
            chunk.fill(0);
            reply = if st != 0 { None } else if r[0] == 4 && off + n < total { Some(4) } else { Some(r[0]) };
            if reply != Some(4) {
                break;
            }
            off += n;
        }
        secret.fill(0);
        match reply {
            Some(0) => 0,
            Some(7) => E_AUTH,
            Some(1) => E_INVAL,
            _ => E_PERM,
        }
    }

    fn is_admin(&self, task: Task) -> bool {
        // the session service: ADMIN (task id << 8)
        if self.sessions == 0 {
            return false;
        }
        let (st, r) = call(self.sessions, [10 | (task as u64) << 8, 0, 0]);
        st == 0 && r[0] == 0 && r[1] == 1
    }

    fn set_time(&mut self, unix_ms: u64) -> i64 {
        // SETTIME(unix_ns, admin): the power right is what lets the screen task set the clock
        match self.power {
            Some(slot) => svc(metallium_driver_rt::SETTIME, unix_ms.saturating_mul(1_000_000), slot, 0, 0, 0)[0] as i64,
            None => -1,
        }
    }

    fn power(&mut self, what: u32) -> i64 {
        // POWER(admin, op): does not return when it works
        match self.power {
            Some(slot) => svc(POWER, slot, what as u64, 0, 0, 0)[0] as i64,
            None => -1,
        }
    }
}

/// Where the screen task's capabilities are (the desktop contract's arguments).
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub display: u64,
    pub gpu: u64,
    pub input: u64,
    pub framebuffer: u64,
    pub fb_handle: usize,
    pub manager: Option<u32>,
    pub power: Option<u64>,
    /// A send capability to the program manager's control endpoint (0: none).
    pub control: u64,
    /// The session service's endpoint (0: none): told the user's look (`LOOK`) so the login screen can be drawn the way they have it.
    pub sessions: u64,
}

/// The calls the presenter makes: to the display driver, and on the fence it raises.
struct GpuLink {
    gpu: u64,
}

impl Transport for GpuLink {
    fn call(&mut self, words: [u64; 3]) -> Option<[u64; 3]> {
        let (st, r) = call(self.gpu, words);
        (st == 0).then_some(r)
    }
    fn fence_wait(&mut self, fence: u64, value: u64) -> bool {
        svc(FENCE_WAIT, fence, value, PRESENT_PATIENCE_TICKS, 0, 0)[0] as i64 == 0
    }
    fn fence_close(&mut self, fence: u64) {
        svc(CAP_REVOKE, fence, 1, 0, 0, 0);
    }
}

/// The compositor on the machine, one step at a time.
pub struct Os {
    pub server: Server,
    pub host: OsHost,
    cfg: Config,
    fb: &'static mut [u32],
    w: i32,
    idle_since: u64,
    last_tick: u64,
    /// Input the driver returned while the window manager was waiting for it (`pause`); delivered by the next `step`.
    waiting: [u64; 3],
    /// Shows the frames (flush, asynchronous flush, or flip between `fb` and `fb2`: `metallium-surface`).
    presenter: Presenter<GpuLink>,
    /// The second scanout buffer of tty 0, when the machine has one.
    fb2: Option<&'static mut [u32]>,
    /// The look last given to the session service.
    look_sent: u32,
}

/// Limits on Metallium-OS: every session page and pool is a capability slot of the screen task (32 in all, about half free) and one
/// of its 64 mappings, so sessions are few; windows are not limited by that (they live in pools).
pub fn os_limits() -> Limits {
    Limits { sessions: 8, windows_total: 256, buffer_pages: 32 * 1024 }
}

impl Os {
    pub fn new(cfg: Config, make_policy: impl FnOnce(i32, i32) -> Box<dyn Policy>) -> Os {
        for (name, ep, op, ours) in [("display", cfg.gpu, GPU_HELLO, GPU_PROTOCOL), ("input", cfg.input, INPUT_HELLO, INPUT_PROTOCOL)] {
            if let Err(theirs) = driver_speaks(ep, op, ours) {
                metallium_driver_rt::println!("[eclipse] refusing the {name} driver: it speaks protocol version {theirs}, this build speaks {ours}");
                metallium_driver_rt::exit(1);
            }
        }
        let (st, info) = call(cfg.gpu, [GPU_INFO, 0, 0]);
        let (w, h) = if st == 0 && info[0] != 0 { ((info[0] & 0xFFFF_FFFF) as i32, (info[0] >> 32) as i32) } else { (1024, 768) };
        if mem_map(cfg.framebuffer, cfg.fb_handle, true) != 0 {
            metallium_driver_rt::println!("[eclipse] cannot map the framebuffer");
            metallium_driver_rt::exit(1);
        }
        // SAFETY: the framebuffer capability maps `w * h` words (the display driver made it W * H * 4 bytes) at `va(fb_handle)`,
        // writable, for the life of this task; this is the only slice of it ever made (one `Os` per screen task, never dropped:
        // `run` does not return).
        let fb: &'static mut [u32] = unsafe { words(va(cfg.fb_handle), (w * h) as usize) };
        let mut server = Server::new(w, h, make_policy(w, h));
        server.set_animations(true);
        server.set_limits(os_limits());
        if let Some(m) = cfg.manager {
            server.set_manager(m);
        }
        metallium_driver_rt::println!("[eclipse] up: {w} x {h}");
        let fence = open_present_fence(cfg.gpu).unwrap_or(0);
        let fb2 = if mem_map(BACK_SLOT, cfg.fb_handle + BACK_HANDLE_OFFSET, true) == 0 {
            // SAFETY: as for `fb`: the second buffer is the same size, mapped writable for the life of this task, and only this slice of it is ever made.
            let fb2: &'static mut [u32] = unsafe { words(va(cfg.fb_handle + BACK_HANDLE_OFFSET), (w * h) as usize) };
            metallium_driver_rt::println!("[eclipse] two scanout buffers: frames are drawn while the last one is copied");
            Some(fb2)
        } else {
            None
        };
        let proto = Proto { flush2: GPU_FLUSH2, flip: GPU_FLIP, async_flag: PRESENT_ASYNC, buffer_shift: BUFFER_SHIFT as u32, back_buffer: BACK_BUFFER };
        let desc = BufferDesc::new(w, h, w, Format::Xrgb8888).expect("the screen's size is a buffer's");
        let presenter = Presenter::new(GpuLink { gpu: cfg.gpu }, proto, desc, fence, fb2.is_some());
        Os { server, host: OsHost { sessions: cfg.sessions, gpu: cfg.gpu, ..OsHost::new(cfg.power, cfg.control, cfg.input) }, cfg, fb, w, idle_since: 0, last_tick: 0, waiting: [0; 3], look_sent: 0, presenter, fb2 }
    }

    /// Serve what is waiting (requests, input, timers) and present what changed. Returns whether anything happened.
    pub fn step(&mut self) -> bool {
        let mut busy = false;
        // requests: everything queued, each answered at once
        loop {
            let r = svc(IPC_RECV, self.cfg.display, 1, 0, 0, 0);
            let st = r[0] as i64;
            if st == E_AGAIN || st < 0 {
                break;
            }
            busy = true;
            let reply = self.server.request(&mut self.host, r[1] as Task, [r[2], r[3], r[4]]);
            if r[5] != 0 {
                svc(IPC_REPLY, reply[0], reply[1], reply[2], 0, 0);
            }
        }
        // input: up to two events a call, until the driver has none (first what came in while we waited)
        let mut held = core::mem::take(&mut self.waiting);
        loop {
            let (st, rep) = if held[0] & 0xFF != 0 { (0, core::mem::take(&mut held)) } else { call(self.cfg.input, [INPUT_POLL, 0, 0]) };
            let n = if st == 0 { (rep[0] & 0xFF) as usize } else { 0 };
            if n == 0 {
                break;
            }
            busy = true;
            let (w, h) = self.server.screen();
            for e in rep[1..1 + n.min(2)].iter() {
                if let Some(i) = decode_input(*e, w, h) {
                    self.server.input(&mut self.host, i);
                }
            }
        }
        // dead programs and the window manager's timers, every 20 ms
        let now = self.host.now_ms();
        if now.saturating_sub(self.last_tick) >= 20 {
            self.last_tick = now;
            self.server.tick(&mut self.host);
        }
        // the login screen draws itself with the last user's look: tell the session service when ours changes (the settings arrive from `settingsd` at login)
        if self.cfg.sessions != 0 {
            let look = eclipse_proto::setting::pack_look(|k| self.server.setting(k));
            if look != self.look_sent {
                let (st, r) = call(self.cfg.sessions, [8 | (look as u64) << 8, 0, 0]);
                metallium_driver_rt::println!("[eclipse-shell] look {look:#x} for the login screen: {}", if st == 0 && r[0] == 0 { "kept" } else { "not kept" });
                self.look_sent = look;
            }
        }
        // programs the shell asked for: started through the program manager (its answer tells the user what happened)
        for id in self.server.take_launches() {
            busy = true;
            let (ok, text) = launch(self.cfg.control, &id);
            metallium_driver_rt::println!("[eclipse-shell] launch {id}: {text}");
            self.server.launch_result(&mut self.host, id.split('#').next().unwrap_or(&id), ok, &text);
        }
        if self.server.needs_render() {
            self.render_frame();
            busy = true;
        }
        busy
    }

    /// One frame: the presenter says which buffer to draw in and what to bring up to date first, the server draws, and the driver is told what changed (it may still be
    /// copying the frame before this one when a fence is in use: the presenter waits for it first). A driver that was restarted makes the frame start over, drawn whole.
    fn render_frame(&mut self) {
        let (w, h) = self.server.screen();
        loop {
            let f = self.presenter.begin_frame();
            if f.everything {
                self.server.damage_all(); // (the whole picture is drawn: nothing in the buffer is trusted, and nothing needs copying)
            }
            self.host.draw = f.draw as u8;
            let rects = match self.fb2.as_deref_mut() {
                Some(fb2) if f.draw == 1 => {
                    for r in &f.catch_up {
                        copy_rect(&*self.fb, fb2, self.w, w, h, *r);
                    }
                    self.server.render(&mut self.host, fb2, self.w)
                }
                Some(fb2) => {
                    for r in &f.catch_up {
                        copy_rect(&*fb2, self.fb, self.w, w, h, *r);
                    }
                    self.server.render(&mut self.host, self.fb, self.w)
                }
                None => self.server.render(&mut self.host, self.fb, self.w),
            };
            let changed: Vec<SwRect> = rects.iter().map(|r| SwRect::new(r.x, r.y, r.w, r.h)).collect();
            let outcome = self.presenter.end_frame(&changed);
            for note in self.presenter.take_notes() {
                match note {
                    Note::FenceAbandoned => metallium_driver_rt::println!("[eclipse] the display driver did not finish a frame: presents are synchronous from now on"),
                    Note::FlipRefused(why) => metallium_driver_rt::println!("[eclipse] the display driver does not flip ({why:?}): one scanout buffer from now on"),
                }
            }
            match outcome {
                Outcome::Presented => return,
                Outcome::Redraw => continue,
                Outcome::FellBack => {
                    self.server.damage_all(); // (nothing was presented: draw it all again, into buffer 0)
                    return;
                }
            }
        }
    }

    /// Wait before the next step: briefly while things happen, longer once nothing has for a while.
    pub fn pause(&mut self, busy: bool) {
        let now = self.host.now_ms();
        if busy {
            self.idle_since = now;
            svc(SLEEP_US, 500, 0, 0, 0, 0);
        } else if now.saturating_sub(self.idle_since) < 250 {
            svc(SLEEP_US, 2000, 0, 0, 0, 0);
        } else {
            // Idle for a while: sleep in the input driver instead of on a timer, so a key or a pointer move is seen at once, not at the end of
            // a tick. Short, because requests from programs wait while we do (they are served by the next step). A driver that does not know
            // `INPUT_WAIT` (an older system) answers at once with nothing: then the time is slept as before.
            let t0 = svc(CLOCK, 0, 0, 0, 0, 0)[0];
            let (st, rep) = call(self.cfg.input, [INPUT_WAIT, 10, 0]);
            if st == 0 && rep[0] & 0xFF != 0 {
                self.waiting = rep;
            } else if svc(CLOCK, 0, 0, 0, 0, 0)[0].saturating_sub(t0) < 2_000_000 {
                svc(SLEEP, 1, 0, 0, 0, 0);
            }
        }
    }
}

/// The screen task as EclipseWM: returns only when the user logs out (the caller ends the session and goes back to the login).
pub fn run(cfg: Config, make_policy: impl FnOnce(i32, i32) -> Box<dyn Policy>) {
    let mut os = Os::new(cfg, make_policy);
    while !os.host.logout_asked {
        let busy = os.step();
        os.pause(busy);
    }
}

/// One word of `INPUT_POLL`'s reply as an [`Input`] (the pointer from the device's 0..=32767 range to pixels).
pub fn decode_input(e: u64, w: i32, h: i32) -> Option<Input> {
    let kind = e & 0xFF;
    let code = ((e >> 8) & 0xFFFF) as u16;
    let value = (e >> 32) as u32 as i32;
    match kind {
        ev::KEY => Some(Input::Key { code, down: value != 0, repeat: value == 2 }),
        ev::MOVE => {
            let (ax, ay) = ((value as u32 & 0xFFFF) as i32, ((value as u32) >> 16) as i32);
            Some(Input::Motion { x: ax * (w - 1) / 32767, y: ay * (h - 1) / 32767 })
        }
        ev::BUTTON => Some(Input::Button { button: code as u8, down: value != 0 }),
        ev::WHEEL => Some(Input::Wheel { clicks: value }),
        _ => None,
    }
}

// ---- starting programs: the program manager's control protocol (metallium-os docs/PROGRAMS.md): w0 = op | ability << 8, w1 and w2 = the program id (up to 16 bytes) ----
const OP_INSTALL: u64 = 1;
const OP_START: u64 = 3;
const OP_STATE: u64 = 5;
/// A program has at most 8 abilities.
const MAX_ABILITIES: u64 = 8;
const E_NOAPP: u64 = 1;
const E_STATE: u64 = 3; // already running

fn ask(control: u64, op: u64, id: &str) -> u64 {
    ask_all(control, op, id)[0]
}

/// The whole reply: the status, then the two words that go with it.
fn ask_all(control: u64, op: u64, id: &str) -> [u64; 3] {
    let mut b = [0u8; 16];
    let n = id.len().min(16);
    b[..n].copy_from_slice(&id.as_bytes()[..n]);
    let (a, c) = (u64::from_le_bytes(b[..8].try_into().unwrap()), u64::from_le_bytes(b[8..].try_into().unwrap()));
    match call(control, [op, a, c]) {
        (0, r) => r,
        (e, _) => [1000 + (-e) as u64, 0, 0], // the call itself failed
    }
}

/// Start program `id`, installing it first if the manager does not know it (a program of the system image is installed by a link). Returns whether it runs now, and a
/// line to show.
pub fn launch(control: u64, request: &str) -> (bool, alloc::string::String) {
    use alloc::format;
    // `id#n`: ability n of the program (the control protocol's w0 = op | ability << 8)
    let (id, ability) = match request.split_once('#') {
        Some((id, n)) => (id, n.parse::<u64>().unwrap_or(0)),
        None => (request, 0),
    };
    if control == 0 {
        return (false, format!("{id}: there is no program manager"));
    }
    let start = OP_START | ability << 8;
    let mut r = ask(control, start, id);
    if r == E_NOAPP && ask(control, OP_INSTALL, id) == 0 {
        r = ask(control, start, id);
    }
    match r {
        0 => (true, format!("{id} started")),
        E_STATE => (true, format!("{id} is already running")),
        E_NOAPP => (false, format!("{id}: not installed")),
        e => (false, format!("{id}: could not start (status {e})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_words() {
        let pack = |k: u64, code: u16, v: i32| k | (code as u64) << 8 | (v as u32 as u64) << 32;
        assert_eq!(decode_input(pack(ev::KEY, 30, 1), 1024, 768), Some(Input::Key { code: 30, down: true, repeat: false }));
        assert_eq!(decode_input(pack(ev::MOVE, 0, 32767 | 32767 << 16), 1024, 768), Some(Input::Motion { x: 1023, y: 767 }));
        assert_eq!(decode_input(pack(ev::BUTTON, 2, 0), 1024, 768), Some(Input::Button { button: 2, down: false }));
        assert_eq!(decode_input(pack(99, 0, 0), 1024, 768), None);
    }
}
