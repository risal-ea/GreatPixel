//! Timeline: transport controls, tag bands, frame header and the layers × frames cel grid.

use crate::{
    commands::Cmd,
    icons::{Icon, Icons},
    panels::c32,
    state::EditorState,
    widgets::{deferred, menu_items, tag_picker},
};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, vec2};
use gp_core::{CelDataId, Document, LayerId, Owner, TagDirection};
use std::collections::HashMap;

const CELL: f32 = 26.0;
const ROW: f32 = 22.0;
const NAME_W: f32 = 140.0;
/// Rows above the layer rows: tags, frame numbers.
const HEADER_ROWS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Tag(usize),
    Frame(usize),
    /// (display row of the layer, frame)
    Cel(usize, usize),
}

#[derive(Default)]
pub struct Timeline {
    /// Tag being renamed: (original name, edited text).
    renaming_tag: Option<(String, String)>,
    /// Where the open context menu was requested.
    menu: Option<Hit>,
    /// Which pixel blocks have content, cached per document revision (scanning pixels every frame is wasteful).
    filled: (u64, HashMap<CelDataId, bool>),
}

impl Timeline {
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, icons: &Icons, cmds: &mut Vec<Cmd>) {
        controls(ui, doc, st, icons, cmds);
        ui.separator();
        if self.filled.0 != doc.revision() || self.filled.1.is_empty() {
            self.filled = (doc.revision(), doc.structure().cels.iter().map(|c| (c.data, doc.sprite.data_has_content(c.data))).collect());
        }
        // Display order: top layer first.
        let layers: Vec<(LayerId, String, bool)> = doc.structure().layers.iter().rev().map(|l| (l.id, l.name.clone(), l.visible)).collect();
        let rows = HEADER_ROWS + layers.len();
        egui::ScrollArea::vertical().id_salt("timeline-v").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                layer_names(ui, st, &layers, rows);
                egui::ScrollArea::horizontal().id_salt("timeline-h").show(ui, |ui| self.grid(ui, doc, st, &layers, rows, cmds));
            });
        });
    }

    fn grid(&mut self, ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, layers: &[(LayerId, String, bool)], rows: usize, cmds: &mut Vec<Cmd>) {
        let n = doc.structure().frames.len();
        let (rect, resp) = ui.allocate_exact_size(vec2(n as f32 * CELL, rows as f32 * ROW), Sense::click());
        let cell = |row: usize, col: usize| Rect::from_min_size(rect.min + vec2(col as f32 * CELL, row as f32 * ROW), vec2(CELL, ROW));
        let hit_at = |p: egui::Pos2| -> Option<Hit> {
            let (row, col) = (((p.y - rect.top()) / ROW) as usize, ((p.x - rect.left()) / CELL) as usize);
            if col >= n {
                return None;
            }
            match row {
                0 => doc.structure().tags.iter().rposition(|t| (t.from..=t.to).contains(&col)).map(Hit::Tag),
                1 => Some(Hit::Frame(col)),
                r if r < rows => Some(Hit::Cel(r - HEADER_ROWS, col)),
                _ => None,
            }
        };
        let hit = resp.interact_pointer_pos().or(resp.hover_pos()).and_then(hit_at);
        let shift = ui.input(|i| i.modifiers.shift);

        // ---- interaction ----
        if (resp.clicked() || resp.secondary_clicked())
            && let Some(h) = hit
        {
            self.select(h, doc, st, layers, shift && resp.clicked());
            if resp.secondary_clicked() {
                self.menu = Some(h);
            }
            if resp.double_clicked()
                && let Hit::Tag(i) = h
            {
                let name = doc.structure().tags[i].name.clone();
                self.renaming_tag = Some((name.clone(), name));
            }
        }
        if let Some(Hit::Tag(i)) = hit
            && let Some(t) = doc.structure().tags.get(i)
        {
            resp.clone().on_hover_text(format!("{} · frames {}–{} · {:?}\nClick: play this tag · double-click: rename · right-click: options", t.name, t.from + 1, t.to + 1, t.direction));
        }

        // ---- painting ----
        let p = ui.painter_at(rect);
        let v = ui.visuals().clone();
        let accent = v.selection.stroke.color;
        let font = FontId::proportional(11.0);
        for (r, _) in layers.iter().enumerate().filter(|(r, _)| r % 2 == 1) {
            p.rect_filled(Rect::from_min_max(cell(HEADER_ROWS + r, 0).min, cell(HEADER_ROWS + r, n - 1).max), 0.0, v.faint_bg_color);
        }
        if let Some((a, b)) = st.frame_range {
            p.rect_filled(Rect::from_min_max(cell(1, a).min, cell(rows - 1, b).max), 0.0, accent.gamma_multiply(0.18));
        }
        p.rect_filled(Rect::from_min_max(cell(1, st.active_frame).min, cell(rows - 1, st.active_frame).max), 0.0, v.selection.bg_fill.gamma_multiply(0.5));

        for t in doc.structure().tags.clone() {
            let band = Rect::from_min_max(cell(0, t.from).min, cell(0, t.to).max).shrink2(vec2(1.0, 3.0));
            p.rect_filled(band, 3.0, c32(t.color).gamma_multiply(0.85));
            if st.active_tag.as_deref() == Some(&t.name) {
                p.rect_stroke(band, 3.0, Stroke::new(1.5, v.strong_text_color()), egui::StrokeKind::Outside);
            }
            if self.renaming_tag.as_ref().is_none_or(|(n, _)| n != &t.name) {
                p.text(band.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &t.name, font.clone(), Color32::BLACK);
            } else {
                self.rename_field(ui, band, doc);
            }
        }

        for (f, frame) in doc.structure().frames.iter().enumerate() {
            let color = if f == st.active_frame { v.strong_text_color() } else { v.weak_text_color() };
            p.text(cell(1, f).center(), Align2::CENTER_CENTER, (f + 1).to_string(), font.clone(), color);
            for (r, (layer, _, visible)) in layers.iter().enumerate() {
                let Some(c) = doc.structure().cel(*layer, frame.id) else { continue };
                let center = cell(HEADER_ROWS + r, f).center();
                let ink = if *visible { v.text_color() } else { v.weak_text_color() };
                let linked = f > 0 && doc.structure().cel(*layer, doc.structure().frames[f - 1].id).is_some_and(|prev| prev.data == c.data);
                if linked {
                    p.line_segment([center - vec2(CELL, 0.0), center], Stroke::new(2.0, ink));
                }
                if self.filled.1.get(&c.data).copied().unwrap_or(false) {
                    p.circle_filled(center, if linked { 3.0 } else { 4.5 }, ink);
                } else {
                    p.circle_stroke(center, 4.0, Stroke::new(1.0, ink));
                }
            }
        }
        if let Some((f, c)) = st.agent_marker.filter(|(f, _)| *f < n) {
            let col = Rect::from_min_max(cell(1, f).min, cell(rows - 1, f).max);
            p.rect_stroke(col.shrink(1.0), 3.0, Stroke::new(2.0, Color32::from_rgb(c[0], c[1], c[2])), egui::StrokeKind::Inside);
        }
        if let Some(r) = layers.iter().position(|l| l.0 == st.active_layer) {
            p.rect_stroke(cell(HEADER_ROWS + r, st.active_frame).shrink(1.0), 3.0, Stroke::new(1.5, accent), egui::StrokeKind::Inside);
        }

        resp.context_menu(|ui| self.context_menu(ui, doc, st, cmds));
    }

    fn select(&mut self, h: Hit, doc: &Document, st: &mut EditorState, layers: &[(LayerId, String, bool)], extend: bool) {
        let pick = |col: usize, st: &mut EditorState| {
            if extend {
                st.frame_range = Some((st.active_frame.min(col), st.active_frame.max(col)));
            } else {
                st.set_frame(col);
            }
        };
        match h {
            Hit::Tag(i) => {
                let t = &doc.structure().tags[i];
                st.active_tag = Some(t.name.clone());
                st.active_frame = t.from;
                st.frame_range = Some((t.from, t.to));
            }
            Hit::Frame(col) => pick(col, st),
            Hit::Cel(row, col) => {
                st.active_layer = layers[row].0;
                pick(col, st);
            }
        }
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, cmds: &mut Vec<Cmd>) {
        match self.menu {
            Some(Hit::Tag(i)) => {
                let Some(t) = doc.structure().tags.get(i).cloned() else { return };
                if ui.button("Rename…").clicked() {
                    self.renaming_tag = Some((t.name.clone(), t.name.clone()));
                    ui.close();
                }
                ui.menu_button("Direction", |ui| {
                    for (d, label) in [(TagDirection::Forward, "Forward"), (TagDirection::Reverse, "Reverse"), (TagDirection::PingPong, "Ping-pong")] {
                        if ui.radio(t.direction == d, label).clicked() {
                            let _ = doc.update_tag(Owner::User, &t.name, |x| x.direction = d);
                            ui.close();
                        }
                    }
                });
                if ui.button("Delete Tag").clicked() {
                    let _ = doc.remove_tag(Owner::User, &t.name);
                    st.clamp_to(doc);
                    ui.close();
                }
            }
            Some(Hit::Frame(_)) => {
                menu_items(ui, &[Cmd::NewFrame, Cmd::DuplicateFrame, Cmd::DeleteFrame, Cmd::MoveFrameLeft, Cmd::MoveFrameRight], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::NewTag, Cmd::InBetween], cmds);
            }
            Some(Hit::Cel(..)) => menu_items(ui, &[Cmd::LinkCelToPrevious, Cmd::ClearCel, Cmd::DuplicateFrame], cmds),
            None => {}
        }
    }

    fn rename_field(&mut self, ui: &mut egui::Ui, band: Rect, doc: &mut Document) {
        let Some((orig, text)) = &mut self.renaming_tag else { return };
        let r = ui.put(band.expand2(vec2(30.0, 2.0)), egui::TextEdit::singleline(text).font(egui::TextStyle::Small));
        r.request_focus();
        if r.lost_focus() {
            let (orig, name) = (orig.clone(), text.trim().to_owned());
            if !name.is_empty() && name != orig {
                let _ = doc.update_tag(Owner::User, &orig, |t| t.name = name);
            }
            self.renaming_tag = None;
        }
    }
}

fn layer_names(ui: &mut egui::Ui, st: &mut EditorState, layers: &[(LayerId, String, bool)], rows: usize) {
    let (rect, resp) = ui.allocate_exact_size(vec2(NAME_W, rows as f32 * ROW), Sense::click());
    let p = ui.painter_at(rect);
    let v = ui.visuals();
    let font = FontId::proportional(12.0);
    let row_rect = |r: usize| Rect::from_min_size(rect.min + vec2(0.0, r as f32 * ROW), vec2(NAME_W, ROW));
    p.text(row_rect(0).left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "Tags", font.clone(), v.weak_text_color());
    p.text(row_rect(1).left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "Frames", font.clone(), v.weak_text_color());
    for (i, (id, name, visible)) in layers.iter().enumerate() {
        let r = row_rect(HEADER_ROWS + i);
        if *id == st.active_layer {
            p.rect_filled(r, 0.0, v.selection.bg_fill);
        } else if i % 2 == 1 {
            p.rect_filled(r, 0.0, v.faint_bg_color);
        }
        let color = if *visible { v.text_color() } else { v.weak_text_color() };
        p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, font.clone(), color);
    }
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let row = ((pos.y - rect.top()) / ROW) as usize;
        if let Some((id, ..)) = row.checked_sub(HEADER_ROWS).and_then(|i| layers.get(i)) {
            st.active_layer = *id;
        }
    }
}

fn controls(ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, icons: &Icons, cmds: &mut Vec<Cmd>) {
    ui.horizontal(|ui| {
        icons.cmd_button(ui, Icon::First, Cmd::FirstFrame, cmds);
        icons.cmd_button(ui, Icon::Prev, Cmd::PrevFrame, cmds);
        let play = if st.playback.playing { Icon::Pause } else { Icon::Play };
        icons.cmd_button(ui, play, Cmd::PlayPause, cmds);
        icons.cmd_button(ui, Icon::Next, Cmd::NextFrame, cmds);
        icons.cmd_button(ui, Icon::Last, Cmd::LastFrame, cmds);
        if icons.toggle(ui, Icon::Loop, st.playback.looping, "Loop playback").clicked() {
            cmds.push(Cmd::ToggleLoop);
        }
        tag_picker(ui, "timeline-tag", doc, st);
        ui.separator();

        if icons.toggle(ui, Icon::Onion, st.onion.enabled, "Onion skin (Shift+O)").clicked() {
            cmds.push(Cmd::ToggleOnion);
        }
        ui.add_enabled_ui(st.onion.enabled, |ui| {
            ui.add(egui::DragValue::new(&mut st.onion.before).range(0..=5).prefix("before ")).on_hover_text("Ghost frames before the current one (orange)");
            ui.add(egui::DragValue::new(&mut st.onion.after).range(0..=5).prefix("after ")).on_hover_text("Ghost frames after the current one (blue)");
            ui.add(egui::Slider::new(&mut st.onion.opacity, 0.05..=0.8).show_value(false)).on_hover_text("Onion opacity");
        });
        ui.separator();

        let n = doc.structure().frames.len();
        ui.label(format!("Frame {}/{n}", st.active_frame + 1));
        let current = doc.structure().frames.get(st.active_frame).map_or(100, |f| f.duration_ms);
        let new = deferred(ui, "frame-duration", current, |ui, v| {
            ui.add(egui::DragValue::new(v).range(1..=10_000).suffix(" ms").speed(2.0)).on_hover_text(format!("{:.1} fps · applies to the selected frame range", 1000.0 / *v as f32))
        });
        if let Some(ms) = new {
            let (a, b) = st.range_or_active();
            doc.begin(Owner::User, "Frame duration");
            for i in a..=b {
                let _ = doc.set_frame_duration(Owner::User, i, ms);
            }
            doc.commit();
        }
        ui.separator();
        for (icon, c) in [(Icon::Plus, Cmd::NewFrame), (Icon::Duplicate, Cmd::DuplicateFrame), (Icon::Trash, Cmd::DeleteFrame), (Icon::Link, Cmd::LinkCelToPrevious), (Icon::Tag, Cmd::NewTag)] {
            icons.cmd_button(ui, icon, c, cmds);
        }
        if ui.button("In-between…").on_hover_text("Generate frames between two keyframes (Shift+click a second frame to choose the range)").clicked() {
            cmds.push(Cmd::InBetween);
        }
    });
}
