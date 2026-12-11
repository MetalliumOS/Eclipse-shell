//! The compositor's two scanout buffers (docs/DRIVER-PLAN.md, stage 7c in metallium-os): the pure parts, so they can be tested on the host.
//!
//! One frame is drawn in the buffer that is not on the screen. That buffer is a frame behind, so before drawing, what the last frame changed is copied into it from the one on
//! the screen; and the host's copy of it is a frame behind too, so what is sent is what the last frame *and* this one changed.
use alloc::vec::Vec;
use eclipse_server::Rect;

/// Copy rectangle `r` (clipped to `w` x `h`) of `src` to the same place in `dst`; both are `stride` words a row.
pub fn copy_rect(src: &[u32], dst: &mut [u32], stride: i32, w: i32, h: i32, r: Rect) {
    let (x0, y0, x1, y1) = (r.x.max(0), r.y.max(0), r.right().min(w), r.bottom().min(h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for y in y0..y1 {
        let row = (y * stride) as usize;
        dst[row + x0 as usize..row + x1 as usize].copy_from_slice(&src[row + x0 as usize..row + x1 as usize]);
    }
}

/// The smallest rectangle holding all of `rs` (empty rectangles ignored); `None` when there is nothing.
pub fn bounds(rs: &[Rect]) -> Option<Rect> {
    let mut it = rs.iter().filter(|r| !r.is_empty());
    let first = it.next()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.right(), first.bottom());
    for r in it {
        (x0, y0, x1, y1) = (x0.min(r.x), y0.min(r.y), x1.max(r.right()), y1.max(r.bottom()));
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// What to send for a flip: everything the last frame and this one changed, as at most two rectangles (what the driver takes in one call): as they are when there are
/// two or fewer, else the rectangles that touch merged together, else the bounding box of the lot.
pub fn to_send(last: &[Rect], now: &[Rect]) -> Vec<Rect> {
    let mut all: Vec<Rect> = last.iter().chain(now.iter()).copied().filter(|r| !r.is_empty()).collect();
    // merge any two that overlap into their bounding box until none do
    'again: loop {
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                if all[i].overlaps(&all[j]) {
                    let b = bounds(&[all[i], all[j]]).unwrap_or_default();
                    all[i] = b;
                    all.swap_remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    if all.len() > 2 {
        return bounds(&all).into_iter().collect();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_stays_inside_the_rectangle_and_the_screen() {
        let src: Vec<u32> = (0..16).collect(); // 4 x 4
        let mut dst = alloc::vec![0u32; 16];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(1, 1, 2, 2));
        assert_eq!(dst, [0, 0, 0, 0, 0, 5, 6, 0, 0, 9, 10, 0, 0, 0, 0, 0]);
        // a rectangle that hangs over the edge is clipped, one outside does nothing
        let mut dst = alloc::vec![0u32; 16];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(3, 3, 5, 5));
        assert_eq!(dst[15], 15);
        assert_eq!(dst.iter().filter(|&&v| v != 0).count(), 1);
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(9, 9, 2, 2));
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(-5, -5, 2, 2));
    }

    #[test]
    fn what_is_sent_covers_both_frames_in_at_most_two_rectangles() {
        let (a, b, c) = (Rect::new(0, 0, 10, 10), Rect::new(100, 100, 5, 5), Rect::new(300, 0, 4, 4));
        assert_eq!(to_send(&[a], &[b]), [a, b]);
        assert_eq!(to_send(&[], &[]), []);
        // overlapping ones merge
        let m = to_send(&[Rect::new(0, 0, 10, 10)], &[Rect::new(5, 5, 10, 10)]);
        assert_eq!(m, [Rect::new(0, 0, 15, 15)]);
        // three apart: one bounding box
        let all = to_send(&[a, b], &[c]);
        assert_eq!(all, [Rect::new(0, 0, 304, 105)]);
        // whatever comes out covers every input
        for r in [a, b, c] {
            assert!(all.iter().any(|o| o.contains_rect(&r)));
        }
    }
}
