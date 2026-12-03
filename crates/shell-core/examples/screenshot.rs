//! Pictures of the shell at several screen sizes: `cargo run -p shell-core --example screenshot` writes `target/shots/<w>x<h>-<page>.ppm`.
use metallium_gfx::Canvas;
use shell_core::{pointer, Shell};
use metallium_input::Phase;

fn main() {
    std::fs::create_dir_all("target/shots").unwrap();
    for &(w, h) in &[(360, 640), (720, 1280), (1080, 2340), (2340, 1080), (1024, 768), (1920, 1080)] {
        let mut s = Shell::new(w, h);
        s.launched(1, true, "Counter started".into(), 0);
        for (name, flip) in [("start", false), ("apps", true)] {
            if flip {
                s.flip(0);
                for t in 1..200 {
                    s.tick(t * 16);
                }
            }
            let mut px = vec![0u32; (w * h) as usize];
            s.draw(&mut Canvas::new(&mut px, w, h, w));
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in px {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            std::fs::write(format!("target/shots/{w}x{h}-{name}.ppm"), out).unwrap();
        }
        let _ = pointer(0, 0, Phase::Enter, 0);
    }
}
