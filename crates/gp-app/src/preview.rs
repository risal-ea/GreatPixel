//! Animation preview: loops the active tag (or all frames) at integer scale, independent of the canvas.

use crate::{
    icons::{Icon, Icons},
    state::EditorState,
    textures::{Checker, FULL_UV, FrameTextures, centered_rect, integer_fit},
    widgets::tag_picker,
};
use egui::{Color32, Sense};
use gp_core::{Document, anim::Player};

pub struct Preview {
    frames: FrameTextures,
    checker: Checker,
    player: Player,
    playing: bool,
    /// 0 = fit to panel, otherwise a fixed integer scale.
    scale: u8,
}

impl Default for Preview {
    fn default() -> Self {
        Self { frames: FrameTextures::default(), checker: Checker::default(), player: Player::default(), playing: true, scale: 0 }
    }
}

impl Preview {
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &Document, st: &mut EditorState, icons: &Icons) {
        ui.horizontal(|ui| {
            let icon = if self.playing { Icon::Pause } else { Icon::Play };
            if icons.button(ui, icon, "Play / pause the preview").clicked() {
                self.playing = !self.playing;
            }
            tag_picker(ui, "preview-tag", doc, st);
            for (s, label) in [(0, "Fit"), (1, "1x"), (2, "2x"), (4, "4x")] {
                ui.selectable_value(&mut self.scale, s, label);
            }
        });

        // While the main playback runs, mirror it; otherwise loop on our own.
        let seq = st.play_sequence(doc);
        let frame = if st.playback.playing {
            st.active_frame
        } else {
            if self.playing {
                let dt = ui.input(|i| i.stable_dt).min(0.1) as f64 * 1000.0;
                self.player.advance(dt, &seq, &doc.structure().frames, true);
                ui.ctx().request_repaint();
            }
            self.player.current(&seq).unwrap_or(st.active_frame)
        };

        let (w, h) = (doc.sprite.width(), doc.sprite.height());
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let scale = if self.scale == 0 { integer_fit(rect.size() - egui::vec2(16.0, 16.0), w, h) } else { self.scale as f32 };
        let img = centered_rect(rect.center(), egui::vec2(w as f32, h as f32) * scale);
        let painter = ui.painter_at(rect);
        self.checker.paint(ui.ctx(), &painter, img);
        if let Some(tex) = self.frames.get(ui.ctx(), doc, frame) {
            painter.image(tex.id(), img, FULL_UV, Color32::WHITE);
        }
        painter.text(rect.left_bottom() + egui::vec2(6.0, -4.0), egui::Align2::LEFT_BOTTOM, format!("frame {}", frame + 1), egui::FontId::proportional(11.0), ui.visuals().weak_text_color());
    }
}
