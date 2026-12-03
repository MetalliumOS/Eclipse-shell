use super::*;

fn swipe(s: &mut Shell, from: (i32, i32), to: (i32, i32), t0: u32) -> Option<Action> {
    s.pointer(&pointer(from.0, from.1, Phase::Down, t0), t0);
    let mut act = None;
    for k in 1..=10 {
        let (x, y) = (from.0 + (to.0 - from.0) * k / 10, from.1 + (to.1 - from.1) * k / 10);
        act = s.pointer(&pointer(x, y, Phase::Move, t0 + k as u32 * 10), t0 + k as u32 * 10).or(act);
    }
    s.pointer(&pointer(to.0, to.1, Phase::Up, t0 + 110), t0 + 110).or(act)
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
    assert!(s.rows() >= 2);
}

#[test]
fn a_swipe_left_goes_to_the_app_list_and_back() {
    let mut s = Shell::new(1024, 768);
    swipe(&mut s, (800, 400), (200, 400), 0);
    settle(&mut s, 110);
    assert_eq!(s.page(), 1);
    assert_eq!(s.pan.pixel(), -1024);
    swipe(&mut s, (200, 400), (800, 400), 3000);
    settle(&mut s, 3110);
    assert_eq!(s.page(), 0);
    assert_eq!(s.pan.pixel(), 0);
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
    let mut s = Shell::new(1024, 768);
    let r = s.tile_rect(0, 0);
    let (x, y) = (r.x + 10, r.y + 10);
    s.pointer(&pointer(x, y, Phase::Down, 0), 0);
    assert_eq!(s.pointer(&pointer(x, y, Phase::Up, 60), 60), Some(Action::Launch(0)));
}

#[test]
fn tapping_a_list_row_launches_it() {
    let mut s = Shell::new(1024, 768);
    s.flip(0);
    settle(&mut s, 0);
    assert_eq!(s.page(), 1);
    let (x, y) = (MARGIN + 100, LIST_TOP + ROW_H * 2 + 20);
    s.pointer(&pointer(x, y, Phase::Down, 5000), 5000);
    assert_eq!(s.pointer(&pointer(x, y, Phase::Up, 5050), 5050), Some(Action::Launch(2)));
}

#[test]
fn drawing_fits_the_canvas() {
    let (w, h) = (1024, 768);
    let mut px = alloc::vec![0u32; (w * h) as usize];
    let s = Shell::new(w, h);
    s.draw(&mut Canvas::new(&mut px, w, h, w));
    assert!(px.iter().any(|&p| p == ACCENTS[0]), "the first tile is drawn in its accent");
}
