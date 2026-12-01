//! Whole-buffer pixel transforms used by the Effects menu and agent tools.

use crate::{
    buffer::{PixelBuffer, Rect},
    color::Rgba,
};

pub fn flip_h(b: &PixelBuffer) -> PixelBuffer {
    remap(b, |x, y, w, _| (w - 1 - x, y))
}

pub fn flip_v(b: &PixelBuffer) -> PixelBuffer {
    remap(b, |x, y, _, h| (x, h - 1 - y))
}

pub fn rotate_180(b: &PixelBuffer) -> PixelBuffer {
    remap(b, |x, y, w, h| (w - 1 - x, h - 1 - y))
}

/// Rotates 90° clockwise about the buffer center. Non-square content is clipped to the canvas.
pub fn rotate_90_cw(b: &PixelBuffer) -> PixelBuffer {
    let (w, h) = (b.width() as i32, b.height() as i32);
    let mut out = PixelBuffer::new(b.width(), b.height());
    // Doubled center coordinates keep everything integral.
    let (cx2, cy2) = (w - 1, h - 1);
    for y in 0..h {
        for x in 0..w {
            // destination (x, y) samples the source pixel that rotates onto it.
            let (dx2, dy2) = (2 * x - cx2, 2 * y - cy2);
            let (sx2, sy2) = (dy2, -dx2);
            if (sx2 + cx2) % 2 != 0 || (sy2 + cy2) % 2 != 0 {
                continue;
            }
            let (sx, sy) = ((sx2 + cx2) / 2, (sy2 + cy2) / 2);
            if let Some(c) = b.get(sx, sy) {
                out.set(x, y, c);
            }
        }
    }
    out
}

pub fn rotate_90_ccw(b: &PixelBuffer) -> PixelBuffer {
    rotate_90_cw(&rotate_180(b))
}

/// Moves pixels by (dx, dy). With `wrap`, pixels leaving one edge re-enter on the opposite edge.
pub fn shift(b: &PixelBuffer, dx: i32, dy: i32, wrap: bool) -> PixelBuffer {
    let (w, h) = (b.width() as i32, b.height() as i32);
    let mut out = PixelBuffer::new(b.width(), b.height());
    for y in 0..h {
        for x in 0..w {
            let (mut nx, mut ny) = (x + dx, y + dy);
            if wrap {
                nx = nx.rem_euclid(w);
                ny = ny.rem_euclid(h);
            }
            if let Some(c) = b.get(x, y) {
                out.set(nx, ny, c);
            }
        }
    }
    out
}

/// Adds a 1px outline around opaque content, on transparent pixels only.
pub fn outline(b: &PixelBuffer, color: Rgba, diagonal: bool) -> PixelBuffer {
    let mut out = b.clone();
    let (w, h) = (b.width() as i32, b.height() as i32);
    let ortho = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let diag = [(1, 1), (-1, 1), (1, -1), (-1, -1)];
    for y in 0..h {
        for x in 0..w {
            if !b.get(x, y).is_some_and(|c| c.is_transparent()) {
                continue;
            }
            let touches = |offs: &[(i32, i32)]| offs.iter().any(|(ox, oy)| b.get(x + ox, y + oy).is_some_and(|c| !c.is_transparent()));
            if touches(&ortho) || (diagonal && touches(&diag)) {
                out.set(x, y, color);
            }
        }
    }
    out
}

/// Clears opaque pixels with no opaque neighbour (8-connected): specks left by generators or slips.
pub fn remove_stray_pixels(b: &PixelBuffer) -> PixelBuffer {
    let mut out = b.clone();
    let (w, h) = (b.width() as i32, b.height() as i32);
    let opaque = |x: i32, y: i32| b.get(x, y).is_some_and(|c| !c.is_transparent());
    for y in 0..h {
        for x in 0..w {
            let alone = opaque(x, y) && !(-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).any(|(dx, dy)| (dx, dy) != (0, 0) && opaque(x + dx, y + dy));
            if alone {
                out.set(x, y, Rgba::TRANSPARENT);
            }
        }
    }
    out
}

pub fn replace_color(b: &PixelBuffer, from: Rgba, to: Rgba) -> PixelBuffer {
    let mut out = b.clone();
    let from = from.normalized();
    for p in out.pixels_mut() {
        if *p == from {
            *p = to.normalized();
        }
    }
    out
}

/// Nearest-neighbour upscale by an integer factor (pixel art stays crisp).
pub fn scale_nearest(b: &PixelBuffer, factor: u32) -> PixelBuffer {
    let s = factor.max(1);
    if s == 1 {
        return b.clone();
    }
    let mut out = PixelBuffer::new(b.width() * s, b.height() * s);
    let w = out.width() as usize;
    for (i, p) in out.pixels_mut().iter_mut().enumerate() {
        let (x, y) = ((i % w) as u32 / s, (i / w) as u32 / s);
        *p = b.get(x as i32, y as i32).unwrap_or_default();
    }
    out
}

/// Applies `op` to only the pixels inside `rect` (the region is cut out, transformed, pasted back).
pub fn apply_in_rect(b: &PixelBuffer, rect: Rect, op: impl Fn(&PixelBuffer) -> PixelBuffer) -> PixelBuffer {
    let sub = PixelBuffer::from_pixels(rect.w, rect.h, b.copy_rect(rect)).expect("rect inside buffer");
    let t = op(&sub);
    let mut out = b.clone();
    out.write_rect(rect, t.pixels());
    out
}

fn remap(b: &PixelBuffer, f: impl Fn(i32, i32, i32, i32) -> (i32, i32)) -> PixelBuffer {
    let (w, h) = (b.width() as i32, b.height() as i32);
    let mut out = PixelBuffer::new(b.width(), b.height());
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = f(x, y, w, h);
            out.set(nx, ny, b.get(x, y).unwrap_or_default());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: u32, h: u32, x: i32, y: i32) -> PixelBuffer {
        let mut b = PixelBuffer::new(w, h);
        b.set(x, y, Rgba::BLACK);
        b
    }

    #[test]
    fn scale_nearest_duplicates_pixels() {
        let s = scale_nearest(&dot(2, 1, 1, 0), 3);
        assert_eq!((s.width(), s.height()), (6, 3));
        assert_eq!(s.get(5, 2), Some(Rgba::BLACK));
        assert_eq!(s.get(2, 2), Some(Rgba::TRANSPARENT));
    }

    #[test]
    fn flips() {
        assert_eq!(flip_h(&dot(4, 4, 0, 1)).get(3, 1), Some(Rgba::BLACK));
        assert_eq!(flip_v(&dot(4, 4, 0, 1)).get(0, 2), Some(Rgba::BLACK));
    }

    #[test]
    fn rotate_four_times_is_identity() {
        let b = dot(5, 5, 1, 0);
        let r = rotate_90_cw(&rotate_90_cw(&rotate_90_cw(&rotate_90_cw(&b))));
        assert_eq!(r, b);
        assert_eq!(rotate_90_cw(&b).get(4, 1), Some(Rgba::BLACK));
    }

    #[test]
    fn shift_wraps() {
        assert_eq!(shift(&dot(4, 4, 3, 3), 1, 1, true).get(0, 0), Some(Rgba::BLACK));
        assert!(shift(&dot(4, 4, 3, 3), 1, 1, false).is_empty());
    }

    #[test]
    fn stray_pixels_removed_connected_kept() {
        let mut b = dot(6, 6, 0, 0);
        b.set(3, 3, Rgba::BLACK);
        b.set(4, 4, Rgba::BLACK);
        let out = remove_stray_pixels(&b);
        assert_eq!(out.get(0, 0), Some(Rgba::TRANSPARENT));
        assert_eq!(out.get(3, 3), Some(Rgba::BLACK), "diagonal neighbours count");
    }

    #[test]
    fn outline_ring() {
        let o = outline(&dot(3, 3, 1, 1), Rgba::WHITE, false);
        assert_eq!(o.pixels().iter().filter(|p| **p == Rgba::WHITE).count(), 4);
        let o = outline(&dot(3, 3, 1, 1), Rgba::WHITE, true);
        assert_eq!(o.pixels().iter().filter(|p| **p == Rgba::WHITE).count(), 8);
    }
}
