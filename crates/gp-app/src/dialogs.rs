//! Dialog views. Each one edits its own fields and reports a choice; the app decides what happens.

use crate::{
    actions::{InBetweenParams, MAX_INBETWEENS, plan_inbetweens},
    panels,
    state::EditorState,
    agents::Agents,
    agents_panel, chat_panel,
    textures::{FULL_UV, centered_rect, integer_fit, upload},
    theme::{Appearance, ThemeKind},
};
use egui::{Key, RichText, TextureHandle};
use gp_core::{Document, Rgba};
use gp_inbetween::TweenMode;

pub enum Choice {
    Pending,
    Ok,
    Cancel,
}

fn modal_buttons(ui: &mut egui::Ui, ok: &str) -> Choice {
    ui.add_space(8.0);
    let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    let (ok_clicked, cancel_clicked) = ui.horizontal(|ui| (ui.button(ok).clicked(), ui.button("Cancel").clicked())).inner;
    if ok_clicked || enter {
        Choice::Ok
    } else if cancel_clicked || esc {
        Choice::Cancel
    } else {
        Choice::Pending
    }
}

pub fn new_sprite(ctx: &egui::Context, w: &mut u32, h: &mut u32) -> Choice {
    egui::Modal::new(egui::Id::unique("new_sprite"))
        .show(ctx, |ui| {
            ui.heading("New sprite");
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for s in [16, 24, 32, 48, 64, 128, 256] {
                    if ui.selectable_label(*w == s && *h == s, format!("{s}×{s}")).clicked() {
                        (*w, *h) = (s, s);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Width");
                ui.add(egui::DragValue::new(w).range(1..=2048));
                ui.label("Height");
                ui.add(egui::DragValue::new(h).range(1..=2048));
            });
            modal_buttons(ui, "Create")
        })
        .inner
}

pub fn new_tileset(ctx: &egui::Context, name: &mut String, size: &mut (u32, u32)) -> Choice {
    egui::Modal::new(egui::Id::unique("new_tileset"))
        .show(ctx, |ui| {
            ui.heading("New tileset");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(name);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Tile size");
                for s in [8, 16, 24, 32, 48, 64] {
                    if ui.selectable_label(*size == (s, s), format!("{s}×{s}")).clicked() {
                        *size = (s, s);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut size.0).range(1..=512).prefix("w "));
                ui.add(egui::DragValue::new(&mut size.1).range(1..=512).prefix("h "));
            });
            modal_buttons(ui, "Create")
        })
        .inner
}

pub fn replace_color(ctx: &egui::Context, from: &mut Rgba, to: &mut Rgba) -> Choice {
    egui::Modal::new(egui::Id::unique("replace_color"))
        .show(ctx, |ui| {
            ui.heading("Replace color");
            ui.label(RichText::new("Active layer, current frame (selection only, if any)").weak());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (label, c) in [("From", &mut *from), ("To", &mut *to)] {
                    ui.label(label);
                    let mut v = panels::c32(*c);
                    if ui.color_edit_button_srgba(&mut v).changed() {
                        *c = panels::rgba(v);
                    }
                }
            });
            modal_buttons(ui, "Replace")
        })
        .inner
}

/// Returns (appearance changed, still open, status message).
pub fn settings(ctx: &egui::Context, a: &mut Appearance, show_grid: &mut bool, agents: &mut Agents) -> (bool, bool, Option<String>) {
    let mut changed = false;
    let mut status = None;
    let mut open = true;
    egui::Window::new("Settings").open(&mut open).collapsible(false).default_width(620.0).show(ctx, |ui| {
        egui::Grid::new("settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label("Theme");
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut a.theme, ThemeKind::Dark, "Dark").changed();
                changed |= ui.radio_value(&mut a.theme, ThemeKind::Light, "Light").changed();
            });
            ui.end_row();
            ui.label("Accent color");
            let mut c = a.accent();
            if ui.color_edit_button_srgba(&mut c).changed() {
                a.accent = [c.r(), c.g(), c.b()];
                changed = true;
            }
            ui.end_row();
            ui.label("Interface scale");
            let r = ui.add(egui::Slider::new(&mut a.ui_scale, 0.8..=2.0).step_by(0.1));
            changed |= r.drag_stopped() || (r.changed() && !r.dragged());
            ui.end_row();
            ui.label("Pixel grid");
            ui.checkbox(show_grid, "Show at 800% and above");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.separator();
        ui.heading("Agents");
        agents_panel::connect_section(ui, agents);
        ui.add_space(8.0);
        ui.separator();
        ui.heading("AI provider (built-in chat)");
        ui.add_enabled_ui(agents.settings.ai_enabled, |ui| {
            let Agents { settings, chat, key_input, .. } = agents;
            status = chat_panel::settings_section(ui, &mut settings.ai, chat, key_input);
        });
    });
    (changed, open, status)
}

pub enum Discard {
    Save,
    DontSave,
    Cancel,
}

pub fn confirm_discard(ctx: &egui::Context) -> Option<Discard> {
    egui::Modal::new(egui::Id::unique("confirm_discard"))
        .show(ctx, |ui| {
            ui.heading("Unsaved changes");
            ui.label("Save changes to this sprite first?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                [("Save", Discard::Save), ("Don't Save", Discard::DontSave), ("Cancel", Discard::Cancel)]
                    .into_iter()
                    .find_map(|(label, d)| ui.button(label).clicked().then_some(d))
            })
            .inner
        })
        .inner
}

/// In-between dialog: keyframes, count and mode, with a live preview of the generated frames.
pub struct InBetween {
    pub params: InBetweenParams,
    /// Let the AI assistant draw the frames instead of an algorithm.
    pub ai: bool,
    /// Optional motion description for the AI ("arm swings forward").
    pub hint: String,
    preview: Vec<Option<TextureHandle>>,
    /// Inputs the preview was built from.
    preview_key: Option<(u64, InBetweenParams)>,
    error: Option<String>,
}

impl InBetween {
    pub fn new(doc: &Document, st: &EditorState) -> Self {
        Self { params: InBetweenParams::for_selection(doc, st), ai: false, hint: String::new(), preview: Vec::new(), preview_key: None, error: None }
    }

    pub fn show(&mut self, ctx: &egui::Context, doc: &Document, st: &EditorState) -> Choice {
        self.refresh_preview(ctx, doc, st);
        let last = doc.structure().frames.len().saturating_sub(1);
        egui::Modal::new(egui::Id::unique("inbetween"))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.heading("In-between");
                ui.label(RichText::new("Generates frames between two keyframes and inserts them right after From.").weak());
                ui.add_space(8.0);
                let p = &mut self.params;
                egui::Grid::new("inbetween-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label("Keyframes");
                    ui.horizontal(|ui| {
                        ui.label("From");
                        ui.add(egui::DragValue::new(&mut p.from).range(0..=last).custom_formatter(|v, _| (v + 1.0).to_string()).custom_parser(|s| s.parse::<f64>().ok().map(|v| v - 1.0)));
                        ui.label("To");
                        ui.add(egui::DragValue::new(&mut p.to).range(0..=last).custom_formatter(|v, _| (v + 1.0).to_string()).custom_parser(|s| s.parse::<f64>().ok().map(|v| v - 1.0)));
                    });
                    ui.end_row();
                    ui.label("New frames");
                    ui.add(egui::DragValue::new(&mut p.count).range(1..=MAX_INBETWEENS));
                    ui.end_row();
                    ui.label("Method");
                    ui.vertical(|ui| {
                        for m in TweenMode::ALL {
                            if ui.radio(!self.ai && p.mode == m, m.name()).on_hover_text(m.description()).clicked() {
                                (p.mode, self.ai) = (m, false);
                            }
                        }
                        ui.radio_value(&mut self.ai, true, "AI assistant").on_hover_text("Your AI provider redraws each new frame; you watch it work and can pause, reject or undo");
                        if self.ai {
                            ui.add(egui::TextEdit::singleline(&mut self.hint).hint_text("Motion hint, e.g. \"arm swings forward\"").desired_width(260.0));
                        }
                    });
                    ui.end_row();
                    ui.label("Layers");
                    ui.checkbox(&mut p.active_layer_only, "Only the active layer (others hold still)");
                    ui.end_row();
                });
                ui.add_space(8.0);
                match &self.error {
                    Some(e) => {
                        ui.colored_label(ui.visuals().warn_fg_color, e);
                    }
                    None if self.ai => {
                        ui.label(RichText::new("Placeholder frames are inserted now; the assistant then redraws them in the AI Chat panel, and stray pixels are tidied when it finishes.").weak());
                    }
                    None => self.preview_strip(ui, doc),
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Locked layers are never changed; they hold their keyframes.").weak().small());
                match modal_buttons(ui, "Insert Frames") {
                    Choice::Ok if self.error.is_some() => Choice::Pending,
                    c => c,
                }
            })
            .inner
    }

    fn refresh_preview(&mut self, ctx: &egui::Context, doc: &Document, st: &EditorState) {
        let key = (doc.revision(), self.params);
        if self.preview_key == Some(key) {
            return;
        }
        self.preview_key = Some(key);
        match plan_inbetweens(doc, st.active_layer, &self.params) {
            Ok(frames) => {
                self.error = None;
                self.preview.resize_with(frames.len(), || None);
                for (i, cels) in frames.iter().enumerate() {
                    upload(ctx, &format!("inbetween-{i}"), &gp_core::composite::composite_cels(&doc.sprite, cels), &mut self.preview[i]);
                }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn preview_strip(&self, ui: &mut egui::Ui, doc: &Document) {
        let (w, h) = (doc.sprite.width(), doc.sprite.height());
        egui::ScrollArea::horizontal().max_height(110.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                for tex in self.preview.iter().flatten() {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(96.0, 96.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
                    let scale = integer_fit(rect.size() - egui::vec2(8.0, 8.0), w, h);
                    let img = centered_rect(rect.center(), egui::vec2(w as f32, h as f32) * scale);
                    ui.painter().image(tex.id(), img, FULL_UV, egui::Color32::WHITE);
                }
            });
        });
    }
}
