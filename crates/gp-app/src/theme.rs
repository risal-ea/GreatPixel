use egui::{Color32, CornerRadius, Stroke, Theme, Visuals};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeKind {
    Dark,
    Light,
}

/// App-wide appearance settings (persisted).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeKind,
    pub accent: [u8; 3],
    pub ui_scale: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { theme: ThemeKind::Dark, accent: [139, 92, 246], ui_scale: 1.0 }
    }
}

impl Appearance {
    pub fn accent(&self) -> Color32 {
        Color32::from_rgb(self.accent[0], self.accent[1], self.accent[2])
    }

    pub fn is_dark(&self) -> bool {
        self.theme == ThemeKind::Dark
    }

    /// Main foreground color, used for icons.
    pub fn fg(&self) -> Color32 {
        if self.is_dark() { Color32::from_rgb(226, 224, 234) } else { Color32::from_rgb(38, 34, 48) }
    }

    /// Workspace color behind the canvas.
    pub fn canvas_bg(&self) -> Color32 {
        if self.is_dark() { Color32::from_rgb(17, 16, 21) } else { Color32::from_rgb(206, 204, 212) }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let accent = self.accent();
        let mut v = if self.is_dark() { Visuals::dark() } else { Visuals::light() };
        let (panel, window, extreme, faint) = if self.is_dark() {
            (Color32::from_rgb(30, 28, 36), Color32::from_rgb(36, 34, 44), Color32::from_rgb(20, 19, 25), Color32::from_rgb(40, 38, 48))
        } else {
            (Color32::from_rgb(236, 234, 240), Color32::from_rgb(246, 245, 249), Color32::from_rgb(255, 255, 255), Color32::from_rgb(226, 224, 232))
        };
        v.panel_fill = panel;
        v.window_fill = window;
        v.extreme_bg_color = extreme;
        v.faint_bg_color = faint;
        v.hyperlink_color = accent;
        v.selection.bg_fill = accent.gamma_multiply(if self.is_dark() { 0.55 } else { 0.35 });
        v.selection.stroke = Stroke::new(1.0, accent);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(6);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(4);
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.8));
        v.widgets.active.bg_fill = accent.gamma_multiply(0.7);
        let theme = if self.is_dark() { Theme::Dark } else { Theme::Light };
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, v);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = egui::vec2(6.0, 4.0);
            s.spacing.button_padding = egui::vec2(6.0, 3.0);
            s.spacing.interact_size.y = 22.0;
        });
        ctx.set_zoom_factor(self.ui_scale.clamp(0.8, 2.0));
    }
}
