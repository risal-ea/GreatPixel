//! Application layer: commands that change only the document and editor state.
//! No widgets, no file dialogs — so every action here is testable and reusable by agents later.

use crate::{
    commands::Cmd,
    error::{AppError, Outcome},
    state::EditorState,
};
use gp_core::{Document, EditError, LayerId, Owner, Palette, PixelBuffer, Rect, Rgba, Tag, TagDirection, transform};
use gp_inbetween::TweenMode;

/// Tag colors cycle through this set (colorblind-friendly hues).
pub const TAG_COLORS: [Rgba; 6] = [
    Rgba::rgb(230, 159, 0),
    Rgba::rgb(86, 180, 233),
    Rgba::rgb(0, 158, 115),
    Rgba::rgb(240, 228, 66),
    Rgba::rgb(204, 121, 167),
    Rgba::rgb(213, 94, 0),
];

/// Runs `cmd` if it belongs to this layer; returns `None` for app-level commands (files, dialogs, theme).
pub fn apply(cmd: Cmd, doc: &mut Document, st: &mut EditorState) -> Option<Outcome> {
    if st.apply_view_cmd(cmd) {
        return Some(Ok(None));
    }
    match edit(cmd, doc, st) {
        Ok(Handled::No) => None,
        Ok(Handled::Yes(msg)) => Some(Ok(msg)),
        Err(e) => Some(Err(e)),
    }
}

enum Handled {
    No,
    /// Handled, with an optional status message.
    Yes(Option<String>),
}

const DONE: Handled = Handled::Yes(None);

fn edit(cmd: Cmd, doc: &mut Document, st: &mut EditorState) -> Result<Handled, AppError> {
    if let Some((label, op)) = pixel_effect(cmd, st) {
        effect(doc, st, label, op)?;
        return Ok(DONE);
    }
    let layer = st.active_layer;
    Ok(match cmd {
        Cmd::Undo => Handled::Yes(doc.undo().map(|l| {
            st.clamp_to(doc);
            format!("Undo {l}")
        })),
        Cmd::Redo => Handled::Yes(doc.redo().map(|l| {
            st.clamp_to(doc);
            format!("Redo {l}")
        })),
        Cmd::SelectAll => {
            st.selection = Some(Rect::new(0, 0, doc.sprite.width(), doc.sprite.height()));
            DONE
        }
        Cmd::ClearSelection if st.selection.is_none() => DONE,
        Cmd::AddLayer => {
            let name = format!("Layer {}", doc.structure().layers.len() + 1);
            st.active_layer = doc.add_layer(Owner::User, &name, Some(layer))?;
            DONE
        }
        Cmd::DuplicateLayer => {
            st.active_layer = doc.duplicate_layer(Owner::User, layer)?;
            DONE
        }
        Cmd::DeleteLayer => {
            doc.remove_layer(Owner::User, layer)?;
            st.clamp_to(doc);
            DONE
        }
        Cmd::LayerUp | Cmd::LayerDown => {
            let i = doc.structure().layer_index(layer).unwrap_or(0);
            let to = if cmd == Cmd::LayerUp { i + 1 } else { i.wrapping_sub(1) };
            if to < doc.structure().layers.len() {
                doc.move_layer(Owner::User, layer, to)?;
            }
            DONE
        }
        Cmd::AddFgToPalette => {
            let mut p = doc.structure().palette.clone();
            if !st.fg.is_transparent() && p.index_of(st.fg).is_none() {
                p.colors.push(st.fg);
                doc.set_palette(Owner::User, p)?;
            }
            DONE
        }
        Cmd::ResetPalette => {
            doc.set_palette(Owner::User, Palette::default())?;
            DONE
        }
        Cmd::AddTilesFromSelection => {
            let (ts, tiles) = (active_tileset(doc, st)?, selection_tiles(doc, st)?);
            let added = doc.add_tiles(Owner::User, ts, tiles)?;
            st.tile = added[0];
            Handled::Yes(Some(format!("Added {} tile(s)", added.len())))
        }
        Cmd::UpdateTileFromSelection => {
            let ts = active_tileset(doc, st)?;
            let tile = selection_tiles(doc, st)?.swap_remove(0);
            doc.set_tile_pixels(Owner::User, ts, st.tile, &tile)?;
            DONE
        }
        Cmd::MakeTileVariants => {
            let ts = active_tileset(doc, st)?;
            let added = doc.add_edge_variants(Owner::User, ts, st.tile, st.fg)?;
            Handled::Yes(Some(format!("Added edge variants as tiles {}–{}", added[0], added[added.len() - 1])))
        }
        Cmd::NewTilemapLayer => {
            let ts = active_tileset(doc, st)?;
            let name = format!("Tiles {}", doc.structure().layers.len() + 1);
            st.active_layer = doc.add_tilemap_layer(Owner::User, &name, ts, Some(layer))?;
            DONE
        }
        Cmd::PrevFrame | Cmd::NextFrame | Cmd::FirstFrame | Cmd::LastFrame => {
            let (n, cur) = (doc.structure().frames.len(), st.active_frame);
            st.set_frame(match cmd {
                Cmd::PrevFrame => (cur + n - 1) % n,
                Cmd::NextFrame => (cur + 1) % n,
                Cmd::FirstFrame => 0,
                _ => n - 1,
            });
            DONE
        }
        Cmd::NewFrame | Cmd::DuplicateFrame => {
            doc.add_frame(Owner::User, st.active_frame, cmd == Cmd::DuplicateFrame)?;
            st.set_frame(st.active_frame + 1);
            DONE
        }
        Cmd::DeleteFrame => {
            let (a, b) = st.range_or_active();
            if b - a + 1 >= doc.structure().frames.len() {
                return Err(EditError::Invalid("a sprite needs at least one frame".into()).into());
            }
            doc.begin(Owner::User, "Delete frames");
            let r = (a..=b).rev().try_for_each(|i| doc.remove_frame(Owner::User, i));
            doc.commit();
            r?;
            st.set_frame(a);
            st.clamp_to(doc);
            DONE
        }
        Cmd::MoveFrameLeft | Cmd::MoveFrameRight => {
            let (cur, n) = (st.active_frame, doc.structure().frames.len());
            let to = if cmd == Cmd::MoveFrameLeft { cur.wrapping_sub(1) } else { cur + 1 };
            if to < n {
                doc.move_frame(Owner::User, cur, to)?;
                st.set_frame(to);
            }
            DONE
        }
        Cmd::PlayPause => {
            st.toggle_play(doc);
            DONE
        }
        Cmd::LinkCelToPrevious => {
            let cur = st.active_frame;
            if cur == 0 {
                return Err(EditError::Invalid("the first frame has no previous frame".into()).into());
            }
            let (prev, this) = (doc.frame_id(cur - 1)?, doc.frame_id(cur)?);
            doc.link_cel(Owner::User, layer, prev, this)?;
            DONE
        }
        Cmd::ClearCel => {
            doc.clear_cel(Owner::User, layer, doc.frame_id(st.active_frame)?)?;
            DONE
        }
        Cmd::NewTag => {
            let (from, to) = st.range_or_active();
            let s = doc.structure();
            let name = (1..).map(|i| format!("Tag {i}")).find(|n| !s.tags.iter().any(|t| &t.name == n)).expect("unbounded");
            let color = TAG_COLORS[s.tags.len() % TAG_COLORS.len()];
            doc.add_tag(Owner::User, Tag { name: name.clone(), from, to, direction: TagDirection::Forward, color })?;
            st.active_tag = Some(name.clone());
            Handled::Yes(Some(format!("Created {name} — double-click it in the timeline to rename")))
        }
        _ => Handled::No,
    })
}

fn active_tileset(doc: &Document, st: &EditorState) -> Result<gp_core::TilesetId, AppError> {
    st.tileset
        .filter(|&t| doc.structure().tileset(t).is_some())
        .ok_or_else(|| AppError::Message("Create a tileset first (Tiles panel > New tileset).".into()))
}

/// Tile-sized pieces of the selection (row by row), cut from the composited current frame.
fn selection_tiles(doc: &Document, st: &EditorState) -> Result<Vec<PixelBuffer>, AppError> {
    let ts = doc.structure().tileset(active_tileset(doc, st)?).expect("checked");
    let (tw, th) = (ts.tile_w, ts.tile_h);
    let sel = st.selection.ok_or_else(|| AppError::Message(format!("Select a {tw}×{th} area (or a grid of them) first.")))?;
    if sel.w < tw || sel.h < th {
        return Err(AppError::Message(format!("The selection is {}×{}; tiles are {tw}×{th}.", sel.w, sel.h)));
    }
    let img = gp_core::composite::composite_frame(&doc.sprite, doc.frame_id(st.active_frame)?);
    Ok((0..sel.h / th)
        .flat_map(|r| (0..sel.w / tw).map(move |c| Rect::new(sel.x + c * tw, sel.y + r * th, tw, th)))
        .map(|r| PixelBuffer::from_pixels(tw, th, img.copy_rect(r)).expect("tile-sized"))
        .collect())
}

/// Settings for generating frames between two keyframes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InBetweenParams {
    pub from: usize,
    pub to: usize,
    pub count: usize,
    pub mode: TweenMode,
    /// Only tween the active layer; every other layer holds its keyframe.
    pub active_layer_only: bool,
}

pub const MAX_INBETWEENS: usize = 32;

impl InBetweenParams {
    /// Defaults to the selected range, or the active frame and the next one.
    pub fn for_selection(doc: &Document, st: &EditorState) -> Self {
        let last = doc.structure().frames.len().saturating_sub(1);
        let (from, to) = match st.frame_range {
            Some((a, b)) if a < b => (a, b),
            _ => (st.active_frame.min(last.saturating_sub(1)), (st.active_frame + 1).min(last)),
        };
        Self { from, to, count: 2, mode: TweenMode::Translate, active_layer_only: false }
    }
}

/// Cels for each in-between frame. Locked layers are never tweened (they hold), matching the rule
/// that locked layers are read-only.
pub fn plan_inbetweens(doc: &Document, active_layer: LayerId, p: &InBetweenParams) -> Result<Vec<Vec<(LayerId, PixelBuffer)>>, AppError> {
    let n = doc.structure().frames.len();
    if p.from >= p.to || p.to >= n {
        return Err(EditError::Invalid("pick two different keyframes (From must come before To)".into()).into());
    }
    if p.count == 0 || p.count > MAX_INBETWEENS {
        return Err(EditError::Invalid(format!("frame count must be 1–{MAX_INBETWEENS}")).into());
    }
    let tweened: Vec<LayerId> =
        doc.structure().layers.iter().filter(|l| !l.locked && (!p.active_layer_only || l.id == active_layer)).map(|l| l.id).collect();
    Ok(gp_inbetween::plan_frames(&doc.sprite, doc.frame_id(p.from)?, doc.frame_id(p.to)?, p.count, p.mode, &tweened))
}

/// Inserts the planned frames right after `from` as one undo step.
pub fn insert_inbetweens(doc: &mut Document, st: &mut EditorState, p: &InBetweenParams) -> Outcome {
    let frames = plan_inbetweens(doc, st.active_layer, p)?;
    let duration = doc.structure().frames[p.from].duration_ms;
    doc.insert_frames(Owner::User, "In-between", p.from + 1, duration, frames)?;
    st.set_frame(p.from + 1);
    st.frame_range = Some((p.from, p.to + p.count));
    Ok(Some(format!("Added {} in-between frame{}", p.count, if p.count == 1 { "" } else { "s" })))
}

type PixelOp = Box<dyn Fn(&PixelBuffer) -> PixelBuffer>;

/// Commands that are pure pixel transforms of the active cel, with their undo label.
fn pixel_effect(cmd: Cmd, st: &EditorState) -> Option<(&'static str, PixelOp)> {
    let shift = |dx, dy| -> PixelOp { Box::new(move |b| transform::shift(b, dx, dy, true)) };
    Some(match cmd {
        Cmd::FlipH => ("Flip horizontal", Box::new(transform::flip_h)),
        Cmd::FlipV => ("Flip vertical", Box::new(transform::flip_v)),
        Cmd::Rotate90Cw => ("Rotate 90° CW", Box::new(transform::rotate_90_cw)),
        Cmd::Rotate90Ccw => ("Rotate 90° CCW", Box::new(transform::rotate_90_ccw)),
        Cmd::Rotate180 => ("Rotate 180°", Box::new(transform::rotate_180)),
        Cmd::ShiftLeft => ("Shift", shift(-1, 0)),
        Cmd::ShiftRight => ("Shift", shift(1, 0)),
        Cmd::ShiftUp => ("Shift", shift(0, -1)),
        Cmd::ShiftDown => ("Shift", shift(0, 1)),
        Cmd::Outline => {
            let c = st.fg;
            ("Outline", Box::new(move |b| transform::outline(b, c, false)))
        }
        Cmd::RemoveStrayPixels => ("Remove stray pixels", Box::new(transform::remove_stray_pixels)),
        Cmd::ClearSelection if st.selection.is_some() => ("Delete pixels", Box::new(|b| PixelBuffer::new(b.width(), b.height()))),
        _ => return None,
    })
}

/// Applies a pixel transform to the active cel, limited to the selection when there is one.
pub fn effect(doc: &mut Document, st: &EditorState, label: &str, op: impl Fn(&PixelBuffer) -> PixelBuffer) -> Result<(), AppError> {
    let frame = doc.frame_id(st.active_frame)?;
    doc.transform_cel(Owner::User, label, st.active_layer, frame, st.selection, op)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gp_core::Rgba;

    fn setup() -> (Document, EditorState) {
        let doc = Document::new(4, 4);
        let st = EditorState::new(doc.structure().layers[0].id);
        (doc, st)
    }

    #[test]
    fn layer_commands_keep_active_layer_valid() {
        let (mut doc, mut st) = setup();
        apply(Cmd::AddLayer, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!(doc.structure().layers.len(), 2);
        apply(Cmd::DeleteLayer, &mut doc, &mut st).unwrap().unwrap();
        assert!(doc.structure().layer(st.active_layer).is_some());
        apply(Cmd::Undo, &mut doc, &mut st).unwrap().unwrap();
        assert!(doc.structure().layer(st.active_layer).is_some());
    }

    #[test]
    fn effects_respect_selection() {
        let (mut doc, mut st) = setup();
        let f = doc.frame_id(0).unwrap();
        doc.paint(Owner::User, st.active_layer, f, &[(0, 0), (3, 3)], Rgba::BLACK).unwrap();
        st.selection = Some(Rect::new(0, 0, 2, 2));
        apply(Cmd::ClearSelection, &mut doc, &mut st).unwrap().unwrap();
        let b = doc.sprite.cel_buffer(st.active_layer, f).unwrap();
        assert_eq!(b.get(0, 0), Some(Rgba::TRANSPARENT));
        assert_eq!(b.get(3, 3), Some(Rgba::BLACK));
    }

    #[test]
    fn frame_commands() {
        let (mut doc, mut st) = setup();
        apply(Cmd::DuplicateFrame, &mut doc, &mut st).unwrap().unwrap();
        apply(Cmd::NewFrame, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!((doc.structure().frames.len(), st.active_frame), (3, 2));
        apply(Cmd::NextFrame, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!(st.active_frame, 0, "next wraps around");
        st.frame_range = Some((0, 1));
        apply(Cmd::NewTag, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!(doc.structure().tags[0].to, 1);
        apply(Cmd::DeleteFrame, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!(doc.structure().frames.len(), 1);
        assert!(st.active_tag.is_none(), "tag vanished with its frames");
        apply(Cmd::Undo, &mut doc, &mut st).unwrap().unwrap();
        assert_eq!(doc.structure().frames.len(), 3, "multi-frame delete is one undo step");
    }

    #[test]
    fn inbetweens_insert_after_from_and_skip_locked_layers() {
        let (mut doc, mut st) = setup();
        let l = st.active_layer;
        doc.add_frame(Owner::User, 0, false).unwrap();
        let (f0, f1) = (doc.frame_id(0).unwrap(), doc.frame_id(1).unwrap());
        doc.paint(Owner::User, l, f0, &[(0, 0)], Rgba::BLACK).unwrap();
        doc.paint(Owner::User, l, f1, &[(2, 0)], Rgba::BLACK).unwrap();
        let p = InBetweenParams { from: 0, to: 1, count: 1, mode: TweenMode::Translate, active_layer_only: false };
        insert_inbetweens(&mut doc, &mut st, &p).unwrap();
        assert_eq!(doc.structure().frames.len(), 3);
        let mid = doc.sprite.cel_buffer(l, doc.frame_id(1).unwrap()).unwrap();
        assert_eq!(mid.get(1, 0), Some(Rgba::BLACK));

        doc.update_layer(Owner::User, l, |x| x.locked = true).unwrap();
        let held = plan_inbetweens(&doc, l, &InBetweenParams { from: 0, to: 2, ..p }).unwrap();
        assert_eq!(held[0][0].1.get(2, 0), Some(Rgba::BLACK), "locked layer holds the To keyframe at t = 0.5");
        assert!(plan_inbetweens(&doc, l, &InBetweenParams { from: 2, to: 1, ..p }).is_err());
    }

    #[test]
    fn tiles_from_selection_slice_a_grid() {
        let (mut doc, mut st) = setup();
        let ts = doc.add_tileset(Owner::User, "t", 2, 2).unwrap();
        st.clamp_to(&doc);
        assert_eq!(st.tileset, Some(ts));
        let f = doc.frame_id(0).unwrap();
        doc.paint(Owner::User, st.active_layer, f, &[(2, 0)], Rgba::BLACK).unwrap();
        st.selection = Some(Rect::new(0, 0, 4, 2));
        apply(Cmd::AddTilesFromSelection, &mut doc, &mut st).unwrap().unwrap();
        let tiles = &doc.structure().tileset(ts).unwrap().tiles;
        assert_eq!(tiles.len(), 2, "4×2 selection → two 2×2 tiles");
        assert_eq!(doc.sprite.cel_data[&tiles[1]].get(0, 0), Some(Rgba::BLACK));
        st.selection = Some(Rect::new(0, 0, 1, 1));
        assert!(apply(Cmd::AddTilesFromSelection, &mut doc, &mut st).unwrap().is_err(), "too small");
        apply(Cmd::NewTilemapLayer, &mut doc, &mut st).unwrap().unwrap();
        assert!(doc.structure().layer_tileset(st.active_layer).is_some());
    }

    #[test]
    fn cannot_delete_every_frame() {
        let (mut doc, mut st) = setup();
        assert!(apply(Cmd::DeleteFrame, &mut doc, &mut st).unwrap().is_err());
    }

    #[test]
    fn app_level_commands_are_not_handled_here() {
        let (mut doc, mut st) = setup();
        assert!(apply(Cmd::Save, &mut doc, &mut st).is_none());
    }
}
