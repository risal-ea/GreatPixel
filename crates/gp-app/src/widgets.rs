//! Small reusable widgets shared by several views.

use crate::{commands::Cmd, state::EditorState};
use gp_core::Document;

/// Edits a document value without flooding the undo history: while the widget is dragged or
/// focused it edits a temporary copy, and the final value is returned once the interaction ends.
pub fn deferred<T>(ui: &mut egui::Ui, id_salt: &str, current: T, add: impl FnOnce(&mut egui::Ui, &mut T) -> egui::Response) -> Option<T>
where
    T: Copy + PartialEq + Send + Sync + 'static,
{
    let id = ui.scope_id().with(id_salt);
    let ctx = ui.ctx().clone();
    let mut v = ctx.data(|d| d.get_temp::<T>(id)).unwrap_or(current);
    let r = add(ui, &mut v);
    if r.dragged() || r.has_focus() {
        ctx.data_mut(|d| d.insert_temp(id, v));
        return None;
    }
    ctx.data_mut(|d| d.remove::<T>(id));
    (v != current).then_some(v)
}

/// A menu entry for a command, showing its shortcut.
pub fn menu_item(ui: &mut egui::Ui, c: Cmd, label: String, enabled: bool, cmds: &mut Vec<Cmd>) {
    let b = egui::Button::new(label).shortcut_text(c.shortcut_text(ui.ctx()));
    if ui.add_enabled(enabled, b).clicked() {
        cmds.push(c);
        ui.close();
    }
}

pub fn menu_items(ui: &mut egui::Ui, list: &[Cmd], cmds: &mut Vec<Cmd>) {
    for &c in list {
        menu_item(ui, c, c.label(), true, cmds);
    }
}

/// Chooses what playback loops over: every frame or one tag.
pub fn tag_picker(ui: &mut egui::Ui, id_salt: &str, doc: &Document, st: &mut EditorState) {
    let current = st.active_tag.clone().unwrap_or_else(|| "All frames".into());
    egui::ComboBox::from_id_salt(id_salt).selected_text(current).width(110.0).show_ui(ui, |ui| {
        ui.selectable_value(&mut st.active_tag, None, "All frames");
        for t in &doc.structure().tags {
            ui.selectable_value(&mut st.active_tag, Some(t.name.clone()), &t.name);
        }
    });
}

/// A small filled status dot (drawn, not a font glyph — egui's fonts lack "●").
pub fn status_dot(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Shown in AI panels while AI features are switched off.
pub fn ai_off_notice(ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("AI features are off. Turn them on in Settings > Agents.").weak());
}
