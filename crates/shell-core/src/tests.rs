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
fn the_start_screen_scrolls_down_to_the_last_tile_on_a_phone() {
    let mut s = Shell::new(360, 640);
    let last = APPS.len() - 1;
    assert!(s.tile_rect(last, 0).bottom() > 640, "this test needs a start screen taller than the phone");
    let mut t = 0;
    for _ in 0..6 {
        swipe(&mut s, (180, 560), (180, 100), t);
        t = settle(&mut s, t + 110);
    }
    assert_eq!(s.page(), 0);
    let r = s.tile_rect(last, s.pan.pixel());
    assert!(r.bottom() <= 640 && r.y >= 0, "the last tile is on the screen: {}..{}", r.y, r.bottom());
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
    let m = *s.metrics();
    assert_eq!(tap(&mut s, m.margin + 100, m.top + m.row * 2 + m.row / 2, 5000), Some(Action::Launch(2)));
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
fn the_device_name_is_in_the_footer_in_the_accent_colour_on_every_screen() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        let footer = |s: &Shell| -> Vec<u32> {
            let mut px = alloc::vec![0u32; (w * h) as usize];
            s.draw(&mut Canvas::new(&mut px, w, h, w));
            let m = s.metrics();
            // the left half of the footer, where the name goes (the dots are in the middle)
            (m.h - m.bottom..m.h).flat_map(|y| (0..m.w / 2 - 40).map(move |x| (y * w + x) as usize)).map(|i| px[i]).collect()
        };
        s.set_name("");
        let without = footer(&s);
        assert!(without.iter().all(|p| *p == theme::BACKGROUND), "{w}x{h}: nothing without a name");
        s.set_name("pocket-phone");
        s.set_accent(2);
        let with = footer(&s);
        assert!(with.iter().any(|p| *p != theme::BACKGROUND), "{w}x{h}: the name is drawn");
        assert!(with.iter().any(|p| p & 0xFF0000 > 0x800000 && p & 0x00FFFF < 0x002020), "{w}x{h}: and it is reddish, the accent 2");
        // a name too long for the footer is cut, never drawn over the dots or off the left half
        s.set_name("a-very-long-device-name-that-cannot-fit-in-the-footer-of-any-small-screen");
        let long = footer(&s);
        assert!(long.iter().any(|p| *p != theme::BACKGROUND), "{w}x{h}: a long name still shows");
    }
}

#[test]
fn the_session_buttons_sit_at_the_bottom_of_the_list_and_log_out_and_shut_down_need_two_taps() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        s.flip(0);
        let t = settle(&mut s, 0);
        let ox = s.pan.pixel();
        let b = (0..SESSION_BUTTONS.len()).map(|i| s.button_rect(i, ox)).collect::<Vec<_>>();
        let at = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let (x, y) = at(b[1]);
        assert_eq!(tap(&mut s, x, y, t + 100), Some(Action::SwitchUser), "{w}x{h}: one tap switches user");
        let (x, y) = at(b[0]);
        assert_eq!(tap(&mut s, x, y, t + 1000), None, "{w}x{h}: the first tap only arms");
        assert_eq!(tap(&mut s, x, y, t + 1500), Some(Action::Logout), "{w}x{h}: the second does it");
        assert_eq!(tap(&mut s, x, y, t + 2000), None, "{w}x{h}: and it is armed again from scratch");
        s.tick(t + 2000 + ARM_MS + 1);
        assert_eq!(tap(&mut s, x, y, t + 2000 + ARM_MS + 100), None, "{w}x{h}: a lapsed arming starts over");
        let (x, y) = at(b[2]);
        assert_eq!(tap(&mut s, x, y, t + 10_000), None, "{w}x{h}: shut down arms");
        assert_eq!(tap(&mut s, x, y, t + 10_500), Some(Action::Shutdown), "{w}x{h}: and does it");
        let (bx, by) = at(b[3]);
        assert_eq!(tap(&mut s, bx, by, t + 15_000), None, "{w}x{h}: boot loader arms");
        assert_eq!(tap(&mut s, bx, by, t + 15_500), Some(Action::Bootloader), "{w}x{h}: and does it");
        // a tap on the other button in between disarms
        let (lx, ly) = at(b[0]);
        assert_eq!(tap(&mut s, x, y, t + 20_000), None);
        assert_eq!(tap(&mut s, lx, ly, t + 20_100), None);
        assert_eq!(tap(&mut s, x, y, t + 20_200), None, "{w}x{h}: arming another button forgets the first");
        let mut px = alloc::vec![0u32; (w * h) as usize];
        s.draw(&mut Canvas::new(&mut px, w, h, w));
    }
}

#[test]
fn the_clock_is_drawn_at_the_right_of_the_footer_and_the_light_theme_is_light() {
    for &(w, h) in SCREENS {
        let mut s = Shell::new(w, h);
        s.set_name("");
        let right = |s: &Shell| -> Vec<u32> {
            let mut px = alloc::vec![0u32; (w * h) as usize];
            s.draw(&mut Canvas::new(&mut px, w, h, w));
            let m = s.metrics();
            (m.h - m.bottom..m.h).flat_map(|y| (m.w / 2 + 40..m.w).map(move |x| (y * w + x) as usize)).map(|i| px[i]).collect()
        };
        assert!(right(&s).iter().all(|p| *p == theme::BACKGROUND), "{w}x{h}: no clock until the time is known");
        assert!(s.set_clock(Some("13:05".into())));
        assert!(!s.set_clock(Some("13:05".into())), "the same text is no change");
        assert!(right(&s).iter().any(|p| *p == theme::FOREGROUND), "{w}x{h}: the clock");
        s.set_look(theme::Palette::LIGHT, 2);
        let light = right(&s);
        assert!(light.iter().filter(|p| **p == 0xFFFFFF).count() > light.len() / 2, "{w}x{h}: a light footer");
        assert!(light.iter().any(|p| *p == 0x000000), "{w}x{h}: with dark text");
    }
}
