use crate::color::Rgba;
use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle in pixel space (always inside the owning buffer when produced by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn right(&self) -> u32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }

    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    /// Normalized rect spanning two corner points (inclusive), clipped to `w`×`h`.
    pub fn from_corners(x0: i32, y0: i32, x1: i32, y1: i32, w: u32, h: u32) -> Option<Rect> {
        let (lx, hx) = (x0.min(x1).max(0), x0.max(x1).min(w as i32 - 1));
        let (ly, hy) = (y0.min(y1).max(0), y0.max(y1).min(h as i32 - 1));
        if lx > hx || ly > hy {
            return None;
        }
        Some(Rect::new(lx as u32, ly as u32, (hx - lx + 1) as u32, (hy - ly + 1) as u32))
    }
}

/// A full-canvas RGBA pixel buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    data: Vec<Rgba>,
}

impl PixelBuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Self::filled(width, height, Rgba::TRANSPARENT)
    }

    pub fn filled(width: u32, height: u32, c: Rgba) -> Self {
        Self { width, height, data: vec![c; (width * height) as usize] }
    }

    pub fn from_pixels(width: u32, height: u32, data: Vec<Rgba>) -> Option<Self> {
        (data.len() == (width * height) as usize).then_some(Self { width, height, data })
    }

    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Option<Self> {
        if bytes.len() != (width * height * 4) as usize {
            return None;
        }
        let data = bytes.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| Rgba::new(r, g, b, a).normalized()).collect();
        Some(Self { width, height, data })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn pixels(&self) -> &[Rgba] {
        &self.data
    }

    pub fn pixels_mut(&mut self) -> &mut [Rgba] {
        &mut self.data
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Rgba> {
        self.in_bounds(x, y).then(|| self.data[(y as u32 * self.width + x as u32) as usize])
    }

    /// Returns true if the pixel was inside the buffer.
    pub fn set(&mut self, x: i32, y: i32, c: Rgba) -> bool {
        if !self.in_bounds(x, y) {
            return false;
        }
        let i = (y as u32 * self.width + x as u32) as usize;
        self.data[i] = c.normalized();
        true
    }

    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|p| p.is_transparent())
    }

    pub fn copy_rect(&self, r: Rect) -> Vec<Rgba> {
        let mut out = Vec::with_capacity((r.w * r.h) as usize);
        for y in r.y..r.bottom() {
            let start = (y * self.width + r.x) as usize;
            out.extend_from_slice(&self.data[start..start + r.w as usize]);
        }
        out
    }

    pub fn write_rect(&mut self, r: Rect, src: &[Rgba]) {
        debug_assert_eq!(src.len(), (r.w * r.h) as usize);
        for (row, y) in (r.y..r.bottom()).enumerate() {
            let start = (y * self.width + r.x) as usize;
            let s = row * r.w as usize;
            self.data[start..start + r.w as usize].copy_from_slice(&src[s..s + r.w as usize]);
        }
    }

    /// Bounding rect of pixels that differ between two same-sized buffers.
    pub fn diff_rect(&self, other: &PixelBuffer) -> Option<Rect> {
        debug_assert_eq!((self.width, self.height), (other.width, other.height));
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..self.height {
            for x in 0..self.width {
                let i = (y * self.width + x) as usize;
                if self.data[i] != other.data[i] {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        (x0 != u32::MAX).then(|| Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// Bounding rect of non-transparent pixels.
    pub fn content_rect(&self) -> Option<Rect> {
        self.diff_rect(&PixelBuffer::new(self.width, self.height))
    }

    pub fn to_rgba8(&self) -> Vec<u8> {
        self.data.iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_copy_write_round_trip() {
        let mut b = PixelBuffer::new(4, 4);
        b.set(1, 1, Rgba::BLACK);
        b.set(2, 2, Rgba::WHITE);
        let r = Rect::new(1, 1, 2, 2);
        let saved = b.copy_rect(r);
        let mut c = PixelBuffer::new(4, 4);
        c.write_rect(r, &saved);
        assert_eq!(b, c);
        assert_eq!(b.content_rect(), Some(r));
    }

    #[test]
    fn out_of_bounds_is_ignored() {
        let mut b = PixelBuffer::new(2, 2);
        assert!(!b.set(-1, 0, Rgba::BLACK));
        assert!(!b.set(2, 0, Rgba::BLACK));
        assert_eq!(b.get(5, 5), None);
    }

    #[test]
    fn corners_clip() {
        assert_eq!(Rect::from_corners(3, 3, -2, -2, 4, 4), Some(Rect::new(0, 0, 4, 4)));
        assert_eq!(Rect::from_corners(5, 5, 9, 9, 4, 4), None);
    }
}
