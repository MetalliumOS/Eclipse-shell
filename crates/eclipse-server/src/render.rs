//! Drawing the screen: only damaged areas, back to front; windows are opaque, so each pixel is written once per window that covers
//! it. The pointer is drawn in software, last.
use crate::{intersect, Host, Rect, Server, State, Window};
use alloc::vec::Vec;
use metallium_draw::NoImages;
use metallium_draw_soft::render_at;
use metallium_gfx::{Canvas, Rect as GRect};

/// The arrow: `#` outline, `.` fill, 12 x 19, hot spot at the top left.
const ARROW: [&str; 19] = [
    "#           ",
    "##          ",
    "#.#         ",
    "#..#        ",
    "#...#       ",
    "#....#      ",
    "#.....#     ",
    "#......#    ",
    "#.......#   ",
    "#........#  ",
    "#.........# ",
    "#..........#",
    "#......#####",
    "#...#..#    ",
    "#..# #..#   ",
    "#.#  #..#   ",
    "##    #..#  ",
    "      #..#  ",
    "       ##   ",
];
pub(crate) const CURSOR_W: i32 = 12;
pub(crate) const CURSOR_H: i32 = 19;

impl State {
    pub(crate) fn cursor_rect(&self) -> Option<Rect> {
        // (a touch-only machine, such as a phone, builds with ECLIPSE_HIDE_POINTER=1: the pointer still routes input, but nothing is drawn)
        if option_env!("ECLIPSE_HIDE_POINTER").is_some() {
            return None;
        }
        let over = self.grab.or(self.pointer_over).and_then(|id| self.win(id));
        if over.is_some_and(|w| w.cursor == eclipse_proto::cursor::NONE) {
            return None;
        }
        Some(Rect::new(self.pointer.0, self.pointer.1, CURSOR_W, CURSOR_H))
    }
    pub(crate) fn cursor_moved(&self) -> bool {
        self.cursor_rect() != self.cursor_drawn
    }
}

fn fill(fb: &mut [u32], stride: i32, r: Rect, color: u32) {
    for y in r.y..r.bottom() {
        let row = (y * stride) as usize;
        fb[row + r.x as usize..row + r.right() as usize].fill(color);
    }
}

/// Rectangles of at least this many pixels are offered to the GPU first (`Host::gpu_fill`): below that the CPU is faster than the round trip (measured on the OnePlus 6T:
/// a 540x400 fill is break-even at about 0.3 ms).
const GPU_FILL_MIN_PIXELS: i64 = 200_000;

fn fill_big(host: &mut dyn Host, fb: &mut [u32], stride: i32, r: Rect, color: u32) {
    if r.w as i64 * r.h as i64 >= GPU_FILL_MIN_PIXELS && !r.is_empty() && host.gpu_fill(r, color) {
        return;
    }
    fill(fb, stride, r, color);
}

impl Server {
    /// Bring `fb` (the screen, `stride` pixels a row) up to date. Returns the rectangles that changed, to present.
    pub fn render(&mut self, host: &mut dyn Host, fb: &mut [u32], stride: i32) -> Vec<Rect> {
        let screen = Rect::new(0, 0, self.st.screen.0, self.st.screen.1);
        if self.st.blank {
            // the screen timeout passed: dark until input comes (clients waiting for a frame are still answered, so none of them hangs)
            let any = !self.st.damage.rects.is_empty();
            self.st.damage.rects.clear();
            self.st.cursor_drawn = None;
            self.frames_done(host);
            self.st.flush_wakes(host);
            if !any {
                return Vec::new();
            }
            fill_big(host, fb, stride, screen, 0);
            return alloc::vec![screen];
        }
        // the pointer: where it was and where it is now
        let cur = self.st.cursor_rect();
        if cur != self.st.cursor_drawn {
            if let Some(r) = self.st.cursor_drawn {
                self.st.damage.add(r);
            }
            if let Some(r) = cur {
                self.st.damage.add(r);
            }
        }
        let damage: Vec<Rect> = core::mem::take(&mut self.st.damage.rects).iter().map(|r| intersect(r, &screen)).filter(|r| !r.is_empty()).collect();
        for r in &damage {
            self.paint(host, fb, stride, *r);
        }
        if let Some(text) = &self.st.error {
            let bar = error_bar(self.st.screen.0);
            if damage.iter().any(|d| d.overlaps(&bar)) {
                draw_error_bar(fb, stride, &screen, bar, text);
            }
        }
        if let Some(c) = cur {
            if damage.iter().any(|d| d.overlaps(&c)) {
                draw_cursor(fb, stride, &screen, c);
            }
        }
        self.st.cursor_drawn = cur;
        self.frames_done(host);
        self.st.flush_wakes(host);
        damage
    }

    fn paint(&mut self, host: &mut dyn Host, fb: &mut [u32], stride: i32, clip: Rect) {
        if !self.policy.paint_background(fb, stride, clip) {
            fill_big(host, fb, stride, clip, self.st.look.background);
        }
        let focus = self.st.focus;
        let look = self.st.look;
        let now = host.now_ms();
        for w in self.st.windows.iter().filter(|w| w.visible() && w.outer.overlaps(&clip)) {
            // a window in transition: how opaque, and how far below its place (a transition that has not started is at its first frame)
            let (alpha, dy) = w.fx.map_or((255, 0), |fx| fx.look(now, w.outer.h));
            let border = if focus == Some(w.id) { look.active_border } else { look.inactive_border };
            let pool = w.shown.and_then(|b| self.st.pool_shm(w.sess, b.pool));
            draw_window(host, fb, stride, clip, w, pool, border, look.background, alpha, dy);
        }
        self.policy.paint_overlay(fb, stride, clip);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_window(host: &mut dyn Host, fb: &mut [u32], stride: i32, clip: Rect, w: &Window, pool: Option<crate::ShmId>, border: u32, background: u32, alpha: u32, dy: i32) {
    if alpha < 255 || dy != 0 {
        return draw_window_fx(host, fb, stride, clip, w, pool, background, alpha, dy);
    }
    let client = w.client_rect();
    // the border: the outer rectangle less the client area, as four bands
    let o = w.outer;
    let b = w.border;
    for band in [
        Rect::new(o.x, o.y, o.w, b),
        Rect::new(o.x, o.bottom() - b, o.w, b),
        Rect::new(o.x, o.y + b, b, o.h - 2 * b),
        Rect::new(o.right() - b, o.y + b, b, o.h - 2 * b),
    ] {
        let r = intersect(&band, &clip);
        if !r.is_empty() {
            fill(fb, stride, r, border);
        }
    }
    let area = intersect(&client, &clip);
    if area.is_empty() {
        return;
    }
    if let Some((frame, _)) = &w.list {
        // a window drawn by a command list: the background, then the list on the client area (its origin is the client's corner; the clip keeps it inside)
        fill_big(host, fb, stride, area, background);
        let mut canvas = Canvas::new(fb, stride, i32::MAX, stride);
        canvas.set_clip(GRect::new(area.x, area.y, area.w, area.h));
        render_at(&frame.list, &NoImages, &mut canvas, client.x, client.y);
        return;
    }
    let Some(buf) = w.shown else {
        fill_big(host, fb, stride, area, background);
        return;
    };
    let (bw, bh) = (buf.w as i32, buf.h as i32);
    let base = buf.offset as usize * 1024 + w.front as usize * buf.w as usize * buf.h as usize;
    // the part of the client area the buffer covers (a buffer of the old size while a resize is under way is drawn clipped, the rest
    // is background)
    let covered = intersect(&area, &Rect::new(client.x, client.y, bw, bh));
    let Some(px) = pool.and_then(|s| host.shm(s)) else {
        fill_big(host, fb, stride, area, background);
        return;
    };
    // the part of the client area the buffer does not cover (a buffer of the old size while a resize is under way) is background
    if covered != area {
        fill(fb, stride, area, background); // (the pool is borrowed from the host here)
    }
    for y in covered.y..covered.bottom() {
        let src = base + ((y - client.y) * bw + (covered.x - client.x)) as usize;
        let dst = (y * stride + covered.x) as usize;
        let n = covered.w as usize;
        match px.get(src..src + n) {
            Some(s) => fb[dst..dst + n].copy_from_slice(s),
            None => fb[dst..dst + n].fill(background),
        }
    }
}

/// A window in transition: its client area `dy` pixels lower and blended over what is already on the screen with opacity `alpha` (0..=255).
/// (No border: pages have none.)
#[allow(clippy::too_many_arguments)]
fn draw_window_fx(host: &mut dyn Host, fb: &mut [u32], stride: i32, clip: Rect, w: &Window, pool: Option<crate::ShmId>, background: u32, alpha: u32, dy: i32) {
    let client = w.client_rect();
    if let Some((frame, _)) = &w.list {
        // a list is drawn into a small canvas the size of the part to show, then blended in like a buffer's rows
        let moved = Rect::new(client.x, client.y + dy, client.w, client.h);
        let area = intersect(&moved, &clip);
        if area.is_empty() {
            return;
        }
        let mut tmp = alloc::vec![background; area.w as usize * area.h as usize];
        let mut canvas = Canvas::new(&mut tmp, area.w, area.h, area.w);
        render_at(&frame.list, &NoImages, &mut canvas, moved.x - area.x, moved.y - area.y);
        for (row, y) in (area.y..area.bottom()).enumerate() {
            let dst = (y * stride + area.x) as usize;
            let n = area.w as usize;
            blend_row(&mut fb[dst..dst + n], &tmp[row * n..(row + 1) * n], alpha);
        }
        return;
    }
    let Some(buf) = w.shown else { return };
    let Some(px) = pool.and_then(|s| host.shm(s)) else { return };
    let (bw, bh) = (buf.w as i32, buf.h as i32);
    let base = buf.offset as usize * 1024 + w.front as usize * buf.w as usize * buf.h as usize;
    let moved = Rect::new(client.x, client.y + dy, bw.min(client.w), bh.min(client.h));
    let area = intersect(&moved, &clip);
    for y in area.y..area.bottom() {
        let src = base + ((y - moved.y) * bw + (area.x - moved.x)) as usize;
        let dst = (y * stride + area.x) as usize;
        let n = area.w as usize;
        let Some(s) = px.get(src..src + n) else { continue };
        blend_row(&mut fb[dst..dst + n], s, alpha);
    }
}

/// `src` over `dst` with opacity `alpha` (0..=255), channel by channel.
fn blend_row(dst: &mut [u32], src: &[u32], alpha: u32) {
    let inv = 255 - alpha;
    for (d, &c) in dst.iter_mut().zip(src) {
        let (r, g, b) = (((c >> 16) & 255) * alpha + ((*d >> 16) & 255) * inv, ((c >> 8) & 255) * alpha + ((*d >> 8) & 255) * inv, (c & 255) * alpha + (*d & 255) * inv);
        *d = (c & 0xFF00_0000) | ((r / 255) << 16) | ((g / 255) << 8) | (b / 255);
    }
}

fn draw_cursor(fb: &mut [u32], stride: i32, screen: &Rect, c: Rect) {
    for (dy, row) in ARROW.iter().enumerate() {
        for (dx, ch) in row.bytes().enumerate() {
            let (x, y) = (c.x + dx as i32, c.y + dy as i32);
            if !screen.contains(x, y) {
                continue;
            }
            let color = match ch {
                b'#' => 0x000000,
                b'.' => 0xFFFFFF,
                _ => continue,
            };
            fb[(y * stride + x) as usize] = color;
        }
    }
}

/// Where the error bar goes: across the top, tall enough for one line of the 5x9 font at twice its size.
pub(crate) fn error_bar(screen_w: i32) -> Rect {
    Rect::new(0, 0, screen_w, metallium_gfx::font::H * 2 + 10)
}

/// A dark red, unlike anything a window is likely to be, with a light line under it.
pub const BAR_BG: u32 = 0x7A1C24;
const BAR_LINE: u32 = 0xF2B8BE;
const BAR_FG: u32 = 0xFFFFFF;

fn draw_error_bar(fb: &mut [u32], stride: i32, screen: &Rect, bar: Rect, text: &str) {
    let bar = intersect(&bar, screen);
    fill(fb, stride, bar, BAR_BG);
    fill(fb, stride, intersect(&Rect::new(bar.x, bar.bottom() - 2, bar.w, 2), &bar), BAR_LINE);
    let scale = 2;
    let (mut x, y) = (8, 5);
    for ch in text.bytes() {
        if x + metallium_gfx::font::W * scale > bar.right() - 8 {
            break;
        }
        // (the font has printable ASCII; anything else shows as '?')
        let g = metallium_gfx::font::glyph(ch).or_else(|| metallium_gfx::font::glyph(b'?'));
        if let Some(rows) = g {
            for (gy, row) in rows.iter().enumerate() {
                for gx in 0..metallium_gfx::font::W {
                    if row & (1 << (metallium_gfx::font::W - 1 - gx)) != 0 {
                        let r = Rect::new(x + gx * scale, y + gy as i32 * scale, scale, scale);
                        fill(fb, stride, intersect(&r, &bar), BAR_FG);
                    }
                }
            }
        }
        x += metallium_gfx::font::ADVANCE * scale;
    }
}
