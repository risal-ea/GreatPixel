//! Shape rasterization. All functions return pixel coordinates; callers decide what color to write.

use crate::buffer::PixelBuffer;
use std::collections::HashSet;

pub type Pt = (i32, i32);

/// Bresenham line, both endpoints included.
pub fn line(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Pt> {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    let mut out = Vec::with_capacity((dx.max(-dy) + 1) as usize);
    loop {
        out.push((x, y));
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    out
}

/// Rectangle spanning two corner points (inclusive).
pub fn rect(x0: i32, y0: i32, x1: i32, y1: i32, filled: bool) -> Vec<Pt> {
    let (lx, hx, ly, hy) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
    let mut out = Vec::new();
    for y in ly..=hy {
        for x in lx..=hx {
            if filled || x == lx || x == hx || y == ly || y == hy {
                out.push((x, y));
            }
        }
    }
    out
}

/// Ellipse inscribed in the rectangle spanning two corner points
/// (Alois Zingl's integer midpoint algorithm).
pub fn ellipse(x0: i32, y0: i32, x1: i32, y1: i32, filled: bool) -> Vec<Pt> {
    let (mut x0, mut y0, mut x1, mut y1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
    let mut a = (x1 - x0).abs();
    let b = (y1 - y0).abs();
    let mut b1 = b & 1;
    let mut dx = 4 * (1 - a) * b * b;
    let mut dy = 4 * (b1 + 1) * a * a;
    let mut err = dx + dy + b1 * a * a;
    if x0 > x1 {
        x0 = x1;
        x1 += a;
    }
    if y0 > y1 {
        y0 = y1;
    }
    y0 += (b + 1) / 2;
    y1 = y0 - b1;
    a = 8 * a * a;
    b1 = 8 * b * b;

    let mut pts: Vec<Pt> = Vec::new();
    let mut put = |x: i64, y: i64| pts.push((x as i32, y as i32));
    loop {
        put(x1, y0);
        put(x0, y0);
        put(x0, y1);
        put(x1, y1);
        let e2 = 2 * err;
        if e2 <= dy {
            y0 += 1;
            y1 -= 1;
            dy += a;
            err += dy;
        }
        if e2 >= dx || 2 * err > dy {
            x0 += 1;
            x1 -= 1;
            dx += b1;
            err += dx;
        }
        if x0 > x1 {
            break;
        }
    }
    while y0 - y1 < b {
        put(x0 - 1, y0);
        put(x1 + 1, y0);
        y0 += 1;
        put(x0 - 1, y1);
        put(x1 + 1, y1);
        y1 -= 1;
    }

    if filled {
        fill_rows(&pts)
    } else {
        dedup(pts)
    }
}

/// Fills each row between the leftmost and rightmost outline points.
fn fill_rows(outline: &[Pt]) -> Vec<Pt> {
    let mut rows: std::collections::BTreeMap<i32, (i32, i32)> = Default::default();
    for &(x, y) in outline {
        let e = rows.entry(y).or_insert((x, x));
        e.0 = e.0.min(x);
        e.1 = e.1.max(x);
    }
    rows.into_iter().flat_map(|(y, (lx, hx))| (lx..=hx).map(move |x| (x, y))).collect()
}

pub fn dedup(pts: Vec<Pt>) -> Vec<Pt> {
    let mut seen = HashSet::with_capacity(pts.len());
    pts.into_iter().filter(|p| seen.insert(*p)).collect()
}

/// Pixels a bucket fill at (x, y) would change: 4-connected region of the same color,
/// or every pixel of that color when `contiguous` is false.
pub fn flood_fill(buf: &PixelBuffer, x: i32, y: i32, contiguous: bool) -> Vec<Pt> {
    let Some(target) = buf.get(x, y) else { return Vec::new() };
    let (w, h) = (buf.width() as i32, buf.height() as i32);
    if !contiguous {
        let mut out = Vec::new();
        for yy in 0..h {
            for xx in 0..w {
                if buf.get(xx, yy) == Some(target) {
                    out.push((xx, yy));
                }
            }
        }
        return out;
    }
    let mut seen = vec![false; (w * h) as usize];
    let mut stack = vec![(x, y)];
    let mut out = Vec::new();
    while let Some((cx, cy)) = stack.pop() {
        if cx < 0 || cy < 0 || cx >= w || cy >= h {
            continue;
        }
        let i = (cy * w + cx) as usize;
        if seen[i] || buf.get(cx, cy) != Some(target) {
            continue;
        }
        seen[i] = true;
        out.push((cx, cy));
        stack.extend([(cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)]);
    }
    out
}

/// Removes "L" corners from a freehand stroke so diagonal lines stay one pixel thick.
pub fn pixel_perfect(pts: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last() == Some(&p) {
            continue;
        }
        if out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let adjacent = |u: Pt, v: Pt| (u.0 - v.0).abs() + (u.1 - v.1).abs() == 1;
            // a-b-p forms an L when a and p are diagonal neighbours and b touches both orthogonally.
            if adjacent(a, b) && adjacent(b, p) && (a.0 - p.0).abs() == 1 && (a.1 - p.1).abs() == 1 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// Mirrors points across the canvas center on the chosen axes.
pub fn mirror(pts: &[Pt], w: u32, h: u32, x_axis: bool, y_axis: bool) -> Vec<Pt> {
    let (w, h) = (w as i32, h as i32);
    let mut out = pts.to_vec();
    if x_axis {
        out.extend(pts.iter().map(|&(x, y)| (w - 1 - x, y)));
    }
    if y_axis {
        let base = out.clone();
        out.extend(base.iter().map(|&(x, y)| (x, h - 1 - y)));
    }
    dedup(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;

    #[test]
    fn line_endpoints_and_length() {
        let l = line(0, 0, 5, 2);
        assert_eq!(l.first(), Some(&(0, 0)));
        assert_eq!(l.last(), Some(&(5, 2)));
        assert_eq!(l.len(), 6);
        assert_eq!(line(3, 3, 3, 3), vec![(3, 3)]);
    }

    #[test]
    fn rect_outline_count() {
        assert_eq!(rect(0, 0, 3, 2, false).len(), 10);
        assert_eq!(rect(3, 2, 0, 0, true).len(), 12);
    }

    #[test]
    fn ellipse_is_symmetric_and_bounded() {
        let e = ellipse(0, 0, 8, 6, false);
        for &(x, y) in &e {
            assert!((0..=8).contains(&x) && (0..=6).contains(&y), "{x},{y}");
            assert!(e.contains(&(8 - x, y)));
            assert!(e.contains(&(x, 6 - y)));
        }
        let f = ellipse(0, 0, 8, 6, true);
        assert!(f.len() > e.len());
        assert!(f.contains(&(4, 3)));
    }

    #[test]
    fn tiny_ellipses_do_not_panic() {
        for w in 0..4 {
            for h in 0..4 {
                assert!(!ellipse(0, 0, w, h, true).is_empty());
            }
        }
    }

    #[test]
    fn flood_fill_region() {
        let mut b = PixelBuffer::new(5, 5);
        for p in rect(1, 1, 3, 3, false) {
            b.set(p.0, p.1, Rgba::BLACK);
        }
        assert_eq!(flood_fill(&b, 2, 2, true), vec![(2, 2)]);
        assert_eq!(flood_fill(&b, 0, 0, true).len(), 16);
        assert_eq!(flood_fill(&b, 2, 2, false).len(), 17);
    }

    #[test]
    fn pixel_perfect_removes_corners() {
        let stroke = [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2)];
        assert_eq!(pixel_perfect(&stroke), vec![(0, 0), (1, 1), (2, 2)]);
    }

    #[test]
    fn mirror_both_axes() {
        let m = mirror(&[(0, 0)], 4, 4, true, true);
        assert_eq!(m.len(), 4);
        assert!(m.contains(&(3, 3)));
    }
}
