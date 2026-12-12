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
/// Where the page ends and the navigation bar begins.
const USABLE: i32 = H - 54;
const BAR_Y: i32 = H - 27;
const BACK_X: i32 = W / 2 - 216;
const HOME_X: i32 = W / 2;
const RECENTS_X: i32 = W / 2 + 216;

fn sim() -> Sim {
    let mut s = Sim::new(W, H, alloc::boxed::Box::new(PagePolicy::new(W, H)));
    s.park_pointer(); // (the cursor would be drawn in the middle of the screen, over the pixels the tests look at)
    s
}

fn tile_center(_sim: &mut Sim, i: usize) -> (i32, i32) {
    // the policy is inside the server: ask a fresh shell of the same size (nothing has scrolled)
    PagePolicy::new(W, H).shell().tile_center(i)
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
    let top = PagePolicy::new(W, H).page_area().y;
    for (x, y) in [(0, top), (W - 1, top), (0, USABLE - 1), (W - 20, USABLE - 20), (W / 2, H / 2)] {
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
    // every tile has a program: no placeholders
    assert!(shell_core::APPS.iter().all(|a| a.program.is_some()));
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

#[test]
fn the_bar_is_drawn_over_the_page_with_its_three_buttons() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    assert_eq!(s.pixel(10, BAR_Y), nav::BAR_BG, "the bar is black, not the page");
    assert_eq!(s.pixel(HOME_X, BAR_Y), 0xE6E6E6, "the home dot");
    assert_eq!(s.pixel(RECENTS_X, BAR_Y), 0xE6E6E6, "the recents square is there while a page is open");
    assert_eq!(s.pixel(BACK_X, BAR_Y), 0xE6E6E6, "the back triangle");

}

#[test]
fn the_home_button_goes_home_and_the_back_button_closes_the_page() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    let _ = a.pump(&mut s, RED);
    tap(&mut s, BACK_X, BAR_Y);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "back asks the page to close: {seen:?}");
    assert!(!seen.iter().any(|e| e.kind == ev::POINTER_BUTTON), "the page never sees the bar press");
    tap(&mut s, HOME_X, BAR_Y);
    assert!(shows_tile(&mut s, 0), "home");
    assert_eq!(s.server.windows().len(), 1, "the page was only hidden");
}

#[test]
fn recents_lists_the_pages_and_a_card_opens_one() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    a.window(&mut s, 300, 200, RED, "Welcome");
    b.window(&mut s, 300, 200, GREEN, "Terminal");
    s.render();
    tap(&mut s, RECENTS_X, BAR_Y);
    s.render();
    let cards = PagePolicy::new(W, H).recent_cards(2);
    // newest first: the first card is Terminal, the second Welcome
    let first = cards[0].card.center();
    let second = cards[1].card.center();
    assert_ne!(s.pixel(first.0, first.1), GREEN, "recents is not the page");
    tap(&mut s, second.0, second.1);
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), RED, "the second card opened the older page");
    // the recents button toggles the view, Back leaves it
    tap(&mut s, RECENTS_X, BAR_Y);
    tap(&mut s, BACK_X, BAR_Y);
    assert!(shows_tile(&mut s, 0), "back from recents is home");
}

#[test]
fn a_page_drawn_by_a_list_has_a_picture_in_recents() {
    use metallium_draw::{CommandList, Rect as DR};
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    b.window(&mut s, 300, 200, GREEN, "Terminal");
    let tr = &mut s.client(7);
    let n = a.conn.create(tr, 300, 200, None).unwrap();
    a.conn.set_title(tr, n, "Listed").unwrap();
    while a.conn.next_event(tr).is_some() {}
    let (w, h) = a.conn.size(n);
    let mut l = CommandList::new();
    l.fill(DR::new(0, 0, w as i32, h as i32), RED).unwrap();
    a.conn.commit_list(tr, n, &l, false).unwrap();
    s.render();
    // (the list page is the newest: the first card)
    tap(&mut s, RECENTS_X, BAR_Y);
    s.render();
    let cards = PagePolicy::new(W, H).recent_cards(2);
    let (x, y) = cards[0].card.center();
    assert_eq!(s.pixel(x, y) & 0xFF_FFFF, RED, "the card shows the list's picture");
    let (x, y) = cards[1].card.center();
    assert_eq!(s.pixel(x, y) & 0xFF_FFFF, GREEN, "and the card of a page with a buffer still shows its buffer");
}

#[test]
fn a_card_cross_closes_its_page() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    tap(&mut s, RECENTS_X, BAR_Y);
    let cross = PagePolicy::new(W, H).recent_cards(1)[0].close.center();
    tap(&mut s, cross.0, cross.1);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "{seen:?}");
}

fn kbd_area() -> Rect {
    let h = osk::height(W, H);
    Rect::new(0, H - 54 - h, W, h)
}

fn key_center(state: osk::State, k: osk::Key) -> (i32, i32) {
    let (r, _) = osk::layout(kbd_area(), state).into_iter().find(|(_, key)| *key == k).expect("the key exists");
    r.center()
}

#[test]
fn a_page_asking_for_text_input_shows_the_keyboard_and_shrinks() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Terminal");
    s.render();
    let _ = a.pump(&mut s, RED);
    a.conn.want(&mut s.client(7), n, want::TEXT_INPUT).unwrap();
    s.render();
    let k = kbd_area();
    assert_ne!(s.pixel(k.x + 2, k.y + 2), RED, "the keyboard is drawn over the page's old area");
    let top = PagePolicy::new(W, H).page_area().y;
    assert_eq!(s.pixel(10, top + 10), RED, "the page is still above it");
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::CONFIGURE && e.b as i32 == k.y - top), "the page was resized to end above the keyboard: {seen:?}");
}

#[test]
fn keys_of_the_keyboard_reach_the_page_as_key_events_with_their_character() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Terminal");
    let _ = a.pump(&mut s, RED);
    a.conn.want(&mut s.client(7), n, want::TEXT_INPUT).unwrap();
    s.render();
    let _ = a.pump(&mut s, RED);
    let (x, y) = key_center(osk::State::default(), osk::Key::Ch('q'));
    tap(&mut s, x, y);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::KEY && e.b == 1 && e.d == 'q' as u32), "{seen:?}");
    assert!(!seen.iter().any(|e| e.kind == ev::POINTER_BUTTON), "the page never sees the tap");
    // shift is one-shot: the next letter is a capital, then back to lower case
    let (x, y) = key_center(osk::State::default(), osk::Key::Shift);
    tap(&mut s, x, y);
    let up = osk::State { shift: true, ..Default::default() };
    let (x, y) = key_center(up, osk::Key::Ch('A'));
    tap(&mut s, x, y);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::KEY && e.b == 1 && e.d == 'A' as u32 && e.c & 1 != 0), "{seen:?}");
    let (x, y) = key_center(osk::State::default(), osk::Key::Enter);
    tap(&mut s, x, y);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::KEY && e.a == 28 && e.b == 1), "enter: {seen:?}");
}

#[test]
fn back_hides_the_keyboard_first_and_the_triangle_points_down_meanwhile() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Terminal");
    let _ = a.pump(&mut s, RED);
    a.conn.want(&mut s.client(7), n, want::TEXT_INPUT).unwrap();
    s.render();
    // a down triangle is widest at the top: a pixel at the left of the icon's top row is lit, which an arrow pointing left would not have
    assert_eq!(s.pixel(BACK_X - 9, BAR_Y - 5), 0xE6E6E6, "the down triangle");
    let _ = a.pump(&mut s, RED);
    tap(&mut s, BACK_X, BAR_Y);
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "the first Back only hides the keyboard: {seen:?}");
    s.render();
    assert_eq!(s.pixel(BACK_X - 9, BAR_Y - 5), nav::BAR_BG, "the arrow points left again");
    tap(&mut s, BACK_X, BAR_Y);
    assert!(a.pump(&mut s, RED).iter().any(|e| e.kind == ev::CLOSE_REQUEST), "the second Back closes the page");
}

#[test]
fn every_key_of_every_layer_is_on_the_screen_and_none_overlap() {
    for (w, h) in [(540, 1170), (1024, 768), (360, 640), (2340, 1080)] {
        let area = Rect::new(0, 0, w, osk::height(w, h));
        for st in [osk::State::default(), osk::State { shift: true, ..Default::default() }, osk::State { symbols: true, ..Default::default() }] {
            let keys = osk::layout(area, st);
            for (i, (r, k)) in keys.iter().enumerate() {
                assert!(r.x >= 0 && r.right() <= w && r.y >= 0 && r.bottom() <= area.h, "{k:?} at {r:?} is off a {w}x{h} screen ({st:?})");
                for (r2, k2) in &keys[i + 1..] {
                    assert!(!r.overlaps(r2), "{k:?} and {k2:?} overlap ({st:?})");
                }
            }
        }
    }
}

fn settings_in(events: &[eclipse_proto::Event]) -> (Option<u32>, Option<alloc::string::String>) {
    let mut accent = None;
    let mut name = None;
    for e in events.iter().filter(|e| e.kind == ev::SETTING) {
        match e.a {
            eclipse_proto::setting::ACCENT => accent = Some(e.b),
            eclipse_proto::setting::NAME => {
                let (b, n) = eclipse_proto::setting::name_bytes([e.b, e.c, e.d]);
                name = Some(String::from_utf8_lossy(&b[..n]).into_owned());
            }
            _ => {}
        }
    }
    (accent, name)
}

/// The last value announced for a numeric setting.
fn setting_in(events: &[eclipse_proto::Event], key: u32) -> Option<u32> {
    events.iter().filter(|e| e.kind == ev::SETTING && e.a == key).last().map(|e| e.b)
}

#[test]
fn a_client_is_told_the_settings_when_it_arrives_and_whenever_they_change() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let (accent, name) = settings_in(&a.pump(&mut s, RED));
    assert_eq!((accent, name.as_deref()), (Some(0), Some("metallium")), "the defaults, on arrival");
    let mut b = Painter::connect(&mut s, 8);
    let _ = b.pump(&mut s, RED);
    s.host.program_ids.insert(8, String::from("settings")); // (task 8 is the settings program)
    b.conn.set_accent(&mut s.client(8), 3).unwrap();
    b.conn.set_name(&mut s.client(8), "pixel nine").unwrap();
    for p in [&mut a, &mut b] {
        let (accent, name) = settings_in(&p.pump(&mut s, RED));
        assert_eq!((accent, name.as_deref()), (Some(3), Some("pixel nine")), "every client hears of it");
    }
    // a client that arrives later gets the new values
    let mut c = Painter::connect(&mut s, 9);
    let (accent, name) = settings_in(&c.pump(&mut s, RED));
    assert_eq!((accent, name.as_deref()), (Some(3), Some("pixel nine")));
}

#[test]
fn a_setting_that_makes_no_sense_is_refused() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    s.host.program_ids.insert(7, String::from("settings")); // (allowed to ask, so the refusal is about the value)
    let _ = a.pump(&mut s, RED);
    assert!(a.conn.set_accent(&mut s.client(7), 99).is_err());
    assert!(a.conn.set_name(&mut s.client(7), "tab\there").is_err());
    let (accent, _) = settings_in(&a.pump(&mut s, RED));
    assert_eq!(accent, None, "nothing was announced");
}

#[test]
fn the_keyboard_follows_the_accent_colour() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    s.host.program_ids.insert(7, String::from("settings"));
    let n = a.window(&mut s, 300, 200, RED, "Terminal");
    a.conn.want(&mut s.client(7), n, want::TEXT_INPUT).unwrap();
    a.conn.set_accent(&mut s.client(7), 5).unwrap();
    // press the q key and look at it while it is down
    let (x, y) = key_center(osk::State::default(), osk::Key::Ch('q'));
    press(&mut s, x, y);
    s.render();
    assert_eq!(s.pixel(x - 20, y - 20), ACCENTS[5], "a pressed key is in the accent colour");
    release(&mut s);
}

#[test]
fn the_settings_tile_starts_the_page_ability_not_the_background_one() {
    let mut s = sim();
    let (x, y) = tile_center(&mut s, 2);
    tap(&mut s, x, y);
    assert_eq!(s.server.take_launches(), alloc::vec![String::from("settings#1")]);
}

#[test]
fn a_page_is_told_when_the_keyboard_goes_away_by_back_by_home_or_by_another_page() {
    for how in 0..3 {
        let mut s = sim();
        let mut a = Painter::connect(&mut s, 7);
        let n = a.window(&mut s, 300, 200, RED, "Settings");
        let mut b = Painter::connect(&mut s, 8);
        a.conn.want(&mut s.client(7), n, want::TEXT_INPUT).unwrap();
        s.render();
        let _ = a.pump(&mut s, RED);
        match how {
            0 => tap(&mut s, BACK_X, BAR_Y),
            1 => tap(&mut s, HOME_X, BAR_Y),
            _ => {
                b.window(&mut s, 300, 200, GREEN, "Terminal");
            }
        }
        let seen = a.pump(&mut s, RED);
        assert!(seen.iter().any(|e| e.kind == ev::TEXT_INPUT_END), "case {how}: {seen:?}");
    }
}

#[test]
fn a_card_dragged_up_is_dismissed_and_a_short_drag_is_not() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.render();
    tap(&mut s, RECENTS_X, BAR_Y);
    s.render();
    let first = PagePolicy::new(W, H).recent_cards(1)[0].card.center();
    let _ = a.pump(&mut s, RED);
    // a short drag springs back: nothing is closed and the page was not opened
    press(&mut s, first.0, first.1);
    s.input(Input::Motion { x: first.0, y: first.1 - 30 });
    release(&mut s);
    s.advance(40);
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "a short drag closes nothing: {seen:?}");
    // a long drag up asks the page to close
    press(&mut s, first.0, first.1);
    for dy in [20, 50, 90, 130] {
        s.input(Input::Motion { x: first.0, y: first.1 - dy });
    }
    release(&mut s);
    s.advance(40);
    let seen = a.pump(&mut s, RED);
    assert!(seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "a flicked card is asked to close: {seen:?}");
}

#[test]
fn a_page_slides_up_and_fades_in_and_fades_out_when_it_goes_home() {
    let mut s = sim();
    s.server.set_animations(true);
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    let centre = (W / 2, H / 2);
    // the first frame: the page is still see-through, so the start screen (not RED) shows
    s.render();
    assert_ne!(s.pixel(centre.0, centre.1), RED, "a page starts transparent");
    // part way: blended, neither the start screen nor all RED
    s.advance(110);
    s.render();
    let mid = s.pixel(centre.0, centre.1);
    assert_ne!(mid, RED, "half way it is not yet opaque");
    assert!(mid >> 16 & 255 > 0, "but some of it shows: {mid:#x}");
    // at the end: exactly the page
    s.advance(300);
    s.render();
    assert_eq!(s.pixel(centre.0, centre.1), RED, "it ends opaque, in its place");
    // home: the page fades out and is then hidden
    tap(&mut s, HOME_X, BAR_Y);
    s.advance(60);
    s.render();
    assert_ne!(s.pixel(centre.0, centre.1), RED, "it is already fading");
    s.advance(300);
    s.render();
    assert!(shows_tile(&mut s, 0), "after the fade the start screen is all there is");
    assert_eq!(s.server.windows().len(), 1, "the page was only hidden");
}

#[test]
fn only_the_settings_program_may_change_the_accent_or_the_name() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    let _ = a.pump(&mut s, RED);
    let _ = b.pump(&mut s, RED);
    s.host.program_ids.insert(8, String::from("settings"));
    // any other program is refused, and nobody hears of a change
    assert!(a.conn.set_accent(&mut s.client(7), 3).is_err(), "a program that is not Settings cannot recolour the system");
    assert!(a.conn.set_name(&mut s.client(7), "hijacked").is_err(), "nor rename it");
    let (accent, name) = settings_in(&b.pump(&mut s, RED));
    assert_eq!((accent, name), (None, None), "nothing was announced");
    // Settings itself may
    b.conn.set_accent(&mut s.client(8), 4).unwrap();
    b.conn.set_name(&mut s.client(8), "mine").unwrap();
    let (accent, name) = settings_in(&a.pump(&mut s, RED));
    assert_eq!((accent, name.as_deref()), (Some(4), Some("mine")), "the others hear it");
}

/// Open the action center (a tap on the status bar) and tap quick action `a`.
fn quick(sim: &mut Sim, a: Action) {
    let p = PagePolicy::new(W, H);
    let (bx, by) = p.center().bar_center();
    tap(sim, bx, by);
    let i = shell_core::center::QUICK.iter().position(|q| q.1 == a).unwrap();
    let (x, y) = p.center().tile_center(i);
    tap(sim, x, y);
}

#[test]
fn the_session_actions_are_in_the_action_center_and_the_risky_ones_need_two_taps() {
    let mut s = sim();
    s.host.sessions_to_end = true;
    quick(&mut s, Action::SwitchUser);
    assert_eq!((s.host.switches, s.host.logouts), (1, 0), "switch user is one tap");
    quick(&mut s, Action::Logout);
    assert_eq!(s.host.logouts, 0, "the first tap on log out only arms it");
    let i = shell_core::center::QUICK.iter().position(|q| q.1 == Action::Logout).unwrap();
    let (x, y) = PagePolicy::new(W, H).center().tile_center(i);
    tap(&mut s, x, y);
    assert_eq!(s.host.logouts, 1, "the second does it");
    quick(&mut s, Action::Shutdown);
    assert!(s.host.power_calls.is_empty());
    let i = shell_core::center::QUICK.iter().position(|q| q.1 == Action::Shutdown).unwrap();
    let (x, y) = PagePolicy::new(W, H).center().tile_center(i);
    tap(&mut s, x, y);
    assert_eq!(s.host.power_calls, alloc::vec![0], "shut down is switch-off");
}

#[test]
fn the_action_center_opens_over_a_page_which_never_sees_the_taps_and_back_closes_it() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    let _ = a.pump(&mut s, RED);
    let p = PagePolicy::new(W, H);
    let (bx, by) = p.center().bar_center();
    tap(&mut s, bx, by);
    s.render();
    let panel = p.center().panel();
    assert_ne!(s.pixel(W / 2, panel.bottom() - 4), RED, "the panel covers the page");
    // a tap inside the panel (not on a tile) and Back: neither reaches the page
    tap(&mut s, W - 10, panel.bottom() - 10);
    key(&mut s, keys::ESC);
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::POINTER_BUTTON || e.kind == ev::CLOSE_REQUEST), "{seen:?}");
    s.render();
    assert_eq!(s.pixel(W / 2, panel.bottom() - 4), RED, "Back put it away, the page is whole again");
    // the settings quick action opens Settings
    quick(&mut s, Action::OpenSettings);
    assert_eq!(s.server.take_launches(), alloc::vec![String::from("settings#1")]);
}

#[test]
fn the_action_center_comes_down_over_the_start_screen_and_goes_away_again() {
    // (the start screen's redraw only repaints what its own drawing changed: the panel is drawn over it and has to be damaged by itself)
    let mut s = sim();
    s.render();
    let p = PagePolicy::new(W, H);
    let panel = p.center().panel();
    let shot = |s: &mut Sim| -> alloc::vec::Vec<u32> { (0..panel.h).step_by(3).flat_map(|y| (0..panel.w).step_by(7).map(move |x| (x, y))).map(|(x, y)| s.pixel(x, y)).collect() };
    let before = shot(&mut s);
    let (bx, by) = p.center().bar_center();
    tap(&mut s, bx, by);
    s.render();
    assert_ne!(shot(&mut s), before, "the panel is drawn over the start screen");
    tap(&mut s, W / 2, panel.bottom() + 40); // (a tap below the panel puts it away; Esc would also leave the keyboard focus mark on a tile)
    s.render();
    assert_eq!(shot(&mut s), before, "and a tap below it takes it away again");
}

#[test]
fn pages_start_below_the_status_bar() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Welcome");
    let _ = a.pump(&mut s, RED);
    let area = PagePolicy::new(W, H).page_area();
    assert!(area.y > 0 && area.bottom() == USABLE);
    let (_, _, _, r, _) = s.server.windows().into_iter().find(|w| w.2 == n).unwrap();
    assert_eq!((r.y, r.h), (area.y, area.h));
    s.render();
    assert_ne!(s.pixel(W / 2, area.y / 2), RED, "the bar is drawn over the top");
    assert_eq!(s.pixel(W / 2, area.y + 4), RED);
}

#[test]
fn a_client_learns_every_setting_on_arrival_and_numbers_are_checked() {
    use eclipse_proto::setting as k;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let first = a.pump(&mut s, RED);
    for key in k::KEYS {
        assert!(first.iter().any(|e| e.kind == ev::SETTING && e.a == key), "key {key} on arrival");
    }
    assert_eq!(setting_in(&first, k::CLOCK_24H), Some(1));
    assert_eq!(setting_in(&first, k::TIME_ZONE), Some(k::ZONE_BIAS));
    s.host.program_ids.insert(7, String::from("settings"));
    a.conn.set_setting(&mut s.client(7), k::THEME, k::LIGHT).unwrap();
    a.conn.set_setting(&mut s.client(7), k::TIME_ZONE, k::zone_value(60)).unwrap();
    assert!(a.conn.set_setting(&mut s.client(7), k::THEME, 2).is_err(), "no third theme");
    assert!(a.conn.set_setting(&mut s.client(7), k::SCREEN_TIMEOUT, k::TIMEOUT_MAX + 1).is_err());
    assert!(a.conn.set_setting(&mut s.client(7), 99, 0).is_err(), "unknown key");
    let seen = a.pump(&mut s, RED);
    assert_eq!(setting_in(&seen, k::THEME), Some(k::LIGHT));
    assert_eq!(setting_in(&seen, k::TIME_ZONE), Some(k::ZONE_BIAS + 60));
    assert_eq!(seen.iter().filter(|e| e.kind == ev::SETTING).count(), 2, "only the two that worked: {seen:?}");
    // and a program that is not Settings may not
    let mut b = Painter::connect(&mut s, 8);
    let _ = b.pump(&mut s, RED);
    assert!(b.conn.set_setting(&mut s.client(8), k::THEME, k::DARK).is_err());
}

#[test]
fn the_bar_follows_the_theme() {
    use eclipse_proto::setting as k;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.host.program_ids.insert(7, String::from("settings"));
    s.render();
    assert_eq!((s.pixel(10, BAR_Y), s.pixel(HOME_X, BAR_Y)), (nav::BAR_BG, 0xE6E6E6), "dark: a black bar with light icons");
    a.conn.set_setting(&mut s.client(7), k::THEME, k::LIGHT).unwrap();
    let _ = a.pump(&mut s, RED);
    s.render();
    assert_eq!((s.pixel(10, BAR_Y), s.pixel(HOME_X, BAR_Y)), (0xFFFFFF, 0x000000), "light: a white bar with black icons");
    a.conn.set_setting(&mut s.client(7), k::THEME, k::DARK).unwrap();
    let _ = a.pump(&mut s, RED);
    s.render();
    assert_eq!((s.pixel(10, BAR_Y), s.pixel(HOME_X, BAR_Y)), (nav::BAR_BG, 0xE6E6E6), "and dark again");
}

#[test]
fn the_screen_goes_dark_after_the_timeout_and_the_waking_tap_is_not_a_tap() {
    use eclipse_proto::setting as k;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    a.window(&mut s, 300, 200, RED, "Welcome");
    s.host.program_ids.insert(7, String::from("settings"));
    let _ = a.pump(&mut s, RED);
    s.render();
    let centre = (W / 2, H / 3);
    assert_eq!(s.pixel(centre.0, centre.1), RED);
    a.conn.set_setting(&mut s.client(7), k::SCREEN_TIMEOUT, 30).unwrap();
    s.advance(29_000);
    s.render();
    assert!(!s.server.blanked(), "not yet");
    s.advance(1_500);
    assert!(s.server.blanked());
    s.render();
    assert_eq!(s.pixel(centre.0, centre.1), 0, "dark");
    assert!(s.render().is_empty(), "and nothing more is drawn while dark");
    // the waking tap reaches no program
    let _ = a.pump(&mut s, RED);
    tap(&mut s, centre.0, centre.1);
    assert!(!s.server.blanked());
    let seen = a.pump(&mut s, RED);
    assert!(!seen.iter().any(|e| e.kind == ev::POINTER_BUTTON), "the waking tap was swallowed: {seen:?}");
    s.render();
    assert_eq!(s.pixel(centre.0, centre.1), RED, "the page is back");
    // the next one does
    tap(&mut s, centre.0, centre.1);
    let seen = a.pump(&mut s, RED);
    assert_eq!(seen.iter().filter(|e| e.kind == ev::POINTER_BUTTON).count(), 2, "down and up: {seen:?}");
    // input keeps it lit; 0 means never
    a.conn.set_setting(&mut s.client(7), k::SCREEN_TIMEOUT, 0).unwrap();
    s.advance(3_600_000);
    assert!(!s.server.blanked());
}

#[test]
fn reduce_motion_turns_page_transitions_off() {
    use eclipse_proto::setting as k;
    let mut s = sim();
    s.server.set_animations(true);
    let mut a = Painter::connect(&mut s, 7);
    s.host.program_ids.insert(7, String::from("settings"));
    let _ = a.pump(&mut s, RED);
    a.conn.set_setting(&mut s.client(7), k::REDUCE_MOTION, 1).unwrap();
    a.window(&mut s, 300, 200, RED, "Welcome");
    let _ = a.pump(&mut s, RED);
    s.render();
    assert_eq!(s.pixel(W / 2, H / 2), RED, "the page is there at once, with no fade");
}

#[test]
fn the_toolkit_follows_the_same_setting_keys_as_the_protocol() {
    use eclipse_ui::theme::keys as ui;
    use eclipse_proto::setting as p;
    assert_eq!((ui::ACCENT, ui::THEME, ui::TEXT_SIZE, ui::HIGH_CONTRAST), (p::ACCENT, p::THEME, p::TEXT_SIZE, p::HIGH_CONTRAST));
}

#[test]
fn a_larger_text_size_makes_the_status_bar_taller_and_pages_move_down() {
    use eclipse_proto::setting as k;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let n = a.window(&mut s, 300, 200, RED, "Welcome");
    s.host.program_ids.insert(7, String::from("settings"));
    let _ = a.pump(&mut s, RED);
    let top = |s: &Sim| s.server.windows().into_iter().find(|w| w.2 == n).unwrap().3.y;
    let before = top(&s);
    a.conn.set_setting(&mut s.client(7), k::TEXT_SIZE, 2).unwrap();
    let _ = a.pump(&mut s, RED);
    assert!(top(&s) > before, "the page starts lower: {} -> {}", before, top(&s));
    s.render();
    assert_ne!(s.pixel(W / 2, top(&s) - 2), RED, "the bar covers what is above it");
    assert_eq!(s.pixel(W / 2, top(&s) + 4), RED);
}

#[test]
fn recents_scrolls_sideways_closes_all_and_a_tap_beside_the_cards_goes_home() {
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    let mut d = Painter::connect(&mut s, 9);
    a.window(&mut s, 300, 200, RED, "Welcome");
    b.window(&mut s, 300, 200, GREEN, "Terminal");
    d.window(&mut s, 300, 200, RED, "Files");
    s.render();
    tap(&mut s, RECENTS_X, BAR_Y);
    let p = PagePolicy::new(W, H);
    let strip = p.strip();
    let cards = p.recent_cards(3);
    let mid = W / 2;
    assert!(cards[0].card.x < mid && cards[0].card.right() > mid, "the newest page is in the middle");
    for k in &cards {
        assert!(k.label.bottom() <= k.card.y && k.close.bottom() <= k.card.y, "the name and the cross are above the picture");
        assert!(k.label.y >= strip.area.y && k.card.bottom() <= strip.close_all.y, "the card fits between the bar and CLOSE ALL");
    }
    // a swipe to the left brings the next card to the middle (it snaps)
    let c0 = cards[0].card.center();
    press(&mut s, c0.0, c0.1);
    for dx in [20, 60, 120, strip.w / 2 + 40] {
        s.input(Input::Motion { x: c0.0 - dx, y: c0.1 + 4 });
    }
    release(&mut s);
    s.advance(40);
    assert_eq!(strip.snap(strip.w / 2 + 40, 3), strip.w + strip.gap);
    let moved = strip.cards(3, strip.w + strip.gap);
    assert!(moved[1].card.x < mid && moved[1].card.right() > mid);
    // ... and a tap there opens that page (Welcome's neighbour: the second newest)
    let c1 = moved[1].card.center();
    tap(&mut s, c1.0, c1.1);
    s.render();
    assert_eq!(s.pixel(W / 2 + 60, H / 2 + 60), GREEN, "the card in the middle opened Terminal");
    // a tap beside the cards goes home
    tap(&mut s, RECENTS_X, BAR_Y);
    tap(&mut s, 8, strip.top + 8);
    assert!(shows_tile(&mut s, 0), "home");
    // CLOSE ALL asks every page to close
    tap(&mut s, RECENTS_X, BAR_Y);
    let ca = strip.close_all.center();
    tap(&mut s, ca.0, ca.1);
    for w in [&mut a, &mut b, &mut d] {
        let seen = w.pump(&mut s, RED);
        assert!(seen.iter().any(|e| e.kind == ev::CLOSE_REQUEST), "{seen:?}");
    }
}

#[test]
fn recents_cards_fit_every_screen_at_every_text_size() {
    for (w, h) in [(540, 1170), (360, 640), (1024, 768), (1920, 1080)] {
        for label_h in [44, 60, 80] {
            let area = Rect::new(0, 30, w, h - 30 - 54);
            let st = nav::Strip::new(area, label_h);
            let k = &st.cards(1, 0)[0];
            assert!(k.label.y >= area.y && st.close_all.bottom() <= area.bottom(), "{w}x{h} {label_h}: inside the area");
            assert!(k.card.bottom() <= st.close_all.y, "{w}x{h} {label_h}: above CLOSE ALL");
            assert!(k.card.x >= 0 && k.card.right() <= w, "{w}x{h}: the middle card is on the screen");
            let ratio = (k.card.w * 100 / k.card.h, area.w * 100 / area.h);
            assert!((ratio.0 - ratio.1).abs() <= 3, "{w}x{h}: the card has the page's shape {ratio:?}");
            assert_eq!(st.snap(-50, 4), 0);
            assert_eq!(st.snap(99_999, 4), st.max_scroll(4));
        }
    }
}

/// Two compositors given the same inputs: one repaints only what it damages, the other repaints everything at every step. The screens must always be equal (the
/// damage of the home screen and the recents view comes from comparing command lists, and a rectangle left out would show here as a stale pixel).
struct Twin {
    inc: Sim,
    full: Sim,
    a: [Painter; 2],
    painted_inc: i64,
    painted_full: i64,
    steps: i64,
}

impl Twin {
    fn new() -> Twin {
        let (mut inc, mut full) = (sim(), sim());
        let a = [Painter::connect(&mut inc, 7), Painter::connect(&mut full, 7)];
        Twin { inc, full, a, painted_inc: 0, painted_full: 0, steps: 0 }
    }

    fn check(&mut self, what: &str) {
        let area = |rs: &[Rect]| rs.iter().map(|r| r.w as i64 * r.h as i64).sum::<i64>();
        self.painted_inc += area(self.inc.render());
        self.full.server.damage_all();
        self.painted_full += area(self.full.render());
        self.steps += 1;
        if let Some(i) = (0..self.inc.fb.len()).find(|&i| self.inc.fb[i] != self.full.fb[i]) {
            let (x, y) = (i as i32 % W, i as i32 / W);
            panic!("{what}: the incremental screen differs from the full repaint at ({x},{y}): {:x} against {:x}", self.inc.fb[i], self.full.fb[i]);
        }
    }

    fn both(&mut self, f: impl Fn(&mut Sim)) {
        f(&mut self.inc);
        f(&mut self.full);
    }

    fn window(&mut self, title: &str, color: u32) {
        let [pa, pb] = &mut self.a;
        pa.window(&mut self.inc, 300, 200, color, title);
        pb.window(&mut self.full, 300, 200, color, title);
    }
}

#[test]
fn repainting_only_the_damage_gives_the_same_screen_as_repainting_everything() {
    let mut t = Twin::new();
    t.check("the first frame");
    // a swipe left to the program list and back, frame by frame
    for (from, to) in [(900, 100), (100, 900)] {
        t.both(|s| s.input(Input::Motion { x: from, y: 300 }));
        t.both(|s| s.input(Input::Button { button: 1, down: true }));
        for k in 1..=8 {
            let x = from + (to - from) * k / 8;
            t.both(|s| {
                s.input(Input::Motion { x, y: 300 });
                s.advance(16);
            });
            t.check("dragging the pan");
        }
        t.both(release);
        for _ in 0..40 {
            t.both(|s| s.advance(16));
            t.check("the pan settling");
        }
    }
    // pages appear: the tiles of running programs get their marker when home shows again
    t.window("Welcome", RED);
    t.check("a page");
    t.window("Terminal", GREEN);
    t.check("another page");
    t.both(|s| tap(s, HOME_X, BAR_Y));
    t.check("home with running programs");
    for _ in 0..30 {
        t.both(|s| s.advance(16));
        t.check("home settling");
    }
    // the recents view: opened, scrolled, a card lifted, closed
    t.both(|s| tap(s, RECENTS_X, BAR_Y));
    t.check("recents");
    let cards = PagePolicy::new(W, H).recent_cards(2);
    let c0 = cards[0].card.center();
    t.both(|s| s.input(Input::Motion { x: c0.0, y: c0.1 }));
    t.both(|s| s.input(Input::Button { button: 1, down: true }));
    for dy in [-20, -60, -120] {
        t.both(|s| {
            s.input(Input::Motion { x: c0.0, y: c0.1 + dy });
            s.advance(16);
        });
        t.check("lifting a card");
    }
    t.both(release);
    for _ in 0..20 {
        t.both(|s| s.advance(16));
        t.check("the card settling");
    }
    t.both(|s| tap(s, BACK_X, BAR_Y));
    t.check("back from recents");
    assert!(t.steps > 100);
    // the point of it: over the whole run less was painted than the full repaints painted
    // (about a quarter on this run: the pans move everything, a running marker or a lifted card moves little; half would mean the diff has stopped helping)
    assert!(t.painted_inc * 2 < t.painted_full, "{} against {}", t.painted_inc, t.painted_full);
}

/// A page drawn by a command list, fading in and sliding up (the transition draws the list into a small canvas and blends it): the incremental screen is the full repaint's at every
/// frame, the page is blended part of the way and complete at the end.
#[test]
fn a_page_drawn_by_a_list_fades_in_and_is_the_same_incremental_or_not() {
    use metallium_draw::{CommandList, FaceId, Rect as DR};
    let mut t = Twin::new();
    t.both(|s| s.server.set_animations(true));
    t.check("before the page");
    let Twin { inc, full, a: [pa, pb], .. } = &mut t;
    for (sim, p) in [(inc, pa), (full, pb)] {
        let tr = &mut sim.client(7);
        let n = p.conn.create(tr, 300, 200, None).unwrap();
        p.conn.set_title(tr, n, "Listed").unwrap();
        while p.conn.next_event(tr).is_some() {}
        let (w, h) = p.conn.size(n);
        let (w, h) = (w as i32, h as i32);
        let mut l = CommandList::new();
        l.fill(DR::new(0, 0, w, h), RED).unwrap();
        l.fill(DR::new(40, 40, 200, 100), GREEN).unwrap();
        l.label(60, 60, FaceId::Title, 0xFFFFFF, 255, "A page from a list").unwrap();
        p.conn.commit_list(tr, n, &l, false).unwrap();
    }
    let mut blended = false;
    for _ in 0..30 {
        t.both(|s| s.advance(16));
        t.check("fading in");
        let c = t.inc.pixel(W / 2, H / 2 - 150);
        blended |= c != RED && c != 0 && (c >> 16 & 255) > 0;
    }
    assert!(blended, "some frame showed the page part way (neither the background nor the page)");
    let centre = t.inc.pixel(100, 300);
    assert_eq!(centre, RED, "the page is complete when the transition ends");
}

#[test]
fn only_the_settings_program_may_switch_off_or_restart_the_machine() {
    use eclipse_proto as p;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    let _ = (a.pump(&mut s, RED), b.pump(&mut s, RED));
    s.host.program_ids.insert(8, String::from("settings"));
    assert_eq!(a.conn.power(&mut s.client(7), 0), Err(p::E_PERM), "another program");
    assert_eq!(a.conn.power(&mut s.client(7), 1), Err(p::E_PERM));
    assert!(s.host.power_calls.is_empty(), "nothing was switched");
    assert_eq!(b.conn.power(&mut s.client(8), 7), Err(p::E_INVAL), "no such operation");
    b.conn.power(&mut s.client(8), p::power::RESTART).unwrap();
    b.conn.power(&mut s.client(8), p::power::OFF).unwrap();
    assert_eq!(s.host.power_calls, [1, 0]);
}

#[test]
fn only_the_settings_program_sets_the_time_and_only_a_sane_one() {
    use eclipse_proto as p;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    let _ = (a.pump(&mut s, RED), b.pump(&mut s, RED));
    s.host.program_ids.insert(8, String::from("settings"));
    assert_eq!(a.conn.set_time(&mut s.client(7), 1_800_000_000_000), Err(p::E_PERM));
    assert_eq!(b.conn.set_time(&mut s.client(8), 5), Err(p::E_INVAL), "1970");
    assert_eq!(b.conn.set_time(&mut s.client(8), 4_200_000_000_000), Err(p::E_INVAL), "2103");
    assert!(s.host.time_calls.is_empty());
    s.host.standard_user = true;
    assert_eq!(b.conn.set_time(&mut s.client(8), 1_800_000_000_000), Err(p::E_PERM), "a standard user's Settings");
    s.host.standard_user = false;
    b.conn.set_time(&mut s.client(8), 1_800_000_000_000).unwrap();
    assert_eq!(s.host.time_calls, [1_800_000_000_000]);
}

#[test]
fn only_the_settings_program_changes_a_passphrase_and_only_with_the_current_one() {
    use eclipse_proto as p;
    let mut s = sim();
    let mut a = Painter::connect(&mut s, 7);
    let mut b = Painter::connect(&mut s, 8);
    let _ = (a.pump(&mut s, RED), b.pump(&mut s, RED));
    s.host.program_ids.insert(8, String::from("settings"));
    s.host.passphrase = b"current one".to_vec();
    assert_eq!(a.conn.change_passphrase(&mut s.client(7), "current one", "new one"), Err(p::E_PERM), "another program");
    assert!(s.host.passphrase_calls.is_empty(), "the session service was not asked");
    assert_eq!(b.conn.change_passphrase(&mut s.client(8), "wrong", "new one"), Err(p::E_AUTH), "a wrong current passphrase");
    assert_eq!(s.host.passphrase, b"current one", "and nothing changed");
    assert_eq!(b.conn.change_passphrase(&mut s.client(8), "", "new one"), Err(p::E_INVAL));
    assert_eq!(b.conn.change_passphrase(&mut s.client(8), "current one", &"x".repeat(p::PASSPHRASE_MAX + 1)), Err(p::E_INVAL));
    b.conn.change_passphrase(&mut s.client(8), "current one", "new one").unwrap();
    assert_eq!(s.host.passphrase, b"new one");
    assert_eq!(s.host.passphrase_calls.last().unwrap(), &(b"current one".to_vec(), b"new one".to_vec()), "the two come through as they were sent");
    // the scratch area that carried them is clear again
    let mut client = s.client(8);
    let page = eclipse_client::Transport::shm(&mut client, b.conn.session_object()).unwrap();
    assert!(page[p::session::W_SCRATCH..p::session::W_SCRATCH + 64].iter().all(|&w| w == 0), "the client cleared the scratch area");
}
