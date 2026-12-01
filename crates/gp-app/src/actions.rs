//! Application layer: commands that change only the document and editor state.
//! No widgets, no file dialogs — so every action here is testable and reusable by agents later.

use crate::{
    commands::Cmd,
    error::{AppError, Outcome},
    state::EditorState,
};
use gp_core::{Document, Owner, Palette, PixelBuffer, Rect, transform};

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
        _ => Handled::No,
    })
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
    fn app_level_commands_are_not_handled_here() {
        let (mut doc, mut st) = setup();
        assert!(apply(Cmd::Save, &mut doc, &mut st).is_none());
    }
}
