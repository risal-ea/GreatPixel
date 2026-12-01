//! Export panel: format, scope and options with a live sheet preview. Writing files is done by
//! `files::export` when the panel asks for it.

use crate::textures::{Checker, FULL_UV, centered_rect, integer_fit, upload};
use egui::{RichText, TextureHandle};
use gp_core::Document;
use gp_export::{ExportOptions, Format, Layout};
use serde::{Deserialize, Serialize};

/// Persisted export choices.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    pub format: Format,
    pub opts: ExportOptions,
    pub base_name: String,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self { format: Format::SheetJson, opts: ExportOptions::default(), base_name: "sprite".into() }
    }
}

#[derive(Default)]
pub struct ExportPanel {
    pub settings: ExportSettings,
    /// Sheet preview, rebuilt when the document or options change.
    preview: Option<(String, TextureHandle, (u32, u32))>,
    preview_error: Option<String>,
    checker: Checker,
    ffmpeg: Option<Option<std::path::PathBuf>>,
}

impl ExportPanel {
    pub fn new(settings: ExportSettings) -> Self {
        Self { settings, ..Default::default() }
    }

    /// Returns true when the user pressed Export.
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &Document) -> bool {
        let s = &mut self.settings;
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            for f in Format::ALL {
                ui.selectable_value(&mut s.format, f, f.name());
            }
        });
        ui.separator();
        egui::Grid::new("export-opts").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Frames");
            let current = s.opts.tag.clone().unwrap_or_else(|| "All frames".into());
            egui::ComboBox::from_id_salt("export-tag").selected_text(current).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.opts.tag, None, "All frames");
                for t in &doc.structure().tags {
                    ui.selectable_value(&mut s.opts.tag, Some(t.name.clone()), &t.name);
                }
            });
            ui.end_row();
            match s.format {
                Format::SheetJson | Format::Godot | Format::Unity => {
                    let sh = &mut s.opts.sheet;
                    ui.label("Layout");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut sh.layout, Layout::Grid, "Grid").on_hover_text("Equal cells; slice by frame size");
                        ui.radio_value(&mut sh.layout, Layout::Packed, "Packed").on_hover_text("Trimmed and packed; positions are in the data file");
                    });
                    ui.end_row();
                    if sh.layout == Layout::Grid {
                        ui.label("Columns");
                        ui.add(egui::DragValue::new(&mut sh.columns).range(0..=256).custom_formatter(|v, _| if v == 0.0 { "auto".into() } else { format!("{v}") }));
                        ui.end_row();
                    }
                    ui.label("Padding");
                    ui.add(egui::DragValue::new(&mut sh.padding).range(0..=16).suffix(" px"));
                    ui.end_row();
                    ui.label("Scale");
                    ui.add(egui::DragValue::new(&mut sh.scale).range(1..=16).suffix("×"));
                    ui.end_row();
                }
                Format::Tiled => {}
                Format::Gif | Format::Mp4 => {
                    ui.label("Scale");
                    ui.add(egui::DragValue::new(&mut s.opts.anim_scale).range(1..=32).suffix("×"));
                    ui.end_row();
                }
            }
            match s.format {
                Format::Godot => {
                    ui.label("Project folder");
                    ui.text_edit_singleline(&mut s.opts.godot_res_dir).on_hover_text("Where the PNG will live in your Godot project, e.g. res://sprites");
                    ui.end_row();
                }
                Format::Unity => {
                    ui.label("Pixels per unit");
                    ui.add(egui::DragValue::new(&mut s.opts.unity_ppu).range(1..=1024));
                    ui.end_row();
                }
                Format::Mp4 => {
                    ui.label("Background");
                    let [r, g, b] = s.opts.video_background;
                    let mut c = egui::Color32::from_rgb(r, g, b);
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        s.opts.video_background = [c.r(), c.g(), c.b()];
                    }
                    ui.end_row();
                }
                _ => {}
            }
            ui.label("File name");
            ui.text_edit_singleline(&mut s.base_name);
            ui.end_row();
        });
        ui.label(RichText::new(description(s.format)).weak().small());
        if s.format == Format::Mp4 && self.ffmpeg.get_or_insert_with(gp_export::video::find_ffmpeg).is_none() {
            ui.colored_label(ui.visuals().warn_fg_color, "ffmpeg not found. Install it (macOS: brew install ffmpeg) to export MP4.");
        }
        ui.add_space(4.0);
        if ui.add(egui::Button::new(RichText::new(format!("Export {}…", s.format.name())).strong()).min_size(egui::vec2(160.0, 28.0))).clicked() {
            export = true;
        }
        ui.separator();
        self.preview_ui(ui, doc);
        export
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui, doc: &Document) {
        let s = &self.settings;
        let sheet_opts = match s.format {
            Format::Gif | Format::Mp4 => gp_export::SheetOptions { scale: 1, ..s.opts.sheet.clone() },
            _ => s.opts.sheet.clone(),
        };
        let key = format!("{}|{:?}|{:?}", doc.revision(), serde_json::to_string(&sheet_opts).unwrap_or_default(), s.opts.tag);
        if self.preview.as_ref().is_none_or(|(k, ..)| *k != key) {
            match gp_export::build_sheet(&doc.sprite, &sheet_opts, s.opts.tag.as_deref()) {
                Ok(sheet) => {
                    let mut slot = self.preview.take().map(|(_, t, _)| t);
                    upload(ui.ctx(), "export-preview", &sheet.image, &mut slot);
                    self.preview = slot.map(|t| (key, t, (sheet.image.width(), sheet.image.height())));
                    self.preview_error = None;
                }
                Err(e) => self.preview_error = Some(e.to_string()),
            }
        }
        if let Some(e) = &self.preview_error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
            return;
        }
        let Some((_, tex, (w, h))) = &self.preview else { return };
        ui.label(RichText::new(format!("Sheet preview · {w}×{h} px")).weak().small());
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let scale = integer_fit(rect.size() - egui::vec2(8.0, 8.0), *w, *h);
        let img = centered_rect(rect.center(), egui::vec2(*w as f32, *h as f32) * scale);
        let painter = ui.painter_at(rect);
        self.checker.paint(ui.ctx(), &painter, img);
        painter.image(tex.id(), img, FULL_UV, egui::Color32::WHITE);
    }
}

fn description(f: Format) -> &'static str {
    match f {
        Format::SheetJson => "PNG sheet + JSON in Aseprite's format: works with existing importers (Phaser, Defold, LÖVE, GameMaker tools…).",
        Format::Gif => "Looping animated GIF with each frame's own duration.",
        Format::Mp4 => "H.264 video for sharing; variable frame durations are kept. Needs ffmpeg.",
        Format::Godot => "PNG sheet + SpriteFrames .tres (one animation per tag). Put both in your project and use an AnimatedSprite2D.",
        Format::Unity => "PNG sheet + .meta (sliced, point-filtered sprites) + an .anim clip per tag. Copy all files into Assets/.",
        Format::Tiled => "Tilesets (PNG + .tsj/.tsx) and the map (.tmj/.tmx) from the first exported frame; pixel layers become image layers.",
    }
}
