use super::*;
use eclipse_proto::ev;
use eclipse_server::sim::{Painter, Sim};
use eclipse_server::Input;
use shell_core::accent;
use eclipse_ui::theme::ACCENTS;

const RED: u32 = 0xCC2222;
const GREEN: u32 = 0x22AA44;
const W: i32 = 1024;
const H: i32 = 768;

fn sim() -> Sim {
    let mut s = Sim::new(W, H, alloc::boxed::Box::new(PagePolicy::new(W, H)));
    s.park_pointer(); // (the cursor would be drawn in the middle of the screen, over the pixels the tests look at)
    s
}

fn tile_center(_sim: &mut Sim, i: usize) -> (i32, i32) {
    // the policy is inside the server: ask a fresh shell of the same size (nothing has scrolled)
    Shell::new(W, H).tile_center(i)
}

fn press(sim: &mut Sim, x: i32, y: i32) {
    sim.input(Input::Motion { x, y });
    sim.input(Input::Button { button: 1, down: true });
}

fn release(sim: &mut Sim) {
    sim.input(Input::Button { button: 1, down: false });
}

fn tap(sim: &mut Sim, x: i32, y: i32) {
    press(sim, x, y);
    sim.advance(60);
    release(sim);
    sim.advance(40);
}

fn key(sim: &mut Sim, code: u16) {
    sim.input(Input::Key { code, down: true, repeat: false });
    sim.input(Input::Key { code, down: false, repeat: false });
}

/// The accent colour of the tile in the middle of tile `i`, if the screen shows the home screen there.
fn shows_tile(sim: &mut Sim, i: usize) -> bool {
    sim.render();
    let (x, y) = tile_center(sim, i);
    sim.pixel(x, y) == ACCENTS[accent(i) % ACCENTS.len()]
}

#[test]
fn it_starts_at_home_showing_the_tiles() {
    let mut s = sim();
    assert!(shows_tile(&mut s, 0));
    assert!(shows_tile(&mut s, 1));
}

#[test]
fn a_program_opens_as_a_full_screen_page_with_no_border() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    for (x, y) in [(0, 0), (W - 1, 0), (0, H - 1), (W - 20, H - 20), (W / 2, H / 2)] {
        assert_eq!(s.pixel(x, y), RED, "({x},{y}) belongs to the page");
    }
}

#[test]
fn home_goes_to_the_start_screen_and_the_page_stays_alive() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    key(&mut s, keys::HOME);
    assert!(shows_tile(&mut s, 0), "the start screen is back");
    assert_eq!(s.server.windows().len(), 1, "the page is still there, hidden");
    // its tile says it runs; tapping the tile brings the page back instead of starting another
    let (x, y) = tile_center(&mut s, 1);
    tap(&mut s, x, y);
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), RED, "back on the page");
    assert!(s.server.take_launches().is_empty(), "nothing was started");
}

#[test]
fn a_swipe_up_from_the_bottom_edge_goes_home_and_the_page_never_sees_it() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    let _ = a.pump(&mut s, RED);
    press(&mut s, 500, H - 5);
    s.input(Input::Motion { x: 500, y: H - 40 });
    s.input(Input::Motion { x: 500, y: H - 100 });
    release(&mut s);
    assert!(shows_tile(&mut s, 0), "home");
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::POINTER_BUTTON), "the page got no button: {seen:?}");
}

#[test]
fn a_tap_in_the_middle_of_a_page_reaches_the_page_not_the_shell() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    let _ = a.pump(&mut s, RED);
    tap(&mut s, 400, 300);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::POINTER_BUTTON), "the page got the tap: {seen:?}");
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), RED);
}

#[test]
fn back_asks_the_top_page_to_close_and_home_follows_when_it_has() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    let _ = a.pump(&mut s, RED);
    key(&mut s, keys::ESC);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "close requested: {seen:?}");
    assert_eq!(s.pixel(W / 2, H / 2), RED, "not closed until the page agrees");
    a.conn.destroy(&mut s.client(7), n);
    assert!(shows_tile(&mut s, 0), "home");
}

#[test]
fn the_newest_page_is_on_top_and_closing_it_shows_the_one_below() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    a.window(&mut s, 300, 200, RED, "Welcome");
    let nb = b.window(&mut s, 300, 200, GREEN, "Settings");
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), GREEN, "the newest page is shown");
    b.conn.destroy(&mut s.client(8), nb);
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), RED, "the page below comes back");
}

#[test]
fn a_tile_with_a_program_asks_for_it_to_be_started() {
    let mut s = sim();
    let (x, y) = tile_center(&mut s, 1);
    tap(&mut s, x, y);
    assert_eq!(s.server.take_launches(), alloc::vec![String::from("welcome")]);
    // a tile without one says so
    let (x, y) = tile_center(&mut s, 0);
    tap(&mut s, x, y);
    assert!(s.server.take_launches().is_empty());
}

#[test]
fn keys_at_home_do_not_reach_pages() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    key(&mut s, keys::HOME);
    let _ = a.pump(&mut s, RED);
    key(&mut s, 30);
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::KEY), "a hidden page gets no keys: {seen:?}");
}
