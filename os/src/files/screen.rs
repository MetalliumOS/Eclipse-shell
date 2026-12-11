//! The Files program's screen: layout, drawing and hit testing, with no system calls (so it can be drawn on the host too). Metro like the rest of the system:
//! the path in capitals across the top (each part a link back to that folder), the folder's or file's name in large type, a line saying what is in it, then
//! a row per item with a square icon (folders in the accent, files with their extension). A text file is shown in the terminal's monospace face, at the
//! user's text size, with line numbers.
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use eclipse_ui::fonts::{self, Fonts};
use eclipse_ui::metrics::Metrics;
use eclipse_ui::metro::{self, face_of};
use eclipse_ui::theme::{Look, ON_ACCENT};
use metallium_draw::{CommandList, Full, NoImages, Rect as GRect};
use metallium_gfx::{Canvas, Rect};

/// The colour of a problem (a folder that cannot be listed, a file that cannot be read).
const ERR: u32 = 0xE0453A;

pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// What the screen shows.
pub enum Body {
    /// A folder: what is in it, or the error listing it gave.
    List { entries: Vec<Entry>, error: Option<i64> },
    /// A text file: its lines (not yet wrapped), whether it was cut short, and its size.
    Text { lines: Vec<String>, cut: bool, size: u64 },
    /// A file that cannot be shown, and why.
    Problem { why: &'static str, size: u64 },
}

/// What a tap at a point hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A part of the path: the folder to go to.
    Crumb(String),
    /// Row `i` of the folder.
    Row(usize),
    None,
}

/// One screen: its size, the user's look, the path shown (a folder, or a file) and what is in it.
pub struct Screen<'a> {
    pub w: i32,
    pub h: i32,
    pub look: &'a Look,
    pub path: &'a str,
    pub body: &'a Body,
}

pub fn human(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1024 * 1024 {
        format!("{}.{} KiB", n / 1024, n % 1024 * 10 / 1024)
    } else {
        format!("{}.{} MiB", n / (1024 * 1024), n % (1024 * 1024) * 10 / (1024 * 1024))
    }
}

/// The parent of a path ("/" for the top and for "/x").
pub fn parent(p: &str) -> String {
    match p.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(i) => String::from(&p[..i]),
    }
}

/// A file's extension in capitals for its icon ("TXT"), at most four letters; none for a name without one.
fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty() && ext.len() <= 4).then(|| metro::upper(ext))
}

impl Screen<'_> {
    fn m(&self) -> Metrics {
        Metrics::for_screen(self.w, self.h)
    }

    fn f(&self, m: &Metrics) -> Fonts {
        self.look.fonts(m)
    }

    /// The folders the path line links to, and the name shown in large type.
    fn parts(&self) -> (Vec<(String, String)>, String) {
        // the folder shown, or the folder the file is in
        let folder = match self.body {
            Body::List { .. } => String::from(self.path),
            _ => parent(self.path),
        };
        let mut crumbs = alloc::vec![(String::from("Files"), String::from("/"))];
        let mut at = String::new();
        for part in folder.split('/').filter(|s| !s.is_empty()) {
            at.push('/');
            at.push_str(part);
            crumbs.push((String::from(part), at.clone()));
        }
        let title = match self.body {
            Body::List { .. } => crumbs.pop().map(|(n, _)| n).filter(|_| folder != "/").unwrap_or_else(|| String::from("files")),
            _ => String::from(self.path.rsplit('/').next().unwrap_or("file")),
        };
        if matches!(self.body, Body::List { .. }) && folder == "/" {
            crumbs.clear(); // at the top the title says it all
        }
        (crumbs, title)
    }

    /// The path line's links, laid out (in page coordinates, unscrolled): where there is not room for all, the first ones give way to "...".
    fn crumbs(&self) -> Vec<(Rect, String, String)> {
        let m = self.m();
        let f = self.f(&m);
        let face = metro::caps_face(&f);
        let (crumbs, _) = self.parts();
        let sep = face.width("  >  ");
        let widths: Vec<i32> = crumbs.iter().map(|(n, _)| face.width(&metro::upper(n))).collect();
        let room = self.w - 2 * m.margin;
        let mut first = 0;
        let total = |from: usize| widths[from..].iter().sum::<i32>() + sep * (widths.len() - from) as i32 + if from > 0 { face.width("...") + sep } else { 0 };
        while first + 1 < crumbs.len() && total(first) > room {
            first += 1;
        }
        let h = face.line_height() + 12;
        let mut x = m.margin;
        let mut out = Vec::new();
        if first > 0 {
            out.push((Rect::new(x, m.margin, face.width("..."), h), String::from("..."), String::new()));
            x += face.width("...") + sep;
        }
        for (i, (name, path)) in crumbs.iter().enumerate().skip(first) {
            out.push((Rect::new(x, m.margin, widths[i], h), metro::upper(name), path.clone()));
            x += widths[i] + sep;
        }
        out
    }

    /// The line under the title: what the folder holds, or the file's size.
    fn summary(&self) -> String {
        match self.body {
            Body::List { error: Some(_), .. } => String::new(),
            Body::List { entries, .. } => {
                let dirs = entries.iter().filter(|e| e.dir).count();
                let files = entries.len() - dirs;
                let n = |k: usize, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
                match (dirs, files) {
                    (0, 0) => String::new(), // (the page says so below)
                    (d, 0) => n(d, "folder", "folders"),
                    (0, f) => n(f, "file", "files"),
                    (d, f) => format!("{}, {}", n(d, "folder", "folders"), n(f, "file", "files")),
                }
            }
            Body::Text { size, cut: true, .. } => format!("{}, the first 4 KiB shown", human(*size)),
            Body::Text { size, .. } | Body::Problem { size, .. } => human(*size),
        }
    }

    fn title_face(&self, title: &str) -> &'static metallium_gfx::typeface::Face {
        metro::title_face(title, self.w - 2 * self.m().margin)
    }

    /// The top of the title, and where the rows (or the text) start.
    fn head(&self) -> (i32, i32) {
        let m = self.m();
        let f = self.f(&m);
        let (crumbs, title) = self.parts();
        let mut y = m.margin;
        if !crumbs.is_empty() {
            y += metro::caps_face(&f).line_height() + 12;
        }
        let title_y = y;
        y += self.title_face(&title).line_height() + f.small.line_height() + m.margin;
        (title_y, y)
    }

    pub fn row_h(&self) -> i32 {
        let m = self.m();
        let f = self.f(&m);
        (f.body.line_height() + f.small.line_height() + 24).max(m.row.min(72))
    }

    /// Digits in the largest line number (at least two).
    fn digits(&self) -> usize {
        let Body::Text { lines, .. } = self.body else { return 2 };
        format!("{}", lines.len()).len().max(2)
    }

    /// The text view's size (percent), cell width, line height, how many columns fit beside the line numbers, and the numbers' width.
    fn text_grid(&self) -> (i32, i32, i32, usize, i32) {
        let m = self.m();
        let scale = fonts::mono_scale(&m, self.look.text_size);
        let (cw, line) = fonts::mono_cell(scale);
        let gutter = (self.digits() as i32 + 1) * cw;
        let cols = ((self.w - 2 * m.margin - gutter) / cw).max(8) as usize;
        (scale, cw, line + 4, cols, gutter)
    }

    /// The file's lines wrapped to the width: (line number where a line starts, its text).
    fn wrapped(&self) -> Vec<(Option<usize>, String)> {
        let Body::Text { lines, .. } = self.body else { return Vec::new() };
        let (_, _, _, cols, _) = self.text_grid();
        let mut out = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let mut rest: Vec<char> = l.chars().collect();
            let mut first = true;
            loop {
                if rest.len() <= cols {
                    out.push((first.then_some(i + 1), rest.iter().collect()));
                    break;
                }
                // break after the last space that fits, or mid-word where a word is longer than the line
                let at = rest[..cols].iter().rposition(|c| *c == ' ').map_or(cols, |k| k + 1);
                out.push((first.then_some(i + 1), rest[..at].iter().collect::<String>().trim_end().into()));
                rest.drain(..at);
                first = false;
            }
        }
        out
    }

    /// The height of everything on the page (for scrolling).
    pub fn content_h(&self) -> i32 {
        let m = self.m();
        let (_, top) = self.head();
        match self.body {
            Body::List { entries, .. } => top + (entries.len().max(1) as i32) * self.row_h() + m.margin,
            Body::Text { .. } => top + self.wrapped().len() as i32 * self.text_grid().2 + m.margin,
            Body::Problem { .. } => self.h,
        }
    }

    /// Row `i`'s rectangle on the page (unscrolled).
    pub fn row_rect(&self, i: usize) -> Rect {
        let (_, top) = self.head();
        Rect::new(0, top + i as i32 * self.row_h(), self.w, self.row_h())
    }

    /// What a tap at page point (x, y) (unscrolled) hit.
    pub fn hit(&self, x: i32, y: i32) -> Hit {
        for (r, _, path) in self.crumbs() {
            if !path.is_empty() && Rect::new(r.x - 8, r.y - 8, r.w + 16, r.h + 16).contains(x, y) {
                return Hit::Crumb(path);
            }
        }
        if let Body::List { entries, .. } = self.body {
            if let Some(i) = (0..entries.len()).find(|&i| self.row_rect(i).contains(x, y)) {
                return Hit::Row(i);
            }
        }
        Hit::None
    }

    /// The page scrolled by `oy` (0 or less), with row `pressed` highlighted, as a command list: all of it but the lines of a text file, which are in the monospace
    /// face at a percentage of its size and have no command (see [`Screen::draw`]).
    pub fn record(&self, l: &mut CommandList, oy: i32, pressed: Option<usize>) -> Result<(), Full> {
        let m = self.m();
        let f = self.f(&m);
        let pal = self.look.pal();
        let accent = self.look.accent();
        let g = |r: Rect| GRect::new(r.x, r.y, r.w, r.h);
        l.fill(GRect::new(0, 0, self.w, self.h), pal.background)?;
        // the path to here, each part a link back to that folder (the separators subdued)
        let caps = metro::caps_face(&f);
        let crumbs = self.crumbs();
        let n = crumbs.len();
        for (k, (r, name, _)) in crumbs.iter().enumerate() {
            l.label(r.x, r.y + oy + 6, face_of(caps), pal.foreground, 255, name)?;
            if k + 1 < n {
                l.label(r.right() + caps.width("  "), r.y + oy + 6, face_of(caps), pal.subtle, 255, ">")?;
            }
        }
        let (_, title) = self.parts();
        let (title_y, top) = self.head();
        let tf = self.title_face(&title);
        let tn = tf.fit(&title, self.w - 2 * m.margin);
        l.label(m.margin - 2, title_y + oy, face_of(tf), pal.foreground, 255, &title.chars().take(tn).collect::<String>())?;
        l.label(m.margin, title_y + oy + tf.line_height(), face_of(f.small), pal.subtle, 255, &self.summary())?;
        match self.body {
            Body::List { entries, error } => {
                if let Some(e) = error {
                    return l.label(m.margin, top + oy, face_of(f.body), ERR, 255, &format!("This folder cannot be opened (error {e})."));
                }
                if entries.is_empty() {
                    return l.label(m.margin, top + oy, face_of(f.body), pal.subtle, 255, "Nothing here yet.");
                }
                let rh = self.row_h();
                let sq = (rh - 16).min(56);
                for (i, e) in entries.iter().enumerate() {
                    let r = self.row_rect(i);
                    let y = r.y + oy;
                    if y + rh < 0 || y > self.h {
                        continue;
                    }
                    if pressed == Some(i) {
                        l.fill(GRect::new(0, y, self.w, rh), pal.panel)?;
                    }
                    let icon = Rect::new(m.margin, y + (rh - sq) / 2, sq, sq);
                    if e.dir {
                        l.fill(g(icon), accent)?;
                        record_folder(l, icon, ON_ACCENT)?;
                    } else {
                        l.fill(g(icon), pal.panel_active)?;
                        match extension(&e.name) {
                            Some(ext) => {
                                let (w, lh) = (f.small.width(&ext), f.small.line_height());
                                l.label(icon.x + (icon.w - w) / 2, icon.y + (icon.h - lh) / 2, face_of(f.small), pal.foreground, 255, &ext)?
                            }
                            None => record_page(l, icon, pal.foreground)?,
                        }
                    }
                    let x = icon.right() + m.margin / 2 + 4;
                    let room = self.w - x - m.margin;
                    let nn = f.body.fit(&e.name, room);
                    let ty = y + (rh - f.body.line_height() - f.small.line_height()) / 2;
                    l.label(x, ty, face_of(f.body), pal.foreground, 255, &e.name.chars().take(nn).collect::<String>())?;
                    let detail = if e.dir { String::from("folder") } else { human(e.size) };
                    l.label(x, ty + f.body.line_height(), face_of(f.small), pal.subtle, 255, &detail)?;
                }
            }
            Body::Text { .. } => {}
            Body::Problem { why, .. } => l.label(m.margin, top + oy, face_of(f.body), pal.subtle, 255, why)?,
        }
        Ok(())
    }

    /// The whole page on a canvas (for a text file, which a window cannot have drawn from a list): [`Screen::record`] drawn, then the file's lines in the monospace face.
    pub fn draw(&self, c: &mut Canvas, oy: i32, pressed: Option<usize>) {
        let mut l = CommandList::new();
        let _ = self.record(&mut l, oy, pressed);
        metallium_draw_soft::render(&l, &NoImages, c);
        if let Body::Text { .. } = self.body {
            let m = self.m();
            let pal = self.look.pal();
            let (_, top) = self.head();
            let (scale, _, lh, _, gutter) = self.text_grid();
            let digits = self.digits();
            for (i, (num, text)) in self.wrapped().iter().enumerate() {
                let y = top + oy + i as i32 * lh;
                if y + lh < 0 || y > self.h {
                    continue;
                }
                if let Some(k) = num {
                    let s = format!("{k:>digits$}");
                    fonts::mono_label(c, m.margin, y, scale, pal.disabled, &s);
                }
                fonts::mono_label(c, m.margin + gutter, y, scale, pal.foreground, text);
            }
        }
    }
}

/// A folder glyph in the middle of `r`: an outline with a tab.
fn record_folder(l: &mut CommandList, r: Rect, ink: u32) -> Result<(), Full> {
    let s = r.w * 5 / 10;
    let (x, y) = (r.x + (r.w - s) / 2, r.y + (r.h - s * 3 / 4) / 2);
    let h = s * 3 / 4;
    let t = 2;
    let g = |x, y, w, h| GRect::new(x, y, w, h);
    // the tab, then the body's four sides
    l.fill(g(x, y - t * 2, s * 2 / 5, t * 2), ink)?;
    for b in [g(x, y, s, t), g(x, y + h - t, s, t), g(x, y, t, h), g(x + s - t, y, t, h)] {
        l.fill(b, ink)?;
    }
    Ok(())
}

/// A page glyph in the middle of `r`: an outline with three lines of "text".
fn record_page(l: &mut CommandList, r: Rect, ink: u32) -> Result<(), Full> {
    let w = r.w * 4 / 10;
    let h = w * 5 / 4;
    let (x, y) = (r.x + (r.w - w) / 2, r.y + (r.h - h) / 2);
    let t = 2;
    let g = |x, y, w, h| GRect::new(x, y, w, h);
    for b in [g(x, y, w, t), g(x, y + h - t, w, t), g(x, y, t, h), g(x + w - t, y, t, h)] {
        l.fill(b, ink)?;
    }
    for k in 1..4 {
        l.fill(g(x + w / 5, y + h * k / 4, w * 3 / 5, t), ink)?;
    }
    Ok(())
}
