//! terminal: a full-screen command page. A text grid that follows the screen size, a line editor, and a few built-in commands over the program's own
//! file access (`ls`, `cat`, `cd`, `mkdir`, `rm`, `echo`, ...). Keyboard in QEMU; Back (Esc) closes it, Home keeps it running.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use eclipse_app::OsTransport;
use eclipse_client::Connection;
use eclipse_proto::{ev, want};
use eclipse_ui::fonts::Fonts;
use eclipse_ui::metrics::Metrics;
use eclipse_ui::theme::{self, ACCENTS};
use metallium_gfx::Canvas;
use metallium_programs::fs::Fs;
use metallium_programs::*;

#[path = "../logo.rs"]
mod logo;

const KEY_ENTER: u32 = 28;
const KEY_BACKSPACE: u32 = 14;
const SCROLLBACK: usize = 300;
const HELP: &str =
    "help  fetch  clear  echo TEXT  pwd  cd DIR  ls [DIR]  cat FILE  mkdir DIR  rm FILE  size";

struct Term {
    w: i32,
    h: i32,
    /// Colour, text, and for the rows beside the `fetch` logo, which slice of it (1 is the top; 0: none).
    lines: Vec<(u32, String, u8)>,
    input: String,
    cwd: String,
    /// The whole screen (the page is the part above the navigation bar).
    screen: (i32, i32),
}

/// Turn `p` (absolute or relative to `cwd`) into a clean absolute path.
fn resolve(cwd: &str, p: &str) -> String {
    let full = if p.starts_with('/') {
        String::from(p)
    } else {
        format!("{cwd}/{p}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for c in full.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    format!("/{}", parts.join("/"))
}

impl Term {
    fn say(&mut self, colour: u32, text: &str) {
        for l in text.split('\n') {
            self.lines.push((colour, l.to_string(), 0));
        }
        let extra = self.lines.len().saturating_sub(SCROLLBACK);
        self.lines.drain(..extra);
    }

    fn face(&self) -> &'static metallium_gfx::typeface::Face {
        Fonts::for_metrics(&Metrics::for_screen(self.w, self.h)).mono
    }

    fn run(&mut self, line: &str) {
        let prompt = format!("{} > {}", self.cwd, line);
        self.say(ACCENTS[0], &prompt);
        let mut it = line.split_whitespace();
        let Some(cmd) = it.next() else { return };
        let arg = it.next();
        let rest = line.trim_start()[cmd.len()..].trim();
        match cmd {
            "help" => self.say(theme::SUBTLE, HELP),
            "clear" => self.lines.clear(),
            "echo" => self.say(theme::FOREGROUND, rest),
            "pwd" => {
                let c = self.cwd.clone();
                self.say(theme::FOREGROUND, &c)
            }
            "fetch" => self.fetch(),
            "size" => {
                let t = format!("{}x{} pixels, {} columns", self.w, self.h, self.cols());
                self.say(theme::FOREGROUND, &t)
            }
            "cd" => {
                let p = resolve(&self.cwd, arg.unwrap_or("/"));
                match Fs::open().and_then(|fs| fs.stat(&p).map_err(|e| e)) {
                    Ok((_, kind)) if kind != 2 => self.say(ERR, "not a directory"),
                    Ok(_) => self.cwd = p,
                    Err(_) => self.say(ERR, "no such directory"),
                }
            }
            "ls" => {
                let p = resolve(&self.cwd, arg.unwrap_or("."));
                let mut buf = [0u8; 3000];
                match Fs::open().and_then(|fs| fs.list(&p, &mut buf)) {
                    Ok(n) => {
                        let s = String::from_utf8_lossy(&buf[..n]).to_string();
                        self.say(theme::FOREGROUND, s.trim_end());
                    }
                    Err(e) => self.say(ERR, &format!("cannot list {p} (error {e})")),
                }
            }
            "cat" => match arg {
                None => self.say(ERR, "cat FILE"),
                Some(a) => {
                    let p = resolve(&self.cwd, a);
                    match metallium_programs::fs::read_to_string(&p) {
                        Ok(s) => self.say(theme::FOREGROUND, s.trim_end()),
                        Err(_) => self.say(ERR, &format!("cannot read {p}")),
                    }
                }
            },
            "mkdir" | "rm" => match arg {
                None => self.say(ERR, &format!("{cmd} NAME")),
                Some(a) => {
                    let p = resolve(&self.cwd, a);
                    let r = Fs::open().and_then(|fs| {
                        if cmd == "mkdir" {
                            fs.mkdir(&p)
                        } else {
                            fs.unlink(&p)
                        }
                    });
                    if let Err(e) = r {
                        self.say(ERR, &format!("{cmd} failed (error {e})"));
                    }
                }
            },
            _ => self.say(ERR, &format!("{cmd}: unknown command (try help)")),
        }
    }

    /// The machine summary beside the chip logo, as the OS console's `fetch` prints it.
    fn fetch(&mut self) {
        let sys = |page: u64| svc(SYSINFO, page, 0, 0, 0, 0);
        let name = |a: u64, b: u64| {
            let bytes: Vec<u8> = a
                .to_le_bytes()
                .iter()
                .chain(b.to_le_bytes().iter())
                .copied()
                .take_while(|&c| c != 0)
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let (s0, s1, dev) = (sys(0), sys(1), sys(19));
        let hz = s0[5].max(1);
        let secs = ticks() / hz;
        let (implementer, part) = (s0[1] >> 24 & 0xff, s0[1] >> 4 & 0xfff);
        let cpu = match (implementer, part) {
            (0x00, _) | (0x51, _) => String::from("QEMU virtual CPU"),
            (0x41, 0xd03) => String::from("Cortex-A53"),
            (0x41, 0xd05) => String::from("Cortex-A55"),
            (0x41, 0xd07) => String::from("Cortex-A57"),
            (0x41, 0xd08) => String::from("Cortex-A72"),
            (0x41, 0xd0b) => String::from("Cortex-A76"),
            (0x41, p) => format!("ARM part {p:#x}"),
            (i, p) => format!("implementer {i:#x} part {p:#x}"),
        };
        let (gpu, disk) = if dev[0] as i64 == 0 {
            (name(dev[1], dev[2]), name(dev[3], dev[4]))
        } else {
            (String::from("virtio-gpu"), String::from("virtio-blk"))
        };
        let iommu = if s1[1] != 0 {
            format!("Arm SMMUv3, {} devices confined", s1[2])
        } else {
            String::from("none")
        };
        let rows = [
            (
                "KERNEL",
                String::from("Metallium-OS 0.1 aarch64 microkernel"),
            ),
            (
                "UPTIME",
                format!("{}h {}m {:02}s", secs / 3600, secs / 60 % 60, secs % 60),
            ),
            ("CPU", format!("{}x {}", s0[4], cpu)),
            (
                "GPU",
                format!("{} {}x{}", gpu, self.screen.0, self.screen.1),
            ),
            (
                "RAM",
                format!(
                    "{} MiB / {} MiB",
                    (s0[2] - s0[3]) * 4096 >> 20,
                    s0[2] * 4096 >> 20
                ),
            ),
            ("STORAGE", disk),
            ("IOMMU", iommu),
            (
                "TASKS",
                format!("{} running, {} driver restarts", s1[3], s1[4]),
            ),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            self.lines
                .push((ACCENTS[3], format!("{k:<8}{v}"), i as u8 + 1));
        }
    }

    fn cols(&self) -> i32 {
        let m = Metrics::for_screen(self.w, self.h);
        (self.w - 2 * m.margin) / self.face().width("M").max(1)
    }

    fn draw(&self, px: &mut [u32]) {
        let m = Metrics::for_screen(self.w, self.h);
        let face = self.face();
        let (cw, ch) = (face.width("M").max(1), face.line_height() + 3);
        let mut c = Canvas::new(px, self.w, self.h, self.w);
        c.fill(c.bounds(), theme::BACKGROUND);
        let top = m.top;
        let rows = ((self.h - top - m.margin) / ch).max(1) as usize;
        let cols = self.cols().max(1) as usize;
        // wrap the scrollback to the width, then show the newest rows above the input line
        let side = 8 * ch;
        let indent = side + cw;
        let mut rows_text: Vec<(u32, String, u8)> = Vec::new();
        for (col, l, slice) in &self.lines {
            let chars: Vec<char> = l.chars().collect();
            if chars.is_empty() {
                rows_text.push((*col, String::new(), 0));
            }
            let width = if *slice > 0 {
                cols.saturating_sub((indent / cw) as usize + 1).max(1)
            } else {
                cols
            };
            for part in chars.chunks(width) {
                rows_text.push((*col, part.iter().collect(), *slice));
            }
        }
        let prompt = format!("{} > {}_", self.cwd, self.input);
        let pc: Vec<char> = prompt.chars().collect();
        let pparts: Vec<String> = pc.chunks(cols).map(|p| p.iter().collect()).collect();
        for p in &pparts {
            rows_text.push((ACCENTS[3], p.clone(), 0));
        }
        let start = rows_text.len().saturating_sub(rows);
        // the logo beside `fetch`, drawn at the size of its eight rows (nearest neighbour), a row's slice at a time
        let mut art: Option<Vec<u32>> = None;
        for (i, (col, t, slice)) in rows_text[start..].iter().enumerate() {
            let y = top + i as i32 * ch;
            if *slice == 0 {
                c.label(m.margin, y, face, *col, 255, t);
                continue;
            }
            let art = art.get_or_insert_with(|| {
                let mut src = alloc::vec![0u32; logo::SIZE * logo::SIZE];
                logo::draw(&mut src, logo::SIZE, 0, 0, 0x404040, 0xC0C0C0, 0xFFFFFF);
                let n = side as usize;
                (0..n * n)
                    .map(|k| src[(k / n * logo::SIZE / n) * logo::SIZE + (k % n * logo::SIZE / n)])
                    .collect()
            });
            let from = (*slice as i32 - 1) * ch;
            c.blit(
                &art[(from * side) as usize..((from + ch) * side) as usize],
                side,
                ch,
                side,
                m.margin,
                y,
            );
            c.label(m.margin + indent, y, face, *col, 255, t);
        }
    }
}

const ERR: u32 = 0xFF5555;

fn main(_c: &Ctx) -> u64 {
    let mut t = OsTransport::default();
    let Ok(mut conn) = Connection::connect(&mut t) else {
        println!("[terminal] no display endpoint: is `permission = display` in the manifest?");
        return 1;
    };
    let (sw, sh) = conn.screen(&mut t);
    let Ok(num) = conn.create(&mut t, sw, sh, None) else {
        return 2;
    };
    let _ = conn.set_title(&mut t, num, "Terminal");
    let mut term = Term {
        w: sw as i32,
        h: sh as i32,
        lines: Vec::new(),
        input: String::new(),
        cwd: String::from("/"),
        screen: (sw as i32, sh as i32),
    };
    term.say(
        theme::SUBTLE,
        "eclipse terminal. type help for the commands; Esc closes this page.",
    );
    let mut redraw = true;
    loop {
        while let Some(e) = conn.next_event(&mut t) {
            match e.kind {
                ev::CONFIGURE => {
                    term.w = e.a as i32;
                    term.h = e.b as i32;
                    redraw = true;
                }
                ev::KEY if e.b != 0 => {
                    let (code, ch) = (e.a as u32, e.d as u32);
                    if code == KEY_ENTER {
                        let line = core::mem::take(&mut term.input);
                        term.run(&line);
                    } else if code == KEY_BACKSPACE {
                        term.input.pop();
                    } else if let Some(c) =
                        char::from_u32(ch).filter(|c| !c.is_control() && ch != 0)
                    {
                        term.input.push(c);
                    }
                    redraw = true;
                }
                // a tap on the text area: ask for the on-screen keyboard
                ev::POINTER_BUTTON if e.a == 1 && e.b == 1 => {
                    let _ = conn.want(&mut t, num, want::TEXT_INPUT);
                }
                ev::CLOSE_REQUEST => {
                    conn.destroy(&mut t, num);
                    return 0;
                }
                _ => {}
            }
        }
        if redraw {
            if let Some(px) = conn.back_buffer(&mut t, num) {
                term.draw(px);
                let _ = conn.commit(&mut t, num, None, false);
                redraw = false;
            }
        }
        conn.wait(&mut t, 0);
    }
}

program!("terminal", main);
