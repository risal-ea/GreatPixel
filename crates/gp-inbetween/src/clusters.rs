//! Cluster tweening: split each keyframe into 8-connected same-color blobs, pair blobs across
//! keyframes, and move each pair along its own path.

use gp_core::{PixelBuffer, Rgba};

struct Blob {
    color: Rgba,
    pixels: Vec<(i32, i32)>,
    cx: f32,
    cy: f32,
}

fn blobs(buf: &PixelBuffer) -> Vec<Blob> {
    let (w, h) = (buf.width() as i32, buf.height() as i32);
    let mut seen = vec![false; (w * h) as usize];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let c = buf.get(x, y).unwrap_or_default();
            if c.is_transparent() || seen[(y * w + x) as usize] {
                continue;
            }
            let mut pixels = Vec::new();
            let mut stack = vec![(x, y)];
            seen[(y * w + x) as usize] = true;
            while let Some((px, py)) = stack.pop() {
                pixels.push((px, py));
                for (ox, oy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                    let (nx, ny) = (px + ox, py + oy);
                    if buf.get(nx, ny) == Some(c) && !seen[(ny * w + nx) as usize] {
                        seen[(ny * w + nx) as usize] = true;
                        stack.push((nx, ny));
                    }
                }
            }
            let n = pixels.len() as f32;
            let cx = pixels.iter().map(|p| p.0 as f32).sum::<f32>() / n;
            let cy = pixels.iter().map(|p| p.1 as f32).sum::<f32>() / n;
            out.push(Blob { color: c, pixels, cx, cy });
        }
    }
    out
}

/// Greedy lowest-cost pairing of same-colored blobs (cost: distance + size difference).
fn pair(a: &[Blob], b: &[Blob], max_dist: f32) -> Vec<(usize, usize)> {
    let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            let dist = ((x.cx - y.cx).powi(2) + (x.cy - y.cy).powi(2)).sqrt();
            if x.color == y.color && dist <= max_dist {
                let size = (x.pixels.len() as f32 - y.pixels.len() as f32).abs() / x.pixels.len().max(y.pixels.len()) as f32;
                candidates.push((dist + size * 4.0, i, j));
            }
        }
    }
    candidates.sort_by(|p, q| p.0.total_cmp(&q.0));
    let (mut used_a, mut used_b) = (vec![false; a.len()], vec![false; b.len()]);
    let mut pairs = Vec::new();
    for (_, i, j) in candidates {
        if !used_a[i] && !used_b[j] {
            used_a[i] = true;
            used_b[j] = true;
            pairs.push((i, j));
        }
    }
    pairs
}

pub fn tween(from: &PixelBuffer, to: &PixelBuffer, t: f32) -> PixelBuffer {
    let (a, b) = (blobs(from), blobs(to));
    let max_dist = from.width().max(from.height()) as f32 / 2.0;
    let pairs = pair(&a, &b, max_dist);
    let first_half = t < 0.5;

    // (blob, dx, dy) to draw; past the midpoint draw the target shape moving back.
    let mut draws: Vec<(&Blob, i32, i32)> = Vec::new();
    let (mut paired_a, mut paired_b) = (vec![false; a.len()], vec![false; b.len()]);
    for &(i, j) in &pairs {
        paired_a[i] = true;
        paired_b[j] = true;
        let (dx, dy) = (b[j].cx - a[i].cx, b[j].cy - a[i].cy);
        draws.push(if first_half {
            (&a[i], (dx * t).round() as i32, (dy * t).round() as i32)
        } else {
            (&b[j], (-dx * (1.0 - t)).round() as i32, (-dy * (1.0 - t)).round() as i32)
        });
    }
    let unpaired = if first_half { a.iter().zip(&paired_a) } else { b.iter().zip(&paired_b) };
    draws.extend(unpaired.filter(|(_, p)| !**p).map(|(blob, _)| (blob, 0, 0)));
    // Big blobs (fills) first so small details stay on top.
    draws.sort_by_key(|d| std::cmp::Reverse(d.0.pixels.len()));

    let mut out = PixelBuffer::new(from.width(), from.height());
    for (blob, dx, dy) in draws {
        for &(x, y) in &blob.pixels {
            out.set(x + dx, y + dy, blob.color);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_blobs_move_independently() {
        let mut a = PixelBuffer::new(20, 20);
        let mut b = PixelBuffer::new(20, 20);
        a.set(2, 2, Rgba::BLACK);
        b.set(10, 2, Rgba::BLACK); // moves right
        a.set(2, 10, Rgba::WHITE);
        b.set(2, 18, Rgba::WHITE); // moves down
        let mid = tween(&a, &b, 0.25);
        assert_eq!(mid.get(4, 2), Some(Rgba::BLACK));
        assert_eq!(mid.get(2, 12), Some(Rgba::WHITE));
    }

    #[test]
    fn unmatched_blobs_swap_at_midpoint() {
        let mut a = PixelBuffer::new(8, 8);
        let mut b = PixelBuffer::new(8, 8);
        a.set(1, 1, Rgba::BLACK);
        b.set(6, 6, Rgba::WHITE);
        assert_eq!(tween(&a, &b, 0.3), a);
        assert_eq!(tween(&a, &b, 0.7), b);
    }
}
