//! Sprite sheets: frames laid out in a grid, or trimmed and shelf-packed.

use crate::{ExportError, find_tag};
use gp_core::{PixelBuffer, Rect, Sprite, composite, transform};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// Equal cells in rows; engines can slice by frame size.
    Grid,
    /// Each frame trimmed to its content and packed tightly (positions are in the JSON).
    Packed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetOptions {
    pub layout: Layout,
    /// Grid columns (0 = as square as possible).
    pub columns: u32,
    /// Transparent pixels around each frame (avoids bleeding when engines filter).
    pub padding: u32,
    pub scale: u32,
}

impl Default for SheetOptions {
    fn default() -> Self {
        Self { layout: Layout::Grid, columns: 0, padding: 0, scale: 1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetFrame {
    /// Index of the frame in the sprite.
    pub frame: usize,
    /// Where it sits in the sheet.
    pub rect: Rect,
    /// Which part of the (scaled) frame it is; smaller than the frame when trimmed.
    pub source: Rect,
    pub duration_ms: u32,
}

pub struct Sheet {
    pub image: PixelBuffer,
    pub frames: Vec<SheetFrame>,
    /// Size of one untrimmed, scaled frame.
    pub frame_w: u32,
    pub frame_h: u32,
}

impl Sheet {
    pub fn frame(&self, index: usize) -> Option<&SheetFrame> {
        self.frames.iter().find(|f| f.frame == index)
    }
}

/// Frames included in an export: the tag's range, else all (each frame once, in order).
pub fn frame_range(sprite: &Sprite, tag: Option<&str>) -> Result<std::ops::RangeInclusive<usize>, ExportError> {
    let n = sprite.structure.frames.len();
    Ok(find_tag(sprite, tag)?.map_or(0..=n - 1, |t| t.from..=t.to.min(n - 1)))
}

pub fn build(sprite: &Sprite, opts: &SheetOptions, tag: Option<&str>) -> Result<Sheet, ExportError> {
    let scale = opts.scale.clamp(1, 16);
    let (fw, fh) = (sprite.width() * scale, sprite.height() * scale);
    let pad = opts.padding;
    // (frame index, trimmed image, source rect)
    let images: Vec<(usize, PixelBuffer, Rect)> = frame_range(sprite, tag)?
        .map(|i| {
            let f = &sprite.structure.frames[i];
            let img = transform::scale_nearest(&composite::composite_frame(sprite, f.id), scale);
            match opts.layout {
                Layout::Grid => (i, img.clone(), img.bounds()),
                Layout::Packed => {
                    let src = img.content_rect().unwrap_or(Rect::new(0, 0, 1, 1));
                    (i, PixelBuffer::from_pixels(src.w, src.h, img.copy_rect(src)).expect("rect inside image"), src)
                }
            }
        })
        .collect();

    let positions = match opts.layout {
        Layout::Grid => grid_positions(images.len(), opts.columns, fw + 2 * pad, fh + 2 * pad),
        Layout::Packed => shelf_pack(&images.iter().map(|(_, img, _)| (img.width() + 2 * pad, img.height() + 2 * pad)).collect::<Vec<_>>()),
    };
    let (w, h) = positions.iter().zip(&images).fold((1, 1), |(w, h), (&(x, y), (_, img, _))| (w.max(x + img.width() + 2 * pad), h.max(y + img.height() + 2 * pad)));
    let mut sheet = PixelBuffer::new(w, h);
    let mut frames = Vec::with_capacity(images.len());
    for ((x, y), (i, img, source)) in positions.into_iter().zip(images) {
        let rect = Rect::new(x + pad, y + pad, img.width(), img.height());
        sheet.write_rect(rect, img.pixels());
        frames.push(SheetFrame { frame: i, rect, source, duration_ms: sprite.structure.frames[i].duration_ms });
    }
    Ok(Sheet { image: sheet, frames, frame_w: fw, frame_h: fh })
}

fn grid_positions(n: usize, columns: u32, cw: u32, ch: u32) -> Vec<(u32, u32)> {
    let cols = if columns == 0 { (n as f64).sqrt().ceil().max(1.0) as u32 } else { columns };
    (0..n as u32).map(|i| ((i % cols) * cw, (i / cols) * ch)).collect()
}

/// Shelf packing: tallest first, rows up to a width near the square root of the total area.
fn shelf_pack(sizes: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let area: u64 = sizes.iter().map(|&(w, h)| w as u64 * h as u64).sum();
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    let limit = ((area as f64).sqrt().ceil() as u32).max(widest);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));
    let mut out = vec![(0, 0); sizes.len()];
    let (mut x, mut y, mut row_h) = (0, 0, 0);
    for i in order {
        let (w, h) = sizes[i];
        if x > 0 && x + w > limit {
            (x, y, row_h) = (0, y + row_h, 0);
        }
        out[i] = (x, y);
        x += w;
        row_h = row_h.max(h);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::sprite;

    #[test]
    fn grid_places_frames_in_cells_with_padding_and_scale() {
        let s = build(&sprite(), &SheetOptions { layout: Layout::Grid, columns: 3, padding: 1, scale: 2 }, None).unwrap();
        assert_eq!((s.image.width(), s.image.height()), (3 * 10, 10));
        assert_eq!(s.frames[1].rect, Rect::new(11, 1, 8, 8));
        // Frame 1's dot is at (1,1) scaled ×2, inside its cell.
        assert_eq!(s.image.get(11 + 2, 1 + 2), Some(gp_core::Rgba::BLACK));
        assert_eq!(s.frames[2].duration_ms, 200);
    }

    #[test]
    fn packed_trims_to_content() {
        let s = build(&sprite(), &SheetOptions { layout: Layout::Packed, ..Default::default() }, None).unwrap();
        assert!(s.frames.iter().all(|f| (f.rect.w, f.rect.h) == (1, 1)));
        assert_eq!(s.frames[2].source, Rect::new(2, 1, 1, 1));
        assert_eq!((s.frame_w, s.frame_h), (4, 4));
    }

    #[test]
    fn tag_limits_frames() {
        let s = build(&sprite(), &SheetOptions::default(), Some("walk")).unwrap();
        assert_eq!(s.frames.iter().map(|f| f.frame).collect::<Vec<_>>(), [0, 1]);
    }
}
