//! Chat panel view and the "AI provider" settings section.

use crate::chat::{AiSettings, Chat, Item, ProviderKind};
use egui::{RichText, Stroke};
use gp_ai::{anthropic, secrets};
use gp_core::Rect;

pub enum ChatAction {
    Send,
    Stop,
    Clear,
    OpenSettings,
}

const STARTERS: [&str; 4] = [
    "Draw a 16×16 red heart with a dark outline",
    "Make a 4-frame idle bob from this frame",
    "Add a 1px dark outline to this layer",
    "Make a night palette swap of this sprite",
];

pub fn ui(ui: &mut egui::Ui, chat: &mut Chat, settings: &AiSettings, ai_enabled: bool, selection: Option<Rect>) -> Option<ChatAction> {
    if !ai_enabled {
        crate::widgets::ai_off_notice(ui);
        return None;
    }
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(settings.model_label()).strong());
        ui.label(RichText::new(chat.usage_text()).weak().small());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("New chat").clicked() {
                action = Some(ChatAction::Clear);
            }
            if ui.small_button("Settings").clicked() {
                action = Some(ChatAction::OpenSettings);
            }
        });
    });
    if !chat.has_key(settings.provider) {
        ui.colored_label(ui.visuals().warn_fg_color, crate::chat::NEED_KEY);
    }
    ui.separator();

    let input_height = 88.0;
    egui::ScrollArea::vertical().id_salt("chat").stick_to_bottom(true).max_height(ui.available_height() - input_height).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if chat.items.is_empty() {
            ui.label(RichText::new("Ask for a sprite, an animation or an edit. You'll see every change happen, and can pause, reject or undo it from the Agents panel.").weak());
            ui.add_space(6.0);
            for s in STARTERS {
                if ui.button(s).clicked() {
                    chat.input = s.into();
                    action = Some(ChatAction::Send);
                }
            }
        }
        for item in &chat.items {
            transcript_item(ui, item);
        }
        if chat.is_running() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Working…").weak());
            });
        }
    });

    ui.separator();
    if let Some(r) = selection {
        ui.horizontal(|ui| {
            ui.checkbox(&mut chat.include_selection, RichText::new(format!("Selection {}×{} at {},{}", r.w, r.h, r.x, r.y)).small())
                .on_hover_text("Tell the assistant about the selected area");
        });
    }
    ui.horizontal(|ui| {
        let edit = egui::TextEdit::multiline(&mut chat.input).hint_text("Describe what to draw or change…  (Enter to send, Shift+Enter for a new line)").desired_rows(2);
        let r = ui.add_sized([ui.available_width() - 64.0, 44.0], edit);
        let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        if enter {
            // The TextEdit already inserted the newline; drop it.
            chat.input = chat.input.trim_end_matches('\n').to_owned();
        }
        if chat.is_running() {
            if ui.button("Stop").clicked() {
                action = Some(ChatAction::Stop);
            }
        } else if (ui.button("Send").clicked() || enter) && !chat.input.trim().is_empty() {
            action = Some(ChatAction::Send);
        }
    });
    action
}

fn transcript_item(ui: &mut egui::Ui, item: &Item) {
    let v = ui.visuals().clone();
    match item {
        Item::User(t) => {
            egui::Frame::new().fill(v.selection.bg_fill.gamma_multiply(0.6)).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(t);
            });
        }
        Item::Assistant(t) => {
            ui.label(t);
        }
        Item::Thinking(t) => {
            egui::CollapsingHeader::new(RichText::new("Thinking").weak().small()).id_salt(t.as_ptr()).show(ui, |ui| {
                ui.label(RichText::new(t).weak().small());
            });
        }
        Item::Tool { id, name, input, result } => {
            let (color, status) = match result {
                None => (v.weak_text_color(), "running".to_owned()),
                Some((true, text)) => (egui::Color32::from_rgb(0, 158, 115), text.lines().next().unwrap_or_default().to_owned()),
                Some((false, text)) => (v.warn_fg_color, text.lines().next().unwrap_or_default().to_owned()),
            };
            egui::Frame::new().stroke(Stroke::new(1.0, color.gamma_multiply(0.6))).corner_radius(4.0).inner_margin(4.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::CollapsingHeader::new(RichText::new(format!("{name} — {status}")).small().color(color)).id_salt(id).show(ui, |ui| {
                    ui.label(RichText::new(input).monospace().small());
                    if let Some((_, text)) = result {
                        ui.label(RichText::new(text).small());
                    }
                });
            });
        }
        Item::Notice(t) => {
            ui.label(RichText::new(t).weak().italics());
        }
        Item::Error(t) => {
            ui.colored_label(v.warn_fg_color, t);
        }
    }
    ui.add_space(4.0);
}

/// Settings: which model to use, and API keys (stored in the OS keychain). Returns a status message.
pub fn settings_section(ui: &mut egui::Ui, s: &mut AiSettings, chat: &mut Chat, key_input: &mut String) -> Option<String> {
    let mut status = None;
    ui.horizontal(|ui| {
        ui.label("Provider");
        ui.radio_value(&mut s.provider, ProviderKind::Claude, "Claude (Anthropic)");
        ui.radio_value(&mut s.provider, ProviderKind::OpenAiCompatible, "OpenAI-compatible / local");
    });
    match s.provider {
        ProviderKind::Claude => {
            ui.horizontal(|ui| {
                ui.label("Model");
                egui::ComboBox::from_id_salt("claude-model").selected_text(s.model_label()).show_ui(ui, |ui| {
                    for (id, label) in anthropic::MODELS {
                        ui.selectable_value(&mut s.claude_model, id.to_owned(), label);
                    }
                });
                ui.label("Effort");
                egui::ComboBox::from_id_salt("effort").selected_text(&s.effort).show_ui(ui, |ui| {
                    for e in anthropic::EFFORTS {
                        ui.selectable_value(&mut s.effort, e.to_owned(), e);
                    }
                });
            })
            .response
            .on_hover_text("Higher effort thinks longer: better results for complex sprites, more cost and time");
        }
        ProviderKind::OpenAiCompatible => {
            ui.horizontal(|ui| {
                ui.label("Base URL");
                ui.text_edit_singleline(&mut s.openai_base_url);
            });
            ui.horizontal(|ui| {
                ui.label("Model");
                ui.text_edit_singleline(&mut s.openai_model);
                ui.checkbox(&mut s.openai_vision, "Vision").on_hover_text("Send canvas images to the model (needs a vision model)");
            });
            ui.label(RichText::new("Works with OpenAI, OpenRouter, Ollama (http://localhost:11434/v1) and LM Studio. The model must support tool calls.").weak().small());
        }
    }
    let present = chat.key_present[s.provider as usize];
    ui.horizontal(|ui| {
        ui.label("API key");
        if present {
            ui.label(RichText::new("saved in the system keychain").color(egui::Color32::from_rgb(0, 158, 115)));
            if ui.small_button("Remove").clicked() {
                status = Some(secrets::delete(s.provider.key_id()).map_or_else(|e| format!("Could not remove the key: {e}"), |()| "API key removed".into()));
                chat.refresh_keys();
            }
        } else {
            ui.add(egui::TextEdit::singleline(key_input).password(true).hint_text("paste key").desired_width(220.0));
            if ui.small_button("Save").clicked() && !key_input.trim().is_empty() {
                status = Some(match secrets::set(s.provider.key_id(), key_input) {
                    Ok(()) => "API key saved to the system keychain".into(),
                    Err(e) => format!("Could not save the key: {e}"),
                });
                key_input.clear();
                chat.refresh_keys();
            }
        }
    });
    status
}
