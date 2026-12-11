use super::*;
use eclipse_ui::theme;

const SCREENS: &[(i32, i32)] = &[(360, 640), (720, 1280), (1080, 2340), (2340, 1080), (1024, 768), (1920, 1080)];

fn swipe(s: &mut Shell, from: (i32, i32), to: (i32, i32), t0: u32) -> Option<Action> {
    s.pointer(&pointer(from.0, from.1, Phase::Down, t0), t0);
    let mut act = None;
    for k in 1..=10 {
        let (x, y) = (from.0 + (to.0 - from.0) * k / 10, from.1 + (to.1 - from.1) * k / 10);
        act = s.pointer(&pointer(x, y, Phase::Move, t0 + k as u32 * 10), t0 + k as u32 * 10).or(act);
    }
    s.pointer(&pointer(to.0, to.1, Phase::Up, t0 + 110), t0 + 110).or(act)
}

fn tap(s: &mut Shell, x: i32, y: i32, t: u32) -> Option<Action> {
    s.pointer(&pointer(x, y, Phase::Down, t), t);
    s.pointer(&pointer(x, y, Phase::Up, t + 60), t + 60)
}

fn settle(s: &mut Shell, mut t: u32) -> u32 {
    for _ in 0..400 {
        t += 16;
        if !s.tick(t) {
            break;
        }
    }
    t
}

#[test]
fn it_starts_on_the_start_screen() {
    let s = Shell::new(1024, 768);
    assert_eq!(s.page(), 0);
    assert!(s.grid_rows() >= 2);
}

#[test]
fn every_tile_lies_inside_the_screen_width_on_every_screen() {
    for &(w, h) in SCREENS {
        let s = Shell::new(w, h);
        for i in 0..APPS.len() {
            let r = s.tile_rect(i, 0);
            assert!(r.x >= 0 && r.right() <= w, "{w}x{h}: tile {} spans {}..{}", APPS[i].name, r.x, r.right());
        }
    }
}

#[test]
fn tiles_never_overlap_on_any_screen() {
    for &(w, h) in SCREENS {
        let s = Shell::new(w, h);
        for i in 0..APPS.len() {
            for j in i + 1..APPS.len() {
                let (a, b) = (s.tile_rect(i, 0), s.tile_rect(j, 0));
                assert!(!a.overlaps(&b), "{w}x{h}: {} and {} overlap", APPS[i].name, APPS[j].name);
            }
        }
    }
}

#[test]
fn a_phone_shows_a_wide_tile_across_the_screen_and_two_mediums_below_it() {
    let s = Shell::new(360, 640);
    let (t, a, b) = (s.tile_rect(0, 0), s.tile_rect(1, 0), s.tile_rect(2, 0));
    assert_eq!(t.w, s.metrics().grid_w());
    assert_eq!((a.y, b.y), (t.bottom() + s.metrics().gutter, t.bottom() + s.metrics().gutter));
    assert!(a.x < b.x && a.right() <= b.x);
}

#[test]
fn every_tile_has_a_program_and_the_start_screen_fits_a_phone() {
    assert!(APPS.iter().all(|a| a.program.is_some()), "no placeholder tiles");
    let s = Shell::new(360, 640);
    let last = (0..APPS.len()).map(|i| s.tile_rect(i, 0).bottom()).max().unwrap();
    assert!(last <= 640, "the tiles end at {last}, inside the phone");
    // (and the program list lists the same programs)
    assert_eq!(s.order.len(), APPS.len());
}

#[test]
fn a_swipe_left_goes_to_the_app_list_and_back() {
    for &(w, h) in &[(1024, 768), (360, 640)] {
        let mut s = Shell::new(w, h);
        swipe(&mut s, (w * 4 / 5, h / 2), (w / 5, h / 2), 0);
        settle(&mut s, 110);
        assert_eq!(s.page(), 1, "{w}x{h}");
        assert_eq!(s.pan.pixel(), -w);
        swipe(&mut s, (w / 5, h / 2), (w * 4 / 5, h / 2), 3000);
        settle(&mut s, 3110);
        assert_eq!(s.page(), 0);
        assert_eq!(s.pan.pixel(), 0);
    }
}

#[test]
fn a_short_drag_stays_on_the_page() {
    let mut s = Shell::new(1024, 768);
    swipe(&mut s, (500, 400), (440, 400), 0);
    settle(&mut s, 110);
    assert_eq!(s.pan.pixel(), 0);
}

#[test]
fn tapping_a_tile_launches_it() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        let r = s.tile_rect(1, 0);
        assert_eq!(tap(&mut s, r.x + 10, r.y + 10, 0), Some(Action::Launch(1)), "{w}x{h}");
        assert_eq!(s.program(1), Some("welcome"));
    }
}

#[test]
fn tapping_a_list_row_launches_it() {
    let mut s = Shell::new(1024, 768);
    s.flip(0);
    settle(&mut s, 0);
    assert_eq!(s.page(), 1);
    // the list is in name order, so each row is found by its tile, not its place in APPS
    for i in 0..APPS.len() {
        let (x, y) = s.row_center(i);
        assert_eq!(tap(&mut s, x, y, 5000 + i as u32 * 1000), Some(Action::Launch(i)), "{}", APPS[i].name);
    }
}

#[test]
fn a_launch_marks_the_tile_and_shows_a_status_line_that_goes_away() {
    let mut s = Shell::new(1024, 768);
    s.launched(1, true, String::from("Welcome started"), 1000);
    assert!(s.running[1] && s.animating());
    assert!(!s.tick(2000)); // still showing, nothing changed
    assert!(s.tick(1000 + TOAST_MS)); // the line is taken down: a repaint
    assert!(!s.animating());
    s.launched(1, false, String::from("could not start"), 9000);
    assert!(!s.running[1]);
}

#[test]
fn drawing_fits_the_canvas_on_every_screen() {
    for &(w, h) in SCREENS {
        let mut px = alloc::vec![0u32; (w * h) as usize];
        let mut s = Shell::new(w, h);
        s.toast(String::from("hello"), 0);
        s.draw(&mut Canvas::new(&mut px, w, h, w));
        assert!(px.iter().any(|&p| p == ACCENTS[0]), "{w}x{h}: the first tile is drawn in its accent");
    }
}

#[test]
fn the_program_list_is_in_name_order() {
    let s = Shell::new(360, 640);
    let names: Vec<&str> = s.order.iter().map(|&i| APPS[i].name).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert_eq!(names.len(), APPS.len());
}

#[test]
fn the_arrow_under_the_tiles_opens_the_program_list() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        let last = (0..APPS.len()).map(|i| s.tile_rect(i, 0).bottom()).max().unwrap();
        assert!(s.arrow(0).y > last, "{w}x{h}: below the tiles");
        assert!(s.arrow(0).right() <= w);
        // scroll to the bottom so the arrow is on the screen, then tap it
        let mut t = 0;
        for _ in 0..8 {
            swipe(&mut s, (w / 2, h * 4 / 5), (w / 2, h / 5), t);
            t = settle(&mut s, t + 110);
        }
        let (x, y) = s.arrow_center();
        assert!(y < h, "{w}x{h}: reachable by scrolling");
        assert_eq!(tap(&mut s, x, y, t + 100), None);
        settle(&mut s, t + 200);
        assert_eq!(s.page(), 1, "{w}x{h}");
    }
}

#[test]
fn the_content_starts_below_the_status_bar() {
    for &(w, h) in SCREENS {
        let s = Shell::with_inset(w, h, 40);
        let plain = Shell::new(w, h);
        assert_eq!(s.tile_rect(0, 0).y, plain.tile_rect(0, 0).y + 40, "{w}x{h}");
    }
}

#[test]
fn there_are_no_page_dots_or_footer_and_the_light_theme_is_light() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        s.set_look(theme::Palette::LIGHT, 0);
        let mut px = alloc::vec![0u32; (w * h) as usize];
        s.draw(&mut Canvas::new(&mut px, w, h, w));
        let m = *s.metrics();
        // the bottom strip under the screen's last tile row is plain background: no dots, no name, no buttons
        let bottom: Vec<u32> = (h - 6..h).flat_map(|y| (0..w).map(move |x| (y * w + x) as usize)).map(|i| px[i]).collect();
        let tiles_end = (0..APPS.len()).map(|i| s.tile_rect(i, 0).bottom()).max().unwrap();
        if tiles_end + m.margin < h - 6 {
            assert!(bottom.iter().all(|p| *p == 0xFFFFFF), "{w}x{h}: an empty, light bottom");
        }
        assert!(px.iter().filter(|p| **p == 0xFFFFFF).count() > px.len() / 10, "{w}x{h}: a light background");
    }
}

#[test]
fn the_text_size_changes_the_tile_names_and_the_list() {
    for &(w, h) in SCREENS {
        let draw = |step: u32| {
            let mut s = Shell::new(w, h);
            s.set_look(theme::Palette::DARK, step);
            let mut px = alloc::vec![0u32; (w * h) as usize];
            s.draw(&mut Canvas::new(&mut px, w, h, w));
            px
        };
        assert_ne!(draw(0), draw(2), "{w}x{h}: the start screen's text grows");
        let mut s = Shell::new(w, h);
        let row = s.row_h();
        s.set_look(theme::Palette::DARK, 2);
        assert!(s.row_h() > row, "{w}x{h}: list rows grow with the text");
    }
}

/// The start screen and the program list in several states, hashed: taken from the code that drew straight on the canvas, before it was recorded into a command
/// list.
#[test]
fn drawing_the_start_screen_is_pixel_for_pixel_what_it_was() {
    let mut all = Vec::new();
    for &(w, h) in SCREENS {
        for dark in [true, false] {
            let mut s = Shell::new(w, h);
            s.set_look(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT }, 0);
            let mut shots = Vec::new();
            let mut snap = |s: &Shell, shots: &mut Vec<Vec<u32>>| {
                let mut px = alloc::vec![0x505050u32; (w * h) as usize];
                s.draw(&mut Canvas::new(&mut px, w, h, w));
                shots.push(px);
            };
            snap(&s, &mut shots);
            s.set_running(0, true);
            s.set_running(2, true);
            s.toast("Opening Settings".into(), 0);
            snap(&s, &mut shots);
            // half way to the program list
            s.pointer(&pointer(w * 3 / 4, h / 2, Phase::Down, 1000), 1000);
            for k in 1..=5 {
                s.pointer(&pointer(w * 3 / 4 - k * w / 14, h / 2, Phase::Move, 1000 + k as u32 * 10), 1000 + k as u32 * 10);
            }
            snap(&s, &mut shots);
            s.pointer(&pointer(w / 4, h / 2, Phase::Up, 1100), 1100);
            settle(&mut s, 1100);
            snap(&s, &mut shots);
            for px in shots {
                all.extend(px);
            }
        }
    }
    assert!(all.iter().any(|&p| p != 0x505050));
    assert_eq!(all.iter().fold(0xcbf29ce484222325u64, |h, &p| (h ^ p as u64).wrapping_mul(0x100000001b3)), 1983538053640042728);
}
