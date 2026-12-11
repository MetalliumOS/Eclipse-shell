//! The compositor end to end, with real protocol clients in the simulator (`PLAN.md` P3): a client connects, opens a window,
//! draws, is resized, closes; a dead client is cleaned up; input goes where it should; the limits hold.
use eclipse_client::Connection;
use eclipse_proto::{self as p, ev, keymap::mods, op, state, want};
use eclipse_server::sim::{describe, Painter, Sim};
use eclipse_server::{Input, Limits, Look, Rect};

const RED: u32 = 0xCC2222;
const GREEN: u32 = 0x22AA44;
const BLUE: u32 = 0x2255CC;

fn look() -> Look {
    Look::default()
}

/// The outer rectangle of the window `num` of `program`.
fn outer(sim: &Sim, program: u32, num: u8) -> Rect {
    sim.server.windows().into_iter().find(|w| w.1 == program && w.2 == num).map(|w| w.3).unwrap_or_else(|| panic!("no window {program}/{num}: {}", describe(sim)))
}

#[test]
fn a_client_opens_draws_and_closes_a_window() {
    let mut sim = Sim::floating(800, 600);
    sim.render();
    assert_eq!(sim.pixel(10, 10), look().background);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 300, 200, RED, "red");
    sim.render();
    let o = outer(&sim, 7, n);
    // centred, border of 2 around 300 x 200
    assert_eq!((o.w, o.h), (304, 204));
    assert_eq!((o.x, o.y), ((800 - 304) / 2, (600 - 204) / 2));
    let (cx, cy) = (o.x + 150, o.y + 100);
    assert_eq!(sim.pixel(cx, cy), RED, "the client's pixels are on screen");
    assert_eq!(sim.pixel(o.x, o.y + 50), look().active_border, "the focused window has the active border");
    assert_eq!(sim.pixel(o.x - 1, o.y + 50), look().background);
    // draw again, only a part
    {
        let t = &mut sim.client(7);
        let px = a.conn.back_buffer(t, n).unwrap();
        px.fill(RED);
        px[..300].fill(GREEN); // the first row
        a.conn.commit(t, n, Some((0, 0, 300, 1)), false).unwrap();
    }
    let presented = sim.render().to_vec();
    assert_eq!(sim.pixel(o.x + 2 + 10, o.y + 2), GREEN);
    assert!(presented.iter().all(|r| r.h <= 19 + 1 || r.y == o.y + 2), "only the damaged row (and maybe the pointer) was redrawn: {presented:?}");
    // close it
    a.conn.destroy(&mut sim.client(7), n);
    sim.render();
    assert_eq!(sim.pixel(cx, cy), look().background, "gone from the screen");
    assert_eq!(sim.server.pages_used(), 0, "its buffers are freed, and the pool with them");
    assert_eq!(sim.host.live_objects(), 1, "only the session page is left");
    a.conn.bye(&mut sim.client(7));
    assert_eq!(sim.host.live_objects(), 0);
    assert_eq!(sim.server.session_count(), 0);
}

#[test]
fn a_resize_keeps_the_old_frame_until_the_new_one_is_committed() {
    let mut sim = Sim::floating(800, 600);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 200, 100, RED, "w");
    sim.park_pointer();
    sim.render();
    let id = sim.server.windows()[0].0;
    // the window manager makes it fullscreen: a CONFIGURE for 800 x 600
    sim.server.with_policy(&mut sim.host, |pol, c| pol.wants(c, id, want::FULLSCREEN));
    // the client has not answered yet: the old 200 x 100 frame is drawn at the new place, the rest of the client area background
    sim.render();
    assert_eq!(sim.pixel(100, 50), RED, "the old frame, top left");
    assert_eq!(sim.pixel(400, 300), look().background, "not covered by the old frame yet");
    let seen = a.pump(&mut sim, BLUE);
    let conf = seen.iter().find(|e| e.kind == ev::CONFIGURE).expect("a configure");
    assert_eq!((conf.a, conf.b, conf.c), (800, 600, state::FULLSCREEN));
    assert_eq!(a.conn.size(n), (800, 600));
    sim.render();
    assert_eq!(sim.pixel(400, 300), BLUE);
    assert_eq!(sim.pixel(0, 0), BLUE, "fullscreen: no border");
    // one pool holds both the old and the new buffers (the old ones were freed at the commit)
    assert_eq!(sim.server.pages_used(), 1024, "one pool of the smallest size");
    assert_eq!(sim.host.slots_of(7), 2, "the client holds its session page and the one pool");
    // and back
    sim.server.with_policy(&mut sim.host, |pol, c| pol.wants(c, id, want::NOT_FULLSCREEN));
    a.pump(&mut sim, GREEN);
    sim.render();
    assert_eq!(a.conn.size(n), (200, 100));
    assert_eq!(sim.pixel(400, 300), GREEN);
    assert_eq!(sim.pixel(0, 0), look().background);
}

#[test]
fn a_program_that_dies_is_cleaned_up() {
    let mut sim = Sim::floating(800, 600);
    let mut a = Painter::connect(&mut sim, 7);
    let mut b = Painter::connect(&mut sim, 8);
    a.window(&mut sim, 200, 100, RED, "a");
    let nb = b.window(&mut sim, 200, 100, GREEN, "b");
    sim.render();
    let ob = outer(&sim, 8, nb);
    assert_eq!(sim.server.session_count(), 2);
    sim.kill(8);
    sim.tick();
    sim.render();
    assert_eq!(sim.server.session_count(), 1);
    assert_eq!(sim.server.windows().len(), 1, "{}", describe(&sim));
    assert_eq!(sim.pixel(ob.x + ob.w - 5, ob.y + ob.h - 5), look().background, "its window is gone from the screen");
    assert_eq!(sim.server.pages_used(), 1024, "its pool is freed (the other program's is left)");
    // the focus went back to the other window
    assert_eq!(sim.server.focused(), Some(sim.server.windows()[0].0));
}

#[test]
fn threads_of_a_program_share_a_session() {
    let mut sim = Sim::floating(800, 600);
    sim.set_program(21, 20);
    sim.set_program(22, 20);
    let mut a = Painter::connect(&mut sim, 21);
    let b = Connection::connect(&mut sim.client(22)).unwrap();
    assert_eq!(sim.server.session_count(), 1);
    a.window(&mut sim, 100, 100, RED, "t");
    // the program lives while one of its threads does
    sim.kill(21);
    sim.tick();
    assert_eq!(sim.server.session_count(), 1);
    sim.kill(22);
    sim.tick();
    assert_eq!(sim.server.session_count(), 0);
    let _ = b;
}

#[test]
fn keys_go_to_the_focused_window_and_clicks_move_the_focus() {
    let mut sim = Sim::floating(800, 600);
    let mut a = Painter::connect(&mut sim, 7);
    let mut b = Painter::connect(&mut sim, 8);
    let na = a.window(&mut sim, 200, 100, RED, "a");
    a.pump(&mut sim, RED);
    let nb = b.window(&mut sim, 200, 100, GREEN, "b"); // cascades 24 px down and right, and has the focus
    b.pump(&mut sim, GREEN);
    a.pump(&mut sim, RED);
    sim.input(Input::Key { code: 30, down: true, repeat: false }); // a
    sim.input(Input::Key { code: 30, down: false, repeat: false });
    let kb: Vec<_> = b.pump(&mut sim, GREEN).into_iter().filter(|e| e.kind == ev::KEY).collect();
    assert_eq!(kb.len(), 2);
    assert_eq!((kb[0].a, kb[0].b, kb[0].d), (30, 1, 'a' as u32));
    assert!(a.pump(&mut sim, RED).iter().all(|e| e.kind != ev::KEY), "the other window hears nothing");
    // shift makes capitals; ctrl makes no character
    sim.input(Input::Key { code: 42, down: true, repeat: false });
    sim.input(Input::Key { code: 30, down: true, repeat: false });
    sim.input(Input::Key { code: 42, down: false, repeat: false });
    sim.input(Input::Key { code: 29, down: true, repeat: false });
    sim.input(Input::Key { code: 46, down: true, repeat: false });
    sim.input(Input::Key { code: 29, down: false, repeat: false });
    let keys: Vec<_> = b.pump(&mut sim, GREEN).into_iter().filter(|e| e.kind == ev::KEY && e.b == 1).map(|e| (e.a, e.c & 3, e.d)).collect();
    assert!(keys.contains(&(30, mods::SHIFT, 'A' as u32)), "{keys:?}");
    assert!(keys.contains(&(46, mods::CTRL, 0)), "{keys:?}");
    // click on the part of a that b does not cover: a gets the focus, then the click (client coordinates)
    let oa = outer(&sim, 7, na);
    sim.input(Input::Motion { x: oa.x + 12, y: oa.y + 12 });
    sim.input(Input::Button { button: 1, down: true });
    sim.input(Input::Button { button: 1, down: false });
    let ea = a.pump(&mut sim, RED);
    assert!(ea.iter().any(|e| e.kind == ev::FOCUS && e.a == 1));
    assert!(ea.iter().any(|e| e.kind == ev::POINTER_ENTER));
    let click = ea.iter().find(|e| e.kind == ev::POINTER_BUTTON && e.b == 1).expect("the click");
    assert_eq!((click.c, click.d), (10, 10), "client coordinates: outer + border");
    assert!(b.pump(&mut sim, GREEN).iter().any(|e| e.kind == ev::FOCUS && e.a == 0));
    // a is on top now
    sim.render();
    let ob = outer(&sim, 8, nb);
    assert_eq!(sim.pixel(ob.x + 10, ob.y + 10), RED, "a covers b where they overlap");
    // the attention keys reach no program
    for code in [29, 56, 111] {
        sim.input(Input::Key { code, down: true, repeat: false });
    }
    assert_eq!(sim.host.attentions, 1);
    assert!(a.pump(&mut sim, RED).iter().all(|e| !(e.kind == ev::KEY && e.a == 111)));
}

#[test]
fn a_button_held_keeps_the_pointer_on_its_window() {
    let mut sim = Sim::floating(800, 600);
    let mut a = Painter::connect(&mut sim, 7);
    let na = a.window(&mut sim, 200, 100, RED, "a");
    let o = outer(&sim, 7, na);
    sim.input(Input::Motion { x: o.x + 50, y: o.y + 50 });
    sim.input(Input::Button { button: 1, down: true });
    sim.input(Input::Motion { x: 5, y: 5 }); // far outside
    let ev = a.pump(&mut sim, RED);
    let m = ev.iter().rev().find(|e| e.kind == ev::POINTER_MOTION).unwrap();
    assert_eq!((m.a as i32, m.b as i32), (5 - o.x - 2, 5 - o.y - 2), "still sent to it, outside its area");
    assert!(ev.iter().all(|e| e.kind != ev::POINTER_LEAVE), "no leave while grabbed");
    sim.input(Input::Button { button: 1, down: false });
    assert!(a.pump(&mut sim, RED).iter().any(|e| e.kind == ev::POINTER_LEAVE), "leave when the grab ends");
}

#[test]
fn frame_callbacks_pace_drawing() {
    let mut sim = Sim::floating(400, 300);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 100, 100, RED, "a");
    {
        let t = &mut sim.client(7);
        a.conn.back_buffer(t, n).unwrap().fill(GREEN);
        a.conn.commit(t, n, None, true).unwrap();
    }
    assert!(a.pump(&mut sim, RED).iter().all(|e| e.kind != ev::FRAME_DONE), "not before it is shown");
    sim.render();
    assert!(a.pump(&mut sim, RED).iter().any(|e| e.kind == ev::FRAME_DONE));
}

#[test]
fn bad_requests_are_refused() {
    let mut sim = Sim::floating(400, 300);
    // no session yet
    assert_eq!(eclipse_client::Transport::call(&mut sim.client(9), [p::w0(op::CREATE, 0, 0), p::size_word(10, 10), 0])[0] as i64, p::E_PERM);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 100, 100, RED, "a");
    let t = &mut sim.client(7);
    let call = |t: &mut eclipse_server::sim::SimClient, w: [u64; 3]| eclipse_client::Transport::call(t, w)[0] as i64;
    assert_eq!(call(t, [p::w0(op::SET_TITLE, 9, 0), 0, 0]), p::E_BADWIN, "a window it does not have");
    assert_eq!(call(t, [p::w0(op::CREATE, n, 0), p::size_word(10, 10), 0]), p::E_INVAL, "a number in use");
    assert_eq!(call(t, [p::w0(op::CREATE, 5, 0), p::size_word(0, 10), 0]), p::E_INVAL, "zero size");
    assert_eq!(call(t, [p::w0(op::CREATE, 5, 0), p::size_word(10, 10), 9]), p::E_BADWIN, "a parent it does not have");
    assert_eq!(call(t, [p::w0(op::COMMIT, n, 0), 0, 77]), p::E_AGAIN, "a stale generation");
    assert_eq!(call(t, [p::w0(op::COMMIT, n, 2), 0, 1]), p::E_INVAL, "buffer 2 does not exist");
    assert_eq!(call(t, [p::w0(op::ACK_CONFIGURE, n, 12345), 0, 0]), p::E_AGAIN, "a serial never sent");
    assert_eq!(call(t, [p::w0(op::SET_LIMITS, n, 0), p::size_word(50, 50), p::size_word(40, 40)]), p::E_INVAL, "max below min");
    // the manager's request is the manager's alone
    assert_eq!(call(t, [97 | 1 << 24, 7, 0]), p::E_PERM);
}

#[test]
fn the_managers_role_word_is_accepted_from_the_manager_only() {
    let mut sim = Sim::floating(400, 300);
    sim.server.set_manager(3);
    let r = eclipse_client::Transport::call(&mut sim.client(3), [97 | 1 << 24, 40, 0]);
    assert_eq!(r[0], 0, "progmgr's MGR_SET_ROLE, word for word");
    assert_eq!(sim.server.desktop_program(), Some(40));
    assert_eq!(eclipse_client::Transport::call(&mut sim.client(4), [97 | 1 << 24, 41, 0])[0] as i64, p::E_PERM);
}

#[test]
fn limits_hold() {
    let mut sim = Sim::floating(400, 300);
    // room for two 100 x 100 windows' buffers, not three
    sim.server.set_limits(Limits { sessions: 2, windows_total: 3, buffer_pages: 2 * p::buffer_pages(100, 100) });
    let mut a = Painter::connect(&mut sim, 7);
    a.window(&mut sim, 100, 100, RED, "1");
    a.window(&mut sim, 100, 100, RED, "2");
    let n3 = a.window(&mut sim, 100, 100, RED, "3");
    assert_eq!(a.conn.size(n3), (0, 0), "no buffer for the third: over the budget");
    assert_eq!(eclipse_client::Transport::call(&mut sim.client(7), [p::w0(op::CREATE, 9, 0), p::size_word(10, 10), 0])[0] as i64, p::E_FULL, "the window limit");
    let _b = Painter::connect(&mut sim, 8);
    assert_eq!(eclipse_client::Transport::call(&mut sim.client(9), [p::w0(op::HELLO, 0, p::VERSION), 0, 0])[0] as i64, p::E_FULL, "the session limit");
}

#[test]
fn a_client_that_stops_reading_catches_up() {
    let mut sim = Sim::floating(400, 300);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 100, 100, RED, "a");
    sim.park_pointer();
    let id = sim.server.windows()[0].0;
    // far more events than the ring holds, then a configure
    for _ in 0..200 {
        sim.input(Input::Key { code: 30, down: true, repeat: true });
        sim.input(Input::Key { code: 30, down: false, repeat: false });
    }
    sim.server.with_policy(&mut sim.host, |pol, c| pol.wants(c, id, want::FULLSCREEN));
    let seen = a.pump(&mut sim, BLUE);
    assert!(seen.iter().any(|e| e.kind == ev::CONFIGURE), "the configure is found in the window table after the overflow");
    assert_eq!(a.conn.size(n), (400, 300));
    sim.render();
    assert_eq!(sim.pixel(200, 150), BLUE);
}

#[test]
fn dialogs_open_over_their_owner() {
    let mut sim = Sim::floating(800, 600);
    let mut a = Painter::connect(&mut sim, 7);
    let n = a.window(&mut sim, 400, 300, RED, "main");
    let d = {
        let t = &mut sim.client(7);
        a.conn.create(t, 100, 50, Some(n)).unwrap()
    };
    a.pump(&mut sim, GREEN);
    let (o, od) = (outer(&sim, 7, n), outer(&sim, 7, d));
    assert_eq!(o.center(), od.center());
    // raising the owner keeps the dialog above it
    let id = sim.server.windows().iter().find(|w| w.2 == n).unwrap().0;
    sim.server.with_policy(&mut sim.host, |_, c| c.raise(id));
    assert_eq!(sim.server.windows().last().unwrap().2, d);
}

#[test]
fn screenshot() {
    let mut sim = Sim::floating(640, 400);
    let mut a = Painter::connect(&mut sim, 7);
    let mut b = Painter::connect(&mut sim, 8);
    a.window(&mut sim, 300, 200, RED, "a");
    b.window(&mut sim, 300, 200, BLUE, "b");
    sim.input(Input::Motion { x: 320, y: 200 });
    sim.render();
    let path = concat!(env!("CARGO_TARGET_TMPDIR"), "/p3-floating.png");
    sim.save_png(path).unwrap();
    let png = std::fs::read(path).unwrap();
    assert_eq!(&png[1..4], b"PNG");
}

#[test]
fn many_windows_share_a_few_slots() {
    // the reason for pools: a program with 40 windows holds its session page and a handful of pool slots, not 40
    let mut sim = Sim::floating(1024, 768);
    let mut a = Painter::connect(&mut sim, 7);
    for i in 0..40 {
        a.window(&mut sim, 160, 120, RED, &format!("w{i}"));
    }
    sim.render();
    assert_eq!(sim.server.windows().len(), 40);
    let slots = sim.host.slots_of(7);
    assert!(slots <= 1 + p::MAX_POOLS, "{slots} slots");
    assert!(sim.host.live_objects() <= 1 + p::MAX_POOLS);
    // closing them all gives every pool back
    for n in 0..40u8 {
        a.conn.destroy(&mut sim.client(7), n);
    }
    assert_eq!(sim.server.pages_used(), 0);
    assert_eq!(sim.host.live_objects(), 1);
}

// ---- windows drawn by command lists (LIST_BEGIN / LIST_CHUNK / LIST_COMMIT) ----

mod lists {
    use super::*;
    use eclipse_client::Transport;
    use metallium_draw::{CommandList, FaceId, Rect as DRect};

    /// A client that draws with lists only: no buffers, no ACK_CONFIGURE.
    pub struct Lister {
        pub conn: Connection,
        pub task: u32,
    }

    impl Lister {
        pub fn connect(sim: &mut Sim, task: u32) -> Lister {
            Lister { conn: Connection::connect(&mut sim.client(task)).expect("connects"), task }
        }
        pub fn window(&mut self, sim: &mut Sim, w: u32, h: u32) -> u8 {
            let t = &mut sim.client(self.task);
            let n = self.conn.create(t, w, h, None).expect("window");
            while self.conn.next_event(t).is_some() {}
            n
        }
        pub fn show(&mut self, sim: &mut Sim, n: u8, l: &CommandList) -> Result<(), i64> {
            self.conn.commit_list(&mut sim.client(self.task), n, l, false)
        }
    }

    pub fn rect(x: i32, y: i32, w: i32, h: i32) -> DRect {
        DRect::new(x, y, w, h)
    }

    #[test]
    fn a_window_drawn_by_a_list_shows_it_at_the_clients_origin_and_only_there() {
        let mut sim = Sim::floating(800, 600);
        sim.park_pointer();
        let mut a = Lister::connect(&mut sim, 7);
        let n = a.window(&mut sim, 300, 200);
        let mut l = CommandList::new();
        l.fill(rect(0, 0, 300, 200), RED).unwrap();
        l.fill(rect(10, 20, 30, 40), GREEN).unwrap();
        l.label(100, 100, FaceId::Body, 0xFFFFFF, 255, "hello").unwrap();
        // far outside the window: the clip keeps it in
        l.fill(rect(-5000, -5000, 20000, 20000), BLUE).unwrap();
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        let o = outer(&sim, 7, n);
        let c = (o.x + 2, o.y + 2); // the client's corner (border 2)
        // (the last command was the large blue fill: it covers all of the client, and nothing outside)
        assert_eq!(sim.pixel(c.0 + 10, c.1 + 20), BLUE, "the list's own order: the big fill came last");
        assert_eq!(sim.pixel(o.x, o.y + 50), look().active_border, "the border is the compositor's");
        assert_eq!(sim.pixel(o.x - 1, o.y + 50), look().background, "nothing outside the window");
        assert_eq!(sim.pixel(o.right(), o.y + 50), look().background);
        // without the blue fill, the list's own picture
        let mut l = CommandList::new();
        l.fill(rect(0, 0, 300, 200), RED).unwrap();
        l.fill(rect(10, 20, 30, 40), GREEN).unwrap();
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        assert_eq!(sim.pixel(c.0 + 10, c.1 + 20), GREEN, "(10, 20) of the list is (10, 20) of the client area");
        assert_eq!(sim.pixel(c.0 + 9, c.1 + 20), RED);
        assert_eq!(sim.pixel(c.0 + 299, c.1 + 199), RED);
    }

    #[test]
    fn a_new_list_draws_again_only_what_changed() {
        let mut sim = Sim::floating(800, 600);
        sim.park_pointer();
        let mut a = Lister::connect(&mut sim, 7);
        let n = a.window(&mut sim, 300, 200);
        let make = |x: i32| {
            let mut l = CommandList::new();
            l.fill(rect(0, 0, 300, 200), RED).unwrap();
            l.fill(rect(x, 50, 20, 20), GREEN).unwrap();
            l.label(10, 150, FaceId::Body, 0xFFFFFF, 255, "steady").unwrap();
            l
        };
        a.show(&mut sim, n, &make(10)).unwrap();
        sim.render();
        let o = outer(&sim, 7, n);
        a.show(&mut sim, n, &make(40)).unwrap();
        let drawn = sim.render().to_vec();
        let c = (o.x + 2, o.y + 2);
        assert_eq!(sim.pixel(c.0 + 40, c.1 + 50), GREEN);
        assert_eq!(sim.pixel(c.0 + 10, c.1 + 50), RED, "the old place is red again");
        assert!(!drawn.is_empty());
        for r in &drawn {
            assert!(r.y >= c.1 + 50 && r.bottom() <= c.1 + 70 && r.x >= c.0 + 10 && r.right() <= c.0 + 60, "only the square moved: {r:?}");
        }
        // the same list again: nothing to draw
        a.show(&mut sim, n, &make(40)).unwrap();
        assert!(sim.render().is_empty(), "no change, no damage");
    }

    #[test]
    fn bad_uploads_are_refused_and_the_window_keeps_what_it_showed() {
        let mut sim = Sim::floating(800, 600);
        sim.park_pointer();
        let mut a = Lister::connect(&mut sim, 7);
        let n = a.window(&mut sim, 300, 200);
        let mut l = CommandList::new();
        l.fill(rect(0, 0, 300, 200), RED).unwrap();
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        let o = outer(&sim, 7, n);
        let at = |sim: &Sim| sim.pixel(o.x + 10, o.y + 10);
        assert_eq!(at(&sim), RED);
        let call = |sim: &mut Sim, w: [u64; 3]| (sim.client(7).call(w)[0] as i64);
        // a commit with no upload; an upload longer than allowed; a chunk past the total; a commit of fewer bytes than said
        assert_eq!(call(&mut sim, [p::w0(op::LIST_COMMIT, n, 0), 0, 0]), p::E_INVAL);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_BEGIN, n, p::MAX_LIST_BYTES as u32 + 1), 0, 0]), p::E_INVAL);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_BEGIN, n, 4), 0, 0]), 0);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_CHUNK, n, 5), 0, 0]), p::E_INVAL, "five bytes of four");
        assert_eq!(call(&mut sim, [p::w0(op::LIST_COMMIT, n, 0), 0, 0]), p::E_INVAL, "the upload was dropped");
        assert_eq!(call(&mut sim, [p::w0(op::LIST_BEGIN, n, 10), 0, 0]), 0);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_CHUNK, n, 4), 0, 0]), 0);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_COMMIT, n, 0), 0, 0]), p::E_INVAL, "ten bytes said, four sent");
        // the right length, but not a list (whatever the scratch area holds)
        assert_eq!(call(&mut sim, [p::w0(op::LIST_BEGIN, n, 4), 0, 0]), 0);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_CHUNK, n, 4), 0, 0]), 0);
        assert_eq!(call(&mut sim, [p::w0(op::LIST_COMMIT, n, 0), 0, 0]), p::E_INVAL, "not version 1");
        // a window that is not there
        assert_eq!(call(&mut sim, [p::w0(op::LIST_BEGIN, n + 3, 4), 0, 0]), p::E_BADWIN);
        // a list that draws an image is not sent at all
        let mut img = CommandList::new();
        img.blit(metallium_draw::ImageId(1), 0, 0).unwrap();
        assert_eq!(a.show(&mut sim, n, &img), Err(p::E_INVAL));
        sim.render();
        assert_eq!(at(&sim), RED, "still showing the last good list");
        assert!(sim.server.error().is_none());
    }

    #[test]
    fn a_window_goes_from_a_list_to_a_buffer_and_back() {
        let mut sim = Sim::floating(800, 600);
        sim.park_pointer();
        let mut a = Painter::connect(&mut sim, 7);
        let n = a.window(&mut sim, 200, 100, GREEN, "w");
        sim.render();
        let o = outer(&sim, 7, n);
        let at = |sim: &Sim| sim.pixel(o.x + 50, o.y + 50);
        assert_eq!(at(&sim), GREEN, "a buffer first");
        // a list takes the window over
        let mut l = CommandList::new();
        l.fill(rect(0, 0, 200, 100), RED).unwrap();
        a.conn.commit_list(&mut sim.client(7), n, &l, false).unwrap();
        sim.render();
        assert_eq!(at(&sim), RED, "the list replaces the buffer on screen");
        // a buffer commit takes it back
        {
            let t = &mut sim.client(7);
            let px = a.conn.back_buffer(t, n).unwrap();
            px.fill(BLUE);
            a.conn.commit(t, n, Some((0, 0, 10, 10)), false).unwrap();
        }
        sim.render();
        assert_eq!(at(&sim), BLUE, "all of the buffer is on screen, not only the damage it named");
    }

    /// A window that grows while its list stays the same list: the part of the list the old, smaller client area clipped away shows now. (The compositor also draws the whole client
    /// area again when the list was last drawn for a different one, whatever the policy damaged.)
    #[test]
    fn a_list_that_did_not_change_is_drawn_whole_when_the_window_grows() {
        let mut sim = Sim::floating(800, 600);
        sim.park_pointer();
        let mut a = Lister::connect(&mut sim, 7);
        let n = a.window(&mut sim, 200, 100);
        let id = sim.server.windows()[0].0;
        let mut l = CommandList::new();
        // a fill much bigger than the window, and a label that the small window cuts off
        l.fill(rect(0, 0, 800, 600), RED).unwrap();
        l.fill(rect(300, 300, 100, 100), GREEN).unwrap();
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        assert_eq!(sim.pixel(10, 10), look().background, "outside the small window");
        assert_eq!(sim.pixel(400, 300), RED, "inside it, the big fill");
        sim.server.with_policy(&mut sim.host, |pol, c| pol.wants(c, id, want::FULLSCREEN));
        sim.render();
        // the client answers the configure with the very same list
        let t = &mut sim.client(7);
        while a.conn.next_event(t).is_some() {}
        assert_eq!(a.conn.size(n), (800, 600));
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        assert_eq!(sim.pixel(10, 10), RED, "fullscreen: the part the small window clipped is there now");
        assert_eq!(sim.pixel(350, 350), GREEN);
        // and back to small: the list is drawn for the small window again
        sim.server.with_policy(&mut sim.host, |pol, c| pol.wants(c, id, want::NOT_FULLSCREEN));
        let t = &mut sim.client(7);
        while a.conn.next_event(t).is_some() {}
        a.show(&mut sim, n, &l).unwrap();
        sim.render();
        assert_eq!(sim.pixel(10, 10), look().background);
    }

    /// A list that changes a little between frames: a background and some shapes; each step changes one or two of the shapes, or adds or drops one.
    struct Gen {
        seed: u64,
        shapes: Vec<[i32; 7]>,
    }
    impl Gen {
        fn new(seed: u64) -> Gen {
            let mut g = Gen { seed, shapes: Vec::new() };
            for _ in 0..8 {
                let s = g.shape();
                g.shapes.push(s);
            }
            g
        }
        fn n(&mut self, m: u32) -> i32 {
            self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.seed >> 33) as u32 % m) as i32
        }
        fn shape(&mut self) -> [i32; 7] {
            let kind = self.n(8);
            [kind, self.n(380) - 30, self.n(300) - 30, 5 + self.n(90), 5 + self.n(70), self.n(0x100_0000), self.n(256)]
        }
        fn step(&mut self) {
            for _ in 0..1 + self.n(2) {
                let i = self.n(self.shapes.len() as u32) as usize;
                match self.n(6) {
                    0 if self.shapes.len() < 14 => {
                        let s = self.shape();
                        self.shapes.insert(i, s);
                    }
                    1 if self.shapes.len() > 3 => {
                        self.shapes.remove(i);
                    }
                    _ => self.shapes[i] = self.shape(),
                }
            }
        }
        fn list(&self, w: i32, h: i32) -> CommandList {
            let mut l = CommandList::new();
            l.fill(rect(0, 0, w, h), 0x202020).unwrap();
            for &[kind, x, y, sw, sh, color, a] in &self.shapes {
                let color = color as u32;
                match kind {
                    0 => l.fill(rect(x, y, sw, sh), color),
                    1 => l.fill_blend(rect(x, y, sw, sh), color, a as u32),
                    2 => l.fill_round(rect(x, y, sw, sh), a % 20, color, 255),
                    3 => l.label(x, y, FaceId::Body, color, 255, "Settings"),
                    4 => l.line((x * 16, y * 16), ((x + sw) * 16, (y + sh) * 16), 3 * 16, color, 255),
                    5 => l.disc((x * 16, y * 16), sw * 8, color, 200),
                    6 => l.gradient_v(rect(x, y, sw, sh), color, !color & 0xFFFFFF),
                    _ => {
                        // a clip around a bigger fill: the clip is what keeps it small
                        l.push_clip(rect(x, y, sw, sh)).unwrap();
                        let r = l.fill(rect(x - 10, y - 10, sw + 40, sh + 40), color);
                        l.pop_clip().unwrap();
                        r
                    }
                }
                .unwrap();
            }
            l
        }
    }

    /// Two compositors get the same lists: one draws only the damage, the other everything each time. The screens are the same at every step.
    #[test]
    fn drawing_only_the_damage_of_lists_gives_the_screen_of_drawing_everything() {
        let (w, h) = (320u32, 240u32);
        let mut inc = Sim::floating(800, 600);
        let mut full = Sim::floating(800, 600);
        inc.park_pointer();
        full.park_pointer();
        let (mut a, mut b) = (Lister::connect(&mut inc, 7), Lister::connect(&mut full, 7));
        let (n, m) = (a.window(&mut inc, w, h), b.window(&mut full, w, h));
        let (mut ga, mut gb) = (Gen::new(5), Gen::new(5));
        let (mut drawn, mut whole) = (0i64, 0i64);
        for step in 0..600 {
            ga.step();
            gb.step();
            a.show(&mut inc, n, &ga.list(w as i32, h as i32)).unwrap();
            b.show(&mut full, m, &gb.list(w as i32, h as i32)).unwrap();
            drawn += inc.render().iter().map(|r| (r.w * r.h) as i64).sum::<i64>();
            whole += (w * h) as i64;
            full.server.damage_all();
            full.render();
            for y in 0..600 {
                for x in 0..800 {
                    assert_eq!(inc.pixel(x, y), full.pixel(x, y), "step {step}: ({x},{y}) differs");
                }
            }
        }
        assert!(drawn * 3 < whole, "drawn {drawn} of {whole}: the diff should save most of the work here");
    }
}
