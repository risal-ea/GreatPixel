//! Tilesets and tilemaps. Tile pixels live in the sprite's pixel store (so undo and saving work
//! like any cel); a tilemap cel is a grid of tile references.

use crate::{
    buffer::PixelBuffer,
    color::Rgba,
    sprite::{CelDataId, TilesetId},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tileset {
    pub id: TilesetId,
    pub name: String,
    pub tile_w: u32,
    pub tile_h: u32,
    /// Pixel data of each tile, by tile index.
    pub tiles: Vec<CelDataId>,
}

/// One tilemap cel: `cells[row * cols + col]` is 0 for empty, or tile index + 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileGrid {
    pub cols: u32,
    pub rows: u32,
    pub cells: Vec<u32>,
}

impl TileGrid {
    pub fn new(cols: u32, rows: u32) -> Self {
        Self { cols, rows, cells: vec![0; (cols * rows) as usize] }
    }

    /// Grid covering a `w`×`h` canvas with `tw`×`th` tiles (partial tiles at the edges count).
    pub fn for_canvas(w: u32, h: u32, tw: u32, th: u32) -> Self {
        Self::new(w.div_ceil(tw.max(1)), h.div_ceil(th.max(1)))
    }

    pub fn index(&self, col: u32, row: u32) -> Option<usize> {
        (col < self.cols && row < self.rows).then(|| (row * self.cols + col) as usize)
    }

    pub fn get(&self, col: u32, row: u32) -> Option<u32> {
        self.index(col, row).and_then(|i| self.cells[i].checked_sub(1))
    }

    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|&c| c == 0)
    }

    /// Cells 4-connected to (col, row) holding the same tile (or the same emptiness).
    pub fn flood(&self, col: u32, row: u32) -> Vec<(u32, u32)> {
        let Some(start) = self.index(col, row) else { return Vec::new() };
        let target = self.cells[start];
        let mut seen = vec![false; self.cells.len()];
        let (mut stack, mut out) = (vec![(col, row)], Vec::new());
        while let Some((c, r)) = stack.pop() {
            let Some(i) = self.index(c, r) else { continue };
            if seen[i] || self.cells[i] != target {
                continue;
            }
            seen[i] = true;
            out.push((c, r));
            stack.push((c + 1, r));
            stack.push((c, r + 1));
            if c > 0 {
                stack.push((c - 1, r));
            }
            if r > 0 {
                stack.push((c, r - 1));
            }
        }
        out
    }

    /// Draws the map into a `w`×`h` buffer. `tile` resolves a tile index to its pixels.
    pub fn render<'a>(&self, w: u32, h: u32, tw: u32, th: u32, tile: impl Fn(u32) -> Option<&'a PixelBuffer>) -> PixelBuffer {
        let mut out = PixelBuffer::new(w, h);
        for row in 0..self.rows {
            for col in 0..self.cols {
                let Some(t) = self.get(col, row).and_then(&tile) else { continue };
                let (ox, oy) = ((col * tw) as i32, (row * th) as i32);
                for y in 0..t.height() as i32 {
                    for x in 0..t.width() as i32 {
                        if let Some(c) = t.get(x, y).filter(|c| !c.is_transparent()) {
                            out.set(ox + x, oy + y, c);
                        }
                    }
                }
            }
        }
        out
    }

    /// The pixel at (x, y) without rendering the whole map.
    pub fn pixel<'a>(&self, x: i32, y: i32, tw: u32, th: u32, tile: impl Fn(u32) -> Option<&'a PixelBuffer>) -> Option<Rgba> {
        if x < 0 || y < 0 {
            return None;
        }
        let (col, row) = (x as u32 / tw.max(1), y as u32 / th.max(1));
        let t = self.get(col, row).and_then(tile)?;
        t.get(x - (col * tw) as i32, y - (row * th) as i32)
    }
}

/// Which sides get a border, as used for the 3×3 terrain set: TL, T, TR, L, C, R, BL, B, BR.
pub const EDGE_LAYOUT: [[bool; 4]; 9] = [
    // [top, right, bottom, left]
    [true, false, false, true],
    [true, false, false, false],
    [true, true, false, false],
    [false, false, false, true],
    [false, false, false, false],
    [false, true, false, false],
    [false, false, true, true],
    [false, false, true, false],
    [false, true, true, false],
];

/// `base` with a 1px border of `color` on the chosen sides.
pub fn edge_variant(base: &PixelBuffer, sides: [bool; 4], color: Rgba) -> PixelBuffer {
    let mut out = base.clone();
    let (w, h) = (base.width() as i32, base.height() as i32);
    let [top, right, bottom, left] = sides;
    for x in 0..w {
        if top {
            out.set(x, 0, color);
        }
        if bottom {
            out.set(x, h - 1, color);
        }
    }
    for y in 0..h {
        if left {
            out.set(0, y, color);
        }
        if right {
            out.set(w - 1, y, color);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_covers_partial_tiles_and_renders() {
        let mut g = TileGrid::for_canvas(10, 8, 4, 4);
        assert_eq!((g.cols, g.rows), (3, 2));
        let i = g.index(2, 1).unwrap();
        g.cells[i] = 1;
        let tile = PixelBuffer::filled(4, 4, Rgba::BLACK);
        let img = g.render(10, 8, 4, 4, |i| (i == 0).then_some(&tile));
        assert_eq!(img.get(8, 4), Some(Rgba::BLACK));
        assert_eq!(img.get(9, 7), Some(Rgba::BLACK), "clipped at the canvas edge");
        assert_eq!(img.get(0, 0), Some(Rgba::TRANSPARENT));
        assert_eq!(g.pixel(9, 7, 4, 4, |i| (i == 0).then_some(&tile)), Some(Rgba::BLACK));
        assert_eq!(g.get(0, 0), None);
    }

    #[test]
    fn flood_stays_in_region() {
        let mut g = TileGrid::new(3, 3);
        for (c, r) in [(1, 0), (1, 1), (1, 2)] {
            let i = g.index(c, r).unwrap();
            g.cells[i] = 1;
        }
        assert_eq!(g.flood(0, 0).len(), 3, "left column only: the wall blocks it");
        assert_eq!(g.flood(1, 1).len(), 3);
    }

    #[test]
    fn edge_variants_border_the_right_sides() {
        let base = PixelBuffer::new(4, 4);
        let tl = edge_variant(&base, EDGE_LAYOUT[0], Rgba::WHITE);
        assert_eq!(tl.get(0, 3), Some(Rgba::WHITE));
        assert_eq!(tl.get(3, 0), Some(Rgba::WHITE));
        assert_eq!(tl.get(3, 3), Some(Rgba::TRANSPARENT));
        assert_eq!(edge_variant(&base, EDGE_LAYOUT[4], Rgba::WHITE), base, "center has no border");
    }
}
