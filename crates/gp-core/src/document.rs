use crate::{
    buffer::{PixelBuffer, Rect},
    color::Rgba,
    history::{Change, Entry, History, Owner, PixelPatch, TilePatch},
    palette::Palette,
    sprite::{CelDataId, Frame, FrameId, Layer, LayerId, LayerKind, Sprite, Structure, Tag, TilesetId},
    tiles::{EDGE_LAYOUT, TileGrid, Tileset, edge_variant},
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EditError {
    #[error("no such layer")]
    NoSuchLayer,
    #[error("no such frame")]
    NoSuchFrame,
    #[error("layer \"{0}\" is locked")]
    LayerLocked(String),
    #[error("{0}")]
    Invalid(String),
}

pub type EditResult<T> = Result<T, EditError>;

/// What [`Document::revert_owner`] could undo.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RevertReport {
    pub pixels: usize,
    pub structural: usize,
    /// Structural changes kept because someone else changed the structure afterwards.
    pub skipped: usize,
}

/// A sprite plus its undo history. Every mutation goes through here so it is undoable
/// and attributed to an [`Owner`].
#[derive(Debug)]
pub struct Document {
    pub sprite: Sprite,
    pub history: History,
    revision: u64,
    saved_revision: u64,
}

impl Document {
    pub fn new(width: u32, height: u32) -> Self {
        Self::from_sprite(Sprite::new(width, height))
    }

    pub fn from_sprite(sprite: Sprite) -> Self {
        Self { sprite, history: History::default(), revision: 0, saved_revision: 0 }
    }

    pub fn structure(&self) -> &Structure {
        &self.sprite.structure
    }

    /// Increments on every change; use it to invalidate render caches.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_modified(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn begin(&mut self, owner: Owner, label: &str) {
        self.history.begin(owner, label);
    }

    pub fn commit(&mut self) {
        self.history.commit();
    }

    // ---------- lookups ----------

    pub fn frame_id(&self, index: usize) -> EditResult<FrameId> {
        self.structure().frames.get(index).map(|f| f.id).ok_or(EditError::NoSuchFrame)
    }

    pub fn layer(&self, id: LayerId) -> EditResult<&Layer> {
        self.structure().layer(id).ok_or(EditError::NoSuchLayer)
    }

    fn check_editable(&self, layer: LayerId) -> EditResult<()> {
        let l = self.layer(layer)?;
        if l.locked {
            return Err(EditError::LayerLocked(l.name.clone()));
        }
        Ok(())
    }

    /// Returns the cel's data id, creating an empty cel first if the slot is empty.
    fn ensure_cel(&mut self, owner: Owner, layer: LayerId, frame: FrameId) -> EditResult<CelDataId> {
        self.check_editable(layer)?;
        if self.structure().layer_tileset(layer).is_some() {
            return Err(EditError::Invalid("this is a tilemap layer: place tiles instead of painting pixels".into()));
        }
        if self.structure().frame_index(frame).is_none() {
            return Err(EditError::NoSuchFrame);
        }
        if let Some(c) = self.structure().cel(layer, frame) {
            return Ok(c.data);
        }
        self.edit_structure(owner, "New cel", |s| {
            let data = s.add_data(PixelBuffer::new(s.width(), s.height()));
            s.structure.set_cel(layer, frame, data);
            Ok(data)
        })
    }

    // ---------- pixel edits ----------

    /// Paints `pts` with one color. Out-of-canvas points are ignored. Returns the changed area.
    pub fn paint(&mut self, owner: Owner, layer: LayerId, frame: FrameId, pts: &[(i32, i32)], color: Rgba) -> EditResult<Option<Rect>> {
        let px: Vec<_> = pts.iter().map(|&(x, y)| (x, y, color)).collect();
        self.paint_colors(owner, layer, frame, &px)
    }

    /// Paints individual colored pixels.
    pub fn paint_colors(&mut self, owner: Owner, layer: LayerId, frame: FrameId, px: &[(i32, i32, Rgba)]) -> EditResult<Option<Rect>> {
        self.history.begin(owner, "Paint");
        let r = self.paint_colors_inner(owner, layer, frame, px);
        self.history.commit();
        r
    }

    fn paint_colors_inner(&mut self, owner: Owner, layer: LayerId, frame: FrameId, px: &[(i32, i32, Rgba)]) -> EditResult<Option<Rect>> {
        let (w, h) = (self.sprite.width(), self.sprite.height());
        let mut rect: Option<Rect> = None;
        for &(x, y, _) in px {
            if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                let r = Rect::new(x as u32, y as u32, 1, 1);
                rect = Some(rect.map_or(r, |a| a.union(&r)));
            }
        }
        let Some(rect) = rect else { return Ok(None) };
        let data = self.ensure_cel(owner, layer, frame)?;
        let buf = self.sprite.cel_data.get_mut(&data).expect("cel data exists");
        let before = buf.copy_rect(rect);
        for &(x, y, c) in px {
            buf.set(x, y, c);
        }
        let after = buf.copy_rect(rect);
        if before == after {
            return Ok(None);
        }
        self.history.record(owner, "Paint", Change::Pixels(PixelPatch { data, rect, before, after }));
        self.touch();
        Ok(Some(rect))
    }

    /// Replaces a cel's pixels with `new` (same canvas size), recording only the changed area.
    pub fn set_cel_pixels(&mut self, owner: Owner, label: &str, layer: LayerId, frame: FrameId, new: &PixelBuffer) -> EditResult<Option<Rect>> {
        self.history.begin(owner, label);
        let r = self.set_cel_pixels_inner(owner, label, layer, frame, new);
        self.history.commit();
        r
    }

    fn set_cel_pixels_inner(&mut self, owner: Owner, label: &str, layer: LayerId, frame: FrameId, new: &PixelBuffer) -> EditResult<Option<Rect>> {
        if (new.width(), new.height()) != (self.sprite.width(), self.sprite.height()) {
            return Err(EditError::Invalid("buffer size does not match canvas".into()));
        }
        let data = self.ensure_cel(owner, layer, frame)?;
        self.patch_data(owner, label, data, new)
    }

    /// Replaces a pixel block with `new` (same size), recording only the changed area.
    fn patch_data(&mut self, owner: Owner, label: &str, data: CelDataId, new: &PixelBuffer) -> EditResult<Option<Rect>> {
        let buf = self.sprite.cel_data.get_mut(&data).ok_or_else(|| EditError::Invalid("missing pixel data".into()))?;
        if (buf.width(), buf.height()) != (new.width(), new.height()) {
            return Err(EditError::Invalid("buffer size does not match".into()));
        }
        let Some(rect) = buf.diff_rect(new) else { return Ok(None) };
        let before = buf.copy_rect(rect);
        let after = new.copy_rect(rect);
        buf.write_rect(rect, &after);
        self.history.record(owner, label, Change::Pixels(PixelPatch { data, rect, before, after }));
        self.touch();
        Ok(Some(rect))
    }

    /// Runs a transform over a cel (optionally limited to `region`).
    pub fn transform_cel(
        &mut self,
        owner: Owner,
        label: &str,
        layer: LayerId,
        frame: FrameId,
        region: Option<Rect>,
        op: impl Fn(&PixelBuffer) -> PixelBuffer,
    ) -> EditResult<Option<Rect>> {
        self.check_editable(layer)?;
        let Some(cur) = self.sprite.cel_buffer(layer, frame) else { return Ok(None) };
        let new = match region {
            Some(r) => crate::transform::apply_in_rect(cur, r, op),
            None => op(cur),
        };
        self.set_cel_pixels(owner, label, layer, frame, &new)
    }

    // ---------- structural edits ----------

    /// Snapshots the structure around `f` and records the change. Visibility toggles are not undoable,
    /// so they are carried across snapshots.
    pub fn edit_structure<R>(&mut self, owner: Owner, label: &str, f: impl FnOnce(&mut Sprite) -> EditResult<R>) -> EditResult<R> {
        let before = self.sprite.structure.clone();
        let r = f(&mut self.sprite);
        if r.is_err() {
            self.sprite.structure = before;
            return r;
        }
        if self.sprite.structure != before {
            let after = self.sprite.structure.clone();
            self.history.record(owner, label, Change::Structure { before: Box::new(before), after: Box::new(after) });
            self.touch();
        }
        r
    }

    pub fn add_layer(&mut self, owner: Owner, name: &str, above: Option<LayerId>) -> EditResult<LayerId> {
        self.edit_structure(owner, "Add layer", |s| {
            let id = LayerId(s.alloc_id());
            let st = &mut s.structure;
            let idx = above.and_then(|a| st.layer_index(a)).map_or(st.layers.len(), |i| i + 1);
            st.layers.insert(idx, Layer::new(id, name));
            Ok(id)
        })
    }

    pub fn remove_layer(&mut self, owner: Owner, id: LayerId) -> EditResult<()> {
        self.edit_structure(owner, "Delete layer", |s| {
            let st = &mut s.structure;
            if st.layers.len() <= 1 {
                return Err(EditError::Invalid("a sprite needs at least one layer".into()));
            }
            let i = st.layer_index(id).ok_or(EditError::NoSuchLayer)?;
            st.layers.remove(i);
            st.cels.retain(|c| c.layer != id);
            Ok(())
        })
    }

    pub fn duplicate_layer(&mut self, owner: Owner, id: LayerId) -> EditResult<LayerId> {
        self.edit_structure(owner, "Duplicate layer", |s| {
            let src = s.structure.layer(id).ok_or(EditError::NoSuchLayer)?.clone();
            let new_id = LayerId(s.alloc_id());
            let cels: Vec<_> = s.structure.cels.iter().filter(|c| c.layer == id).copied().collect();
            for c in cels {
                if let Some(data) = s.duplicate_data(c.data) {
                    s.structure.set_cel(new_id, c.frame, data);
                }
            }
            let idx = s.structure.layer_index(id).unwrap() + 1;
            s.structure.layers.insert(idx, Layer { id: new_id, name: format!("{} copy", src.name), ..src });
            Ok(new_id)
        })
    }

    pub fn move_layer(&mut self, owner: Owner, id: LayerId, to_index: usize) -> EditResult<()> {
        self.edit_structure(owner, "Move layer", |s| {
            let st = &mut s.structure;
            let i = st.layer_index(id).ok_or(EditError::NoSuchLayer)?;
            let l = st.layers.remove(i);
            st.layers.insert(to_index.min(st.layers.len()), l);
            Ok(())
        })
    }

    /// Renames, re-opacities or (un)locks a layer.
    pub fn update_layer(&mut self, owner: Owner, id: LayerId, f: impl FnOnce(&mut Layer)) -> EditResult<()> {
        self.edit_structure(owner, "Layer properties", |s| {
            f(s.structure.layer_mut(id).ok_or(EditError::NoSuchLayer)?);
            Ok(())
        })
    }

    /// Visibility is a view setting: not undoable, but saved with the file.
    pub fn set_layer_visible(&mut self, id: LayerId, visible: bool) {
        if let Some(l) = self.sprite.structure.layer_mut(id) {
            l.visible = visible;
            self.touch();
        }
    }

    /// Inserts a frame after `after_index`. With `copy`, the source frame's cels are duplicated.
    pub fn add_frame(&mut self, owner: Owner, after_index: usize, copy: bool) -> EditResult<FrameId> {
        let src = self.structure().frames.get(after_index).cloned().ok_or(EditError::NoSuchFrame)?;
        let label = if copy { "Duplicate frame" } else { "New frame" };
        self.begin(owner, label);
        let result = self.insert_frames(owner, label, after_index + 1, src.duration_ms, vec![Vec::new()]).and_then(|ids| {
            let id = ids[0];
            if copy {
                // Independent copies of every cel (pixels and tilemaps).
                self.edit_structure(owner, label, |s| {
                    let cels: Vec<_> = s.structure.cels.iter().filter(|c| c.frame == src.id).copied().collect();
                    for c in cels {
                        if let Some(data) = s.duplicate_data(c.data) {
                            s.structure.set_cel(c.layer, id, data);
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(id)
        });
        self.commit();
        result
    }

    /// Inserts frames at index `at` (existing frames from `at` shift right). Each entry lists the
    /// cels of one new frame. Tags spanning the insertion point grow; later tags shift.
    pub fn insert_frames(
        &mut self,
        owner: Owner,
        label: &str,
        at: usize,
        duration_ms: u32,
        frames: Vec<Vec<(LayerId, PixelBuffer)>>,
    ) -> EditResult<Vec<FrameId>> {
        self.edit_structure(owner, label, |s| {
            if at > s.structure.frames.len() {
                return Err(EditError::NoSuchFrame);
            }
            // Tilemaps are usually static scenery: new frames link to the neighbouring frame's map.
            let neighbour = if at > 0 { s.structure.frames.get(at - 1) } else { s.structure.frames.first() }.map(|f| f.id);
            let held: Vec<(LayerId, CelDataId)> = s
                .structure
                .layers
                .iter()
                .filter(|l| matches!(l.kind, LayerKind::Tilemap { .. }))
                .filter_map(|l| Some((l.id, s.structure.cel(l.id, neighbour?)?.data)))
                .collect();
            let mut ids = Vec::with_capacity(frames.len());
            for (offset, cels) in frames.into_iter().enumerate() {
                let id = FrameId(s.alloc_id());
                s.structure.frames.insert(at + offset, Frame { id, duration_ms });
                for &(layer, data) in &held {
                    s.structure.set_cel(layer, id, data);
                }
                for (layer, buf) in cels {
                    if s.structure.layer(layer).is_none() {
                        return Err(EditError::NoSuchLayer);
                    }
                    let data = s.add_data(buf);
                    s.structure.set_cel(layer, id, data);
                }
                ids.push(id);
            }
            let n = ids.len();
            for t in &mut s.structure.tags {
                if at <= t.from {
                    t.from += n;
                    t.to += n;
                } else if at <= t.to {
                    t.to += n;
                }
            }
            Ok(ids)
        })
    }

    pub fn remove_frame(&mut self, owner: Owner, index: usize) -> EditResult<()> {
        self.edit_structure(owner, "Delete frame", |s| {
            let st = &mut s.structure;
            if st.frames.len() <= 1 {
                return Err(EditError::Invalid("a sprite needs at least one frame".into()));
            }
            let f = st.frames.get(index).ok_or(EditError::NoSuchFrame)?.id;
            st.frames.remove(index);
            st.cels.retain(|c| c.frame != f);
            st.tags.retain_mut(|t| {
                if index < t.from {
                    t.from -= 1;
                    t.to -= 1;
                } else if index <= t.to {
                    if t.from == t.to {
                        return false;
                    }
                    t.to -= 1;
                }
                true
            });
            Ok(())
        })
    }

    pub fn move_frame(&mut self, owner: Owner, from: usize, to: usize) -> EditResult<()> {
        self.edit_structure(owner, "Move frame", |s| {
            let st = &mut s.structure;
            if from >= st.frames.len() {
                return Err(EditError::NoSuchFrame);
            }
            let f = st.frames.remove(from);
            st.frames.insert(to.min(st.frames.len()), f);
            Ok(())
        })
    }

    pub fn set_frame_duration(&mut self, owner: Owner, index: usize, ms: u32) -> EditResult<()> {
        self.edit_structure(owner, "Frame duration", |s| {
            let f = s.structure.frames.get_mut(index).ok_or(EditError::NoSuchFrame)?;
            f.duration_ms = ms.clamp(1, 60_000);
            Ok(())
        })
    }

    /// Links the cel at (`layer`, `to`) to the same pixels as (`layer`, `from`).
    pub fn link_cel(&mut self, owner: Owner, layer: LayerId, from: FrameId, to: FrameId) -> EditResult<()> {
        self.edit_structure(owner, "Link cel", |s| {
            let data = s.structure.cel(layer, from).ok_or(EditError::Invalid("source cel is empty".into()))?.data;
            s.structure.set_cel(layer, to, data);
            Ok(())
        })
    }

    pub fn clear_cel(&mut self, owner: Owner, layer: LayerId, frame: FrameId) -> EditResult<()> {
        self.check_editable(layer)?;
        self.edit_structure(owner, "Clear cel", |s| {
            s.structure.remove_cel(layer, frame);
            Ok(())
        })
    }

    pub fn add_tag(&mut self, owner: Owner, tag: Tag) -> EditResult<()> {
        self.edit_structure(owner, "Add tag", |s| {
            let n = s.structure.frames.len();
            if tag.from > tag.to || tag.to >= n {
                return Err(EditError::Invalid(format!("tag range {}..={} is outside 0..{n}", tag.from, tag.to)));
            }
            if tag.name.trim().is_empty() {
                return Err(EditError::Invalid("tag name is empty".into()));
            }
            s.structure.tags.retain(|t| t.name != tag.name);
            s.structure.tags.push(tag);
            Ok(())
        })
    }

    /// Edits a tag in place (rename, direction, range). Range changes are validated.
    pub fn update_tag(&mut self, owner: Owner, name: &str, f: impl FnOnce(&mut Tag)) -> EditResult<()> {
        self.edit_structure(owner, "Tag properties", |s| {
            let n = s.structure.frames.len();
            let t = s.structure.tags.iter_mut().find(|t| t.name == name).ok_or_else(|| EditError::Invalid(format!("no tag named {name}")))?;
            f(t);
            if t.from > t.to || t.to >= n || t.name.trim().is_empty() {
                return Err(EditError::Invalid("invalid tag".into()));
            }
            Ok(())
        })
    }

    pub fn remove_tag(&mut self, owner: Owner, name: &str) -> EditResult<()> {
        self.edit_structure(owner, "Delete tag", |s| {
            s.structure.tags.retain(|t| t.name != name);
            Ok(())
        })
    }

    pub fn set_palette(&mut self, owner: Owner, palette: Palette) -> EditResult<()> {
        self.edit_structure(owner, "Palette", |s| {
            s.structure.palette = palette;
            Ok(())
        })
    }

    // ---------- tiles ----------

    pub fn add_tileset(&mut self, owner: Owner, name: &str, tile_w: u32, tile_h: u32) -> EditResult<TilesetId> {
        if tile_w == 0 || tile_h == 0 || tile_w > 512 || tile_h > 512 {
            return Err(EditError::Invalid("tile size must be 1–512 px".into()));
        }
        self.edit_structure(owner, "New tileset", |s| {
            let id = TilesetId(s.alloc_id());
            s.structure.tilesets.push(Tileset { id, name: name.to_owned(), tile_w, tile_h, tiles: Vec::new() });
            Ok(id)
        })
    }

    fn tileset_or_err(&self, id: TilesetId) -> EditResult<&Tileset> {
        self.structure().tileset(id).ok_or_else(|| EditError::Invalid("no such tileset".into()))
    }

    /// Appends tiles (each exactly tile-sized); returns their indices.
    pub fn add_tiles(&mut self, owner: Owner, tileset: TilesetId, tiles: Vec<PixelBuffer>) -> EditResult<Vec<u32>> {
        let ts = self.tileset_or_err(tileset)?;
        let (tw, th) = (ts.tile_w, ts.tile_h);
        if let Some(t) = tiles.iter().find(|t| (t.width(), t.height()) != (tw, th)) {
            return Err(EditError::Invalid(format!("tile is {}×{}, tileset uses {tw}×{th}", t.width(), t.height())));
        }
        self.edit_structure(owner, "Add tile", |s| {
            let mut indices = Vec::with_capacity(tiles.len());
            for t in tiles {
                let data = s.add_data(t);
                let ts = s.structure.tileset_mut(tileset).expect("checked above");
                indices.push(ts.tiles.len() as u32);
                ts.tiles.push(data);
            }
            Ok(indices)
        })
    }

    /// Redraws an existing tile; every map using it updates.
    pub fn set_tile_pixels(&mut self, owner: Owner, tileset: TilesetId, index: u32, new: &PixelBuffer) -> EditResult<()> {
        let data = *self.tileset_or_err(tileset)?.tiles.get(index as usize).ok_or_else(|| EditError::Invalid(format!("no tile {index}")))?;
        self.history.begin(owner, "Edit tile");
        let r = self.patch_data(owner, "Edit tile", data, new);
        self.history.commit();
        r.map(|_| ())
    }

    /// Adds the 3×3 terrain set (corners, edges, center) made from tile `base` with a 1px border.
    pub fn add_edge_variants(&mut self, owner: Owner, tileset: TilesetId, base: u32, color: Rgba) -> EditResult<Vec<u32>> {
        let ts = self.tileset_or_err(tileset)?;
        let base = self.sprite.tile(ts, base).cloned().ok_or_else(|| EditError::Invalid(format!("no tile {base}")))?;
        let variants = EDGE_LAYOUT.iter().map(|&sides| edge_variant(&base, sides, color)).collect();
        self.add_tiles(owner, tileset, variants)
    }

    pub fn add_tilemap_layer(&mut self, owner: Owner, name: &str, tileset: TilesetId, above: Option<LayerId>) -> EditResult<LayerId> {
        self.tileset_or_err(tileset)?;
        self.edit_structure(owner, "New tilemap layer", |s| {
            let id = LayerId(s.alloc_id());
            let st = &mut s.structure;
            let idx = above.and_then(|a| st.layer_index(a)).map_or(st.layers.len(), |i| i + 1);
            st.layers.insert(idx, Layer { kind: LayerKind::Tilemap { tileset }, ..Layer::new(id, name) });
            Ok(id)
        })
    }

    /// Places (`Some(tile)`) or clears (`None`) tiles at grid cells. Out-of-grid cells are ignored.
    /// Returns how many cells changed.
    pub fn set_tiles(&mut self, owner: Owner, layer: LayerId, frame: FrameId, cells: &[(u32, u32, Option<u32>)]) -> EditResult<usize> {
        self.check_editable(layer)?;
        let ts = self.structure().layer_tileset(layer).ok_or_else(|| EditError::Invalid("not a tilemap layer".into()))?;
        let (tw, th, count) = (ts.tile_w, ts.tile_h, ts.tiles.len() as u32);
        if let Some(t) = cells.iter().filter_map(|c| c.2).find(|&t| t >= count) {
            return Err(EditError::Invalid(format!("tileset has no tile {t} (it has {count})")));
        }
        if self.structure().frame_index(frame).is_none() {
            return Err(EditError::NoSuchFrame);
        }
        self.history.begin(owner, "Place tiles");
        let data = match self.structure().cel(layer, frame) {
            Some(c) => c.data,
            None => {
                let (w, h) = (self.sprite.width(), self.sprite.height());
                self.edit_structure(owner, "New tilemap cel", |s| {
                    let id = CelDataId(s.alloc_id());
                    s.tile_data.insert(id, TileGrid::for_canvas(w, h, tw, th));
                    s.structure.set_cel(layer, frame, id);
                    Ok(id)
                })?
            }
        };
        let grid = self.sprite.tile_data.get_mut(&data).expect("tile cel exists");
        let mut patch = Vec::new();
        for &(col, row, tile) in cells {
            let Some(i) = grid.index(col, row) else { continue };
            let next = tile.map_or(0, |t| t + 1);
            if grid.cells[i] != next {
                patch.push((i, grid.cells[i], next));
                grid.cells[i] = next;
            }
        }
        let n = patch.len();
        if n > 0 {
            self.history.record(owner, "Place tiles", Change::Tiles(TilePatch { data, cells: patch }));
            self.touch();
        }
        self.history.commit();
        Ok(n)
    }

    // ---------- owner-scoped undo ----------

    /// Undoes everything `target` did (e.g. one agent session) as a single new history entry by `by`,
    /// without discarding later edits by others: a pixel is restored only if it still holds what
    /// `target` wrote, and a structural change is restored only if nobody changed the structure since.
    pub fn revert_owner(&mut self, target: Owner, by: Owner, label: &str) -> RevertReport {
        let entries: Vec<Entry> = self.history.entries().to_vec();
        let mut report = RevertReport::default();
        // Once a structural change must stay, older snapshots can't be restored without undoing it.
        let mut structure_pinned = false;
        // Pixel blocks others edited later; a structural change that created them must stay.
        let mut touched_by_others = std::collections::HashSet::new();
        self.history.begin(by, label);
        for (mine, change) in entries.iter().rev().flat_map(|e| e.changes.iter().rev().map(move |c| (e.owner == target, c))) {
            match (mine, change) {
                (false, Change::Structure { .. }) => structure_pinned = true,
                (false, Change::Pixels(PixelPatch { data, .. }) | Change::Tiles(TilePatch { data, .. })) => {
                    touched_by_others.insert(*data);
                }
                (true, Change::Structure { before, after }) => {
                    let created_and_touched =
                        after.cels.iter().any(|c| touched_by_others.contains(&c.data) && !before.cels.iter().any(|b| b.data == c.data));
                    if structure_pinned || created_and_touched {
                        structure_pinned = true;
                        report.skipped += 1;
                        continue;
                    }
                    let current = self.sprite.structure.clone();
                    self.sprite.structure = with_visibility_of(before, &current);
                    let after = Box::new(self.sprite.structure.clone());
                    self.history.record(by, label, Change::Structure { before: Box::new(current), after });
                    report.structural += 1;
                }
                (true, Change::Pixels(p)) => {
                    let Some(buf) = self.sprite.cel_data.get_mut(&p.data) else { continue };
                    let current = buf.copy_rect(p.rect);
                    let restored: Vec<Rgba> =
                        current.iter().zip(&p.after).zip(&p.before).map(|((&c, &a), &b)| if c == a { b } else { c }).collect();
                    let n = current.iter().zip(&restored).filter(|(a, b)| a != b).count();
                    if n > 0 {
                        buf.write_rect(p.rect, &restored);
                        self.history.record(by, label, Change::Pixels(PixelPatch { data: p.data, rect: p.rect, before: current, after: restored }));
                        report.pixels += n;
                    }
                }
                (true, Change::Tiles(p)) => {
                    let Some(grid) = self.sprite.tile_data.get_mut(&p.data) else { continue };
                    let restored: Vec<(usize, u32, u32)> =
                        p.cells.iter().filter(|&&(i, _, after)| grid.cells[i] == after).map(|&(i, before, after)| (i, after, before)).collect();
                    for &(i, _, now) in &restored {
                        grid.cells[i] = now;
                    }
                    if !restored.is_empty() {
                        report.pixels += restored.len();
                        self.history.record(by, label, Change::Tiles(TilePatch { data: p.data, cells: restored }));
                    }
                }
            }
        }
        self.history.commit();
        self.touch();
        report
    }

    // ---------- undo / redo ----------

    pub fn undo(&mut self) -> Option<String> {
        let entry = self.history.pop_undo()?;
        self.apply(&entry, false);
        let label = entry.label.clone();
        self.history.push_redo(entry);
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let entry = self.history.pop_redo()?;
        self.apply(&entry, true);
        let label = entry.label.clone();
        self.history.push_undone_back(entry);
        Some(label)
    }

    fn apply(&mut self, entry: &Entry, forward: bool) {
        let changes: Box<dyn Iterator<Item = &Change>> =
            if forward { Box::new(entry.changes.iter()) } else { Box::new(entry.changes.iter().rev()) };
        for change in changes {
            match change {
                Change::Pixels(p) => {
                    if let Some(buf) = self.sprite.cel_data.get_mut(&p.data) {
                        buf.write_rect(p.rect, if forward { &p.after } else { &p.before });
                    }
                }
                Change::Tiles(p) => {
                    if let Some(grid) = self.sprite.tile_data.get_mut(&p.data) {
                        for &(i, before, after) in &p.cells {
                            grid.cells[i] = if forward { after } else { before };
                        }
                    }
                }
                Change::Structure { before, after } => {
                    let next = if forward { after } else { before };
                    self.sprite.structure = with_visibility_of(next, &self.sprite.structure);
                }
            }
        }
        self.touch();
    }
}

/// `next`, but with layer visibility taken from `current` (visibility is a view setting, not undoable).
fn with_visibility_of(next: &Structure, current: &Structure) -> Structure {
    let mut s = next.clone();
    for l in &mut s.layers {
        if let Some(cur) = current.layer(l.id) {
            l.visible = cur.visible;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprite::TagDirection;

    fn doc() -> (Document, LayerId, FrameId) {
        let d = Document::new(8, 8);
        let l = d.structure().layers[0].id;
        let f = d.structure().frames[0].id;
        (d, l, f)
    }

    #[test]
    fn paint_undo_redo() {
        let (mut d, l, f) = doc();
        d.begin(Owner::User, "Stroke");
        d.paint(Owner::User, l, f, &[(1, 1), (2, 2)], Rgba::BLACK).unwrap();
        d.paint(Owner::User, l, f, &[(3, 3)], Rgba::BLACK).unwrap();
        d.commit();
        assert_eq!(d.history.entries().len(), 1);
        assert_eq!(d.sprite.cel_buffer(l, f).unwrap().get(3, 3), Some(Rgba::BLACK));
        d.undo();
        // Undo removes the auto-created cel as well as the pixels.
        assert!(d.sprite.cel_buffer(l, f).is_none());
        d.redo();
        assert_eq!(d.sprite.cel_buffer(l, f).unwrap().get(2, 2), Some(Rgba::BLACK));
    }

    #[test]
    fn locked_layer_rejects_edits() {
        let (mut d, l, f) = doc();
        d.update_layer(Owner::User, l, |l| l.locked = true).unwrap();
        assert!(matches!(d.paint(Owner::User, l, f, &[(0, 0)], Rgba::BLACK), Err(EditError::LayerLocked(_))));
    }

    #[test]
    fn duplicate_frame_copies_pixels_independently() {
        let (mut d, l, f) = doc();
        d.paint(Owner::User, l, f, &[(0, 0)], Rgba::BLACK).unwrap();
        let f2 = d.add_frame(Owner::User, 0, true).unwrap();
        d.paint(Owner::User, l, f2, &[(1, 0)], Rgba::WHITE).unwrap();
        assert_eq!(d.sprite.cel_buffer(l, f).unwrap().get(1, 0), Some(Rgba::TRANSPARENT));
        assert_eq!(d.sprite.cel_buffer(l, f2).unwrap().get(0, 0), Some(Rgba::BLACK));
    }

    #[test]
    fn linked_cels_share_pixels() {
        let (mut d, l, f) = doc();
        d.paint(Owner::User, l, f, &[(0, 0)], Rgba::BLACK).unwrap();
        let f2 = d.add_frame(Owner::User, 0, false).unwrap();
        d.link_cel(Owner::User, l, f, f2).unwrap();
        d.paint(Owner::User, l, f2, &[(5, 5)], Rgba::WHITE).unwrap();
        assert_eq!(d.sprite.cel_buffer(l, f).unwrap().get(5, 5), Some(Rgba::WHITE));
    }

    #[test]
    fn tags_follow_frame_insert_and_delete() {
        let (mut d, _, _) = doc();
        d.add_frame(Owner::User, 0, false).unwrap();
        d.add_frame(Owner::User, 1, false).unwrap();
        let tag = Tag { name: "walk".into(), from: 1, to: 2, direction: TagDirection::Forward, color: Rgba::WHITE };
        d.add_tag(Owner::User, tag).unwrap();
        d.add_frame(Owner::User, 0, false).unwrap(); // inserted at 1, before the tag
        assert_eq!((d.structure().tags[0].from, d.structure().tags[0].to), (2, 3));
        d.remove_frame(Owner::User, 3).unwrap();
        assert_eq!((d.structure().tags[0].from, d.structure().tags[0].to), (2, 2));
        d.remove_frame(Owner::User, 2).unwrap();
        assert!(d.structure().tags.is_empty());
    }

    #[test]
    fn insert_frames_is_one_undo_step_and_grows_tags() {
        let (mut d, l, _) = doc();
        d.add_frame(Owner::User, 0, false).unwrap();
        let tag = Tag { name: "walk".into(), from: 0, to: 1, direction: TagDirection::Forward, color: Rgba::WHITE };
        d.add_tag(Owner::User, tag).unwrap();
        let bufs = vec![vec![(l, PixelBuffer::filled(8, 8, Rgba::BLACK))], vec![]];
        let ids = d.insert_frames(Owner::User, "In-between", 1, 80, bufs).unwrap();
        assert_eq!(d.structure().frames.len(), 4);
        assert_eq!(d.structure().frame_index(ids[0]), Some(1));
        assert_eq!(d.structure().tags[0].to, 3);
        assert_eq!(d.sprite.cel_buffer(l, ids[0]).unwrap().get(0, 0), Some(Rgba::BLACK));
        d.undo();
        assert_eq!(d.structure().frames.len(), 2);
    }

    #[test]
    fn update_tag_validates() {
        let (mut d, _, _) = doc();
        d.add_tag(Owner::User, Tag { name: "a".into(), from: 0, to: 0, direction: TagDirection::Forward, color: Rgba::WHITE }).unwrap();
        assert!(d.update_tag(Owner::User, "a", |t| t.to = 5).is_err());
        assert_eq!(d.structure().tags[0].to, 0);
        d.update_tag(Owner::User, "a", |t| t.direction = TagDirection::PingPong).unwrap();
        assert_eq!(d.structure().tags[0].direction, TagDirection::PingPong);
    }

    #[test]
    fn revert_owner_keeps_other_peoples_later_edits() {
        let (mut d, l, f) = doc();
        let agent = Owner::Agent(7);
        d.paint(agent, l, f, &[(0, 0), (1, 0)], Rgba::BLACK).unwrap();
        d.paint(Owner::User, l, f, &[(1, 0), (2, 0)], Rgba::WHITE).unwrap();
        let frame2 = d.add_frame(agent, 0, false).unwrap();
        let r = d.revert_owner(agent, Owner::User, "Undo agent");
        let b = d.sprite.cel_buffer(l, f).unwrap();
        assert_eq!(b.get(0, 0), Some(Rgba::TRANSPARENT), "agent pixel reverted");
        assert_eq!(b.get(1, 0), Some(Rgba::WHITE), "user overwrote it later: kept");
        assert_eq!(b.get(2, 0), Some(Rgba::WHITE));
        assert!(d.structure().frame_index(frame2).is_none(), "agent's frame removed");
        // The cel the agent created stays (the user painted into it); the agent's frame goes.
        assert_eq!((r.pixels, r.structural, r.skipped), (1, 1, 1));
        d.undo();
        assert!(d.structure().frame_index(frame2).is_some(), "the revert itself is one undoable step");
    }

    #[test]
    fn revert_owner_skips_structure_changed_by_others_later() {
        let (mut d, _, _) = doc();
        let agent = Owner::Agent(1);
        let a = d.add_layer(agent, "agent layer", None).unwrap();
        let u = d.add_layer(Owner::User, "user layer", None).unwrap();
        let r = d.revert_owner(agent, Owner::User, "Undo agent");
        assert_eq!(r.skipped, 1);
        assert!(d.layer(a).is_ok() && d.layer(u).is_ok());
    }

    #[test]
    fn tiles_place_render_undo_and_follow_new_frames() {
        let (mut d, _, f) = doc();
        let ts = d.add_tileset(Owner::User, "ground", 4, 4).unwrap();
        let idx = d.add_tiles(Owner::User, ts, vec![PixelBuffer::filled(4, 4, Rgba::BLACK)]).unwrap();
        assert!(d.add_tiles(Owner::User, ts, vec![PixelBuffer::new(3, 3)]).is_err(), "wrong tile size");
        let map = d.add_tilemap_layer(Owner::User, "Map", ts, None).unwrap();
        assert_eq!(d.set_tiles(Owner::User, map, f, &[(1, 0, Some(idx[0])), (9, 9, Some(0))]).unwrap(), 1);
        assert!(d.set_tiles(Owner::User, map, f, &[(0, 0, Some(5))]).is_err(), "unknown tile");
        let img = crate::composite::composite_frame(&d.sprite, f);
        assert_eq!(img.get(4, 0), Some(Rgba::BLACK));
        assert_eq!(img.get(0, 0), Some(Rgba::TRANSPARENT));
        assert!(d.paint(Owner::User, map, f, &[(0, 0)], Rgba::WHITE).is_err(), "pixels can't be painted on a tilemap layer");

        // Editing the tile updates every placement.
        d.set_tile_pixels(Owner::User, ts, 0, &PixelBuffer::filled(4, 4, Rgba::WHITE)).unwrap();
        assert_eq!(crate::composite::composite_frame(&d.sprite, f).get(4, 0), Some(Rgba::WHITE));
        d.undo();
        assert_eq!(crate::composite::composite_frame(&d.sprite, f).get(4, 0), Some(Rgba::BLACK));

        // New frames hold the map; duplicated frames get an independent copy.
        let f2 = d.add_frame(Owner::User, 0, false).unwrap();
        assert_eq!(d.structure().cel(map, f2).map(|c| c.data), d.structure().cel(map, f).map(|c| c.data));
        let f3 = d.add_frame(Owner::User, 1, true).unwrap();
        d.set_tiles(Owner::User, map, f3, &[(1, 0, None)]).unwrap();
        assert_eq!(d.sprite.tile_grid(map, f).unwrap().get(1, 0), Some(0), "original untouched");
        d.undo();
        assert_eq!(d.sprite.tile_grid(map, f3).unwrap().get(1, 0), Some(0));
    }

    #[test]
    fn edge_variants_and_agent_tile_revert() {
        let (mut d, _, f) = doc();
        let ts = d.add_tileset(Owner::User, "t", 2, 2).unwrap();
        d.add_tiles(Owner::User, ts, vec![PixelBuffer::new(2, 2)]).unwrap();
        assert_eq!(d.add_edge_variants(Owner::User, ts, 0, Rgba::WHITE).unwrap(), (1..10).collect::<Vec<_>>());
        let map = d.add_tilemap_layer(Owner::User, "Map", ts, None).unwrap();
        d.set_tiles(Owner::User, map, f, &[(0, 0, Some(0))]).unwrap();
        d.set_tiles(Owner::Agent(3), map, f, &[(1, 0, Some(1)), (0, 0, Some(2))]).unwrap();
        d.set_tiles(Owner::User, map, f, &[(1, 0, Some(4))]).unwrap();
        d.revert_owner(Owner::Agent(3), Owner::User, "undo agent");
        let g = d.sprite.tile_grid(map, f).unwrap();
        assert_eq!(g.get(0, 0), Some(0), "agent tile reverted");
        assert_eq!(g.get(1, 0), Some(4), "user's later tile kept");
    }

    #[test]
    fn visibility_survives_undo() {
        let (mut d, l, _) = doc();
        d.add_layer(Owner::User, "B", None).unwrap();
        d.set_layer_visible(l, false);
        d.undo();
        assert!(!d.layer(l).unwrap().visible);
    }

    #[test]
    fn modified_flag() {
        let (mut d, l, f) = doc();
        assert!(!d.is_modified());
        d.paint(Owner::User, l, f, &[(0, 0)], Rgba::BLACK).unwrap();
        assert!(d.is_modified());
        d.mark_saved();
        assert!(!d.is_modified());
    }
}
