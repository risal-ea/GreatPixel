//! Side panels: toolbar, tool options, palette, layers, history and the status bar.

use crate::{
    commands::Cmd,
    icons::{Icon, Icons},
    state::{EditorState, Tool},
};
use egui::{Color32, RichText, Sense, Stroke, Vec2, vec2};
use gp_core::{Document, Owner, Rgba};

pub fn c32(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

pub fn rgba(c: Color32) -> Rgba {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Rgba::new(r, g, b, a)
}

/// Vertical tool strip on the left edge.
pub fn toolbar(ui: &mut egui::Ui, st: &EditorState, icons: &Icons, accent: Color32, cmds: &mut Vec<Cmd>) {
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        for &t in &Tool::ALL {
            let selected = st.tool == t;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
            let bg = if selected {
                accent.gamma_multiply(0.45)
            } else if resp.hovered() {
                ui.visuals().widgets.hovered.weak_bg_fill
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, 6.0, bg);
            if selected {
                ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, accent), egui::StrokeKind::Inside);
            }
            icons.image(Icon::Tool(t), 32.0).paint_at(ui, egui::Rect::from_center_size(rect.center(), Vec2::splat(32.0)));
            let key = format!("{:?}", t.key());
            if resp.on_hover_text(format!("{}  ({key})", t.name())).clicked() {
                cmds.push(Cmd::Tool(t));
            }
            ui.add_space(2.0);
        }
        ui.add_space(10.0);
        color_well(ui, st, cmds);
    });
}

/// Foreground/background color squares (click FG/BG to edit via the palette panel, click arrows to swap).
fn color_well(ui: &mut egui::Ui, st: &EditorState, cmds: &mut Vec<Cmd>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 40.0), Sense::click());
    let p = ui.painter();
    let bg = egui::Rect::from_min_size(rect.min + vec2(12.0, 16.0), Vec2::splat(22.0));
    let fg = egui::Rect::from_min_size(rect.min + vec2(2.0, 4.0), Vec2::splat(22.0));
    for (r, c) in [(bg, st.bg), (fg, st.fg)] {
        swatch(p, r, c);
        p.rect_stroke(r, 2.0, Stroke::new(1.0, ui.visuals().text_color()), egui::StrokeKind::Inside);
    }
    if resp.on_hover_text("Foreground / background — click to swap (X)").clicked() {
        cmds.push(Cmd::SwapColors);
    }
}

/// Paints a color swatch with a checkerboard under transparency.
pub fn swatch(p: &egui::Painter, r: egui::Rect, c: Rgba) {
    if c.a < 255 {
        p.rect_filled(r, 2.0, Color32::from_gray(200));
        let half = r.width() / 2.0;
        p.rect_filled(egui::Rect::from_min_size(r.min, Vec2::splat(half)), 0.0, Color32::from_gray(150));
        p.rect_filled(egui::Rect::from_min_size(r.min + Vec2::splat(half), Vec2::splat(half)), 0.0, Color32::from_gray(150));
    }
    p.rect_filled(r, 2.0, c32(c));
}

/// Context-sensitive options strip shown above the canvas.
pub fn tool_options(ui: &mut egui::Ui, st: &mut EditorState) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(st.tool.name()).strong());
        ui.separator();
        let o = &mut st.options;
        match st.tool {
            Tool::Pencil | Tool::Eraser | Tool::Line | Tool::Rect | Tool::Ellipse => {
                ui.label("Size");
                ui.add(egui::DragValue::new(&mut o.brush_size).range(1..=crate::state::MAX_BRUSH).suffix(" px"));
                if matches!(st.tool, Tool::Pencil | Tool::Eraser) {
                    ui.checkbox(&mut o.pixel_perfect, "Pixel-perfect").on_hover_text("Removes L-shaped corners from freehand strokes (size 1)");
                }
                if matches!(st.tool, Tool::Rect | Tool::Ellipse) {
                    ui.checkbox(&mut o.shape_filled, "Filled");
                }
                ui.separator();
                ui.label("Mirror");
                ui.toggle_value(&mut o.mirror_x, "X");
                ui.toggle_value(&mut o.mirror_y, "Y");
            }
            Tool::Fill => {
                ui.checkbox(&mut o.fill_contiguous, "Contiguous").on_hover_text("Off: replace every pixel of that color in the layer");
            }
            Tool::Eyedropper => {
                ui.checkbox(&mut o.sample_merged, "Sample all layers");
                ui.label(RichText::new("Right-click picks the background color").weak());
            }
            Tool::Select => {
                ui.label(RichText::new("Drag to select · click to deselect · Select All · Delete clears").weak());
            }
            Tool::Move => {
                ui.label(RichText::new("Drag moves the selection, or the whole layer if nothing is selected").weak());
            }
        }
        if st.tool.is_brush() || st.tool == Tool::Fill {
            ui.separator();
            ui.label(RichText::new("Alt: pick color · Right-click: BG color").weak());
        }
    });
}

/// Palette actions shared by the panel's ⚙ menu and the Palette menu.
pub const PALETTE_CMDS: [Cmd; 4] = [Cmd::AddFgToPalette, Cmd::ResetPalette, Cmd::LoadPalette, Cmd::SavePalette];

pub fn palette_panel(ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, icons: &Icons, cmds: &mut Vec<Cmd>) {
    ui.horizontal(|ui| {
        let mut fg = c32(st.fg);
        if ui.color_edit_button_srgba(&mut fg).on_hover_text("Foreground color").changed() {
            st.fg = rgba(fg);
        }
        let mut bg = c32(st.bg);
        if ui.color_edit_button_srgba(&mut bg).on_hover_text("Background color").changed() {
            st.bg = rgba(bg);
        }
        ui.label(RichText::new(st.fg.to_hex()).monospace());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_image_button(icons.image(Icon::Gear, 16.0), |ui| {
                for c in PALETTE_CMDS {
                    if ui.button(c.label()).clicked() {
                        cmds.push(c);
                        ui.close();
                    }
                }
            });
            if icons.button(ui, Icon::Plus, "Add foreground color to palette").clicked() {
                cmds.push(Cmd::AddFgToPalette);
            }
        });
    });
    ui.add_space(4.0);

    let colors = doc.structure().palette.colors.clone();
    let size = 20.0;
    let per_row = ((ui.available_width() + 2.0) / (size + 2.0)).floor().max(1.0) as usize;
    let mut remove = None;
    egui::ScrollArea::vertical().id_salt("palette").show(ui, |ui| {
        for row in colors.chunks(per_row).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for (i, &c) in row.1.iter().enumerate() {
                    let idx = row.0 * per_row + i;
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                    swatch(ui.painter(), r, c);
                    if c == st.fg {
                        ui.painter().rect_stroke(r, 2.0, Stroke::new(2.0, ui.visuals().strong_text_color()), egui::StrokeKind::Inside);
                    }
                    let resp = resp.on_hover_text(format!("{idx}: {}", c.to_hex()));
                    if resp.clicked() {
                        st.fg = c;
                    }
                    if resp.secondary_clicked() {
                        st.bg = c;
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Use as background").clicked() {
                            st.bg = c;
                            ui.close();
                        }
                        if ui.button("Remove from palette").clicked() {
                            remove = Some(idx);
                            ui.close();
                        }
                    });
                }
            });
        }
    });
    if let Some(i) = remove {
        let mut p = doc.structure().palette.clone();
        p.colors.remove(i);
        let _ = doc.set_palette(Owner::User, p);
    }
}

pub fn layers_panel(
    ui: &mut egui::Ui,
    doc: &mut Document,
    st: &mut EditorState,
    icons: &Icons,
    cmds: &mut Vec<Cmd>,
    renaming: &mut Option<(gp_core::LayerId, String)>,
) {
    ui.horizontal(|ui| {
        for (c, icon) in [
            (Cmd::AddLayer, Icon::Plus),
            (Cmd::DuplicateLayer, Icon::Duplicate),
            (Cmd::DeleteLayer, Icon::Trash),
            (Cmd::LayerUp, Icon::Up),
            (Cmd::LayerDown, Icon::Down),
        ] {
            icons.cmd_button(ui, icon, c, cmds);
        }
    });
    if let Ok(layer) = doc.layer(st.active_layer) {
        let mut opacity = (layer.opacity * 100.0).round() as u32;
        ui.horizontal(|ui| {
            ui.label("Opacity");
            let r = ui.add(egui::Slider::new(&mut opacity, 0..=100).suffix("%"));
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                let id = st.active_layer;
                let _ = doc.update_layer(Owner::User, id, |l| l.opacity = opacity as f32 / 100.0);
            }
        });
    }
    ui.separator();

    let layers: Vec<_> = doc.structure().layers.iter().rev().cloned().collect();
    egui::ScrollArea::vertical().id_salt("layers").show(ui, |ui| {
        for l in layers {
            let active = l.id == st.active_layer;
            let fill = if active { ui.visuals().selection.bg_fill } else { Color32::TRANSPARENT };
            egui::Frame::new().fill(fill).corner_radius(4.0).inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let eye = if l.visible { Icon::Eye } else { Icon::EyeOff };
                    if icons.button(ui, eye, "Show / hide").clicked() {
                        doc.set_layer_visible(l.id, !l.visible);
                    }
                    let lock = if l.locked { Icon::Lock } else { Icon::Unlock };
                    if icons.button(ui, lock, "Lock / unlock (locked layers are also read-only to agents)").clicked() {
                        let _ = doc.update_layer(Owner::User, l.id, |x| x.locked = !x.locked);
                    }
                    match renaming {
                        Some((id, text)) if *id == l.id => {
                            let r = ui.text_edit_singleline(text);
                            r.request_focus();
                            if r.lost_focus() {
                                let name = text.trim().to_owned();
                                if !name.is_empty() {
                                    let _ = doc.update_layer(Owner::User, l.id, |x| x.name = name);
                                }
                                *renaming = None;
                            }
                        }
                        _ => {
                            let label = match doc.structure().layer_tileset(l.id) {
                                Some(t) => format!("{}  [tiles: {}]", l.name, t.name),
                                None => l.name.clone(),
                            };
                            let text = if l.visible { RichText::new(label) } else { RichText::new(label).weak() };
                            let r = ui.add(egui::Label::new(text).sense(Sense::click()).selectable(false));
                            if r.clicked() {
                                st.active_layer = l.id;
                            }
                            if r.double_clicked() {
                                *renaming = Some((l.id, l.name.clone()));
                            }
                            r.on_hover_text("Click to select · double-click to rename");
                        }
                    }
                    ui.allocate_space(vec2(ui.available_width(), 0.0));
                });
            });
        }
    });
}

/// Undo history, labelled with who made each change (`agent_name` resolves agent session ids).
pub fn history_panel(ui: &mut egui::Ui, doc: &Document, agent_name: &dyn Fn(u32) -> String) {
    egui::ScrollArea::vertical().id_salt("history").stick_to_bottom(true).show(ui, |ui| {
        let entries = doc.history.entries();
        if entries.is_empty() {
            ui.label(RichText::new("No edits yet").weak());
        }
        for e in entries {
            let who = match e.owner {
                Owner::User => "You".to_owned(),
                Owner::Agent(id) => agent_name(id),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(who).small().weak());
                ui.label(&e.label);
            });
        }
    });
}

pub fn status_bar(ui: &mut egui::Ui, doc: &Document, st: &EditorState, path: Option<&std::path::Path>) {
    ui.horizontal(|ui| {
        let s = doc.structure();
        ui.label(format!("{}×{}", s.width, s.height));
        ui.separator();
        match st.hover_px {
            Some((x, y)) => ui.label(format!("x{x} y{y}")),
            None => ui.label("—"),
        };
        ui.separator();
        ui.label(format!("{:.0}%", st.view.zoom * 100.0));
        ui.separator();
        ui.label(format!("frame {}/{}", st.active_frame + 1, s.frames.len()));
        if let (Some((x, y)), Ok(f)) = (st.hover_px, doc.frame_id(st.active_frame)) {
            let c = gp_core::composite::composite_pixel(&doc.sprite, f, x, y).unwrap_or_default();
            ui.separator();
            let idx = s.palette.index_of(c).map(|i| format!("idx {i} ")).unwrap_or_default();
            ui.label(RichText::new(format!("{idx}{}", if c.is_transparent() { "transparent".into() } else { c.to_hex() })).monospace());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((msg, _)) = &st.status {
                ui.label(RichText::new(msg).color(ui.visuals().warn_fg_color));
            } else if let Some(p) = path {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                ui.label(RichText::new(format!("{name}{}", if doc.is_modified() { " •" } else { "" })).weak());
            }
        });
    });
}
