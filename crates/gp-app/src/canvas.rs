//! The drawing canvas: renders the composited frame and turns pointer input into document edits.

use crate::{
    agents::Overlay,
    commands::Cmd,
    error::AppError,
    state::{EditorState, Tool},
    textures::{Checker, FULL_UV, centered_rect, upload},
};
use egui::{Color32, Pos2, Rect as ERect, Sense, Stroke, TextureHandle, Vec2, vec2};
use gp_core::{
    Document, EditError, FrameId, LayerId, Owner, PixelBuffer, Rect, Rgba,
    raster::{self, Pt},
};

/// An in-progress drag. Nothing touches the document until release, so a stroke is one undo step.
struct Stroke_ {
    tool: Tool,
    layer: LayerId,
    frame: FrameId,
    base: PixelBuffer,
    color: Rgba,
    start: Pt,
    current: Pt,
    points: Vec<Pt>,
    /// For Move: the selection at drag start.
    sel: Option<Rect>,
}

/// Everything the canvas texture depends on; the texture is rebuilt only when this changes.
#[derive(Clone, PartialEq)]
struct TexKey {
    revision: u64,
    frame: usize,
    stroke_rev: u64,
    onion: Option<(u8, u8, u32)>,
    /// Agent playback progress (edit id, pixels shown).
    reveal: Option<(u64, usize)>,
}

#[derive(Default)]
pub struct Canvas {
    tex: Option<TextureHandle>,
    tex_key: Option<TexKey>,
    /// Agent edit preview awaiting approval, keyed by its id.
    ghost: Option<(u64, TextureHandle)>,
    checker: Checker,
    stroke: Option<Stroke_>,
    preview_rev: u64,
    pan_drag: bool,
    /// Last grid cell of an in-progress tile stroke (the stroke is one open undo transaction).
    tile_stroke: Option<(i32, i32)>,
}

/// What the canvas asks the app to do after a frame (things it cannot do itself).
#[derive(Default)]
pub struct CanvasOutput {
    pub error: Option<String>,
    /// Accept/Reject clicked on the agent approval bar.
    pub cmd: Option<Cmd>,
}

impl Canvas {
    pub fn is_drawing(&self) -> bool {
        self.stroke.is_some() || self.tile_stroke.is_some()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &mut Document, st: &mut EditorState, workspace_bg: Color32, overlay: &Overlay) -> CanvasOutput {
        let mut out = CanvasOutput::default();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, workspace_bg);

        let (w, h) = (doc.sprite.width(), doc.sprite.height());
        if st.view.fit_pending && rect.width() > 10.0 {
            fit(st, rect, w, h);
        }

        self.handle_view_input(ui, &resp, rect, st, w, h);

        let sprite_rect = sprite_rect(rect, st, w, h);
        let (origin, zoom) = (sprite_rect.min, st.view.zoom);
        let to_px = move |p: Pos2| -> Pt {
            let v = (p - origin) / zoom;
            (v.x.floor() as i32, v.y.floor() as i32)
        };

        // ---- pointer → tools ----
        let hover = resp.hover_pos().map(to_px);
        st.hover_px = hover.filter(|&(x, y)| x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h);
        if !self.pan_drag
            && let Err(e) = self.handle_tool_input(ui, &resp, doc, st, &to_px) {
                out.error = Some(e.to_string());
            }

        // ---- render ----
        self.checker.paint(ui.ctx(), &painter, sprite_rect);
        self.update_texture(ui.ctx(), doc, st, overlay);
        if let Some(tex) = &self.tex {
            painter.image(tex.id(), sprite_rect, FULL_UV, Color32::WHITE);
        }
        out.cmd = self.agent_overlay(ui, &painter, rect, sprite_rect, st.view.zoom, overlay);
        if st.view.show_grid && st.view.zoom >= 8.0 {
            draw_grid(&painter, sprite_rect, st.view.zoom, w, h, rect);
        }
        painter.rect_stroke(sprite_rect, 0.0, Stroke::new(1.0, Color32::from_black_alpha(90)), egui::StrokeKind::Outside);
        if let Some(ts) = doc.structure().layer_tileset(st.active_layer) {
            let accent = ui.visuals().selection.stroke.color;
            Self::draw_tile_grid(&painter, sprite_rect, st.view.zoom, (ts.tile_w, ts.tile_h), (w, h), hover, accent);
        }

        // Selection marquee (follows an in-progress Move).
        let sel = match &self.stroke {
            Some(s) if s.tool == Tool::Select => Rect::from_corners(s.start.0, s.start.1, s.current.0, s.current.1, w, h),
            Some(s) if s.tool == Tool::Move => s.sel.map(|r| offset_rect(r, s.current.0 - s.start.0, s.current.1 - s.start.1)),
            _ => st.selection,
        };
        if let Some(r) = sel {
            let t = ui.input(|i| i.time) as f32;
            draw_marquee(&painter, px_rect(sprite_rect, st.view.zoom, r), t);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }

        // Brush footprint under the cursor.
        if let Some((x, y)) = hover
            && st.tool.is_brush()
            && resp.hovered()
        {
            let n = st.options.brush_size as i32;
            let (x0, y0) = (x - (n - 1) / 2, y - (n - 1) / 2);
            let r = ERect::from_min_size(sprite_rect.min + vec2(x0 as f32, y0 as f32) * st.view.zoom, Vec2::splat(n as f32 * st.view.zoom));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_white_alpha(200)), egui::StrokeKind::Inside);
            painter.rect_stroke(r.expand(1.0), 0.0, Stroke::new(1.0, Color32::from_black_alpha(160)), egui::StrokeKind::Inside);
        }

        if resp.hovered() {
            let icon = match st.tool {
                Tool::Move => egui::CursorIcon::Move,
                _ if self.pan_drag => egui::CursorIcon::Grabbing,
                _ => egui::CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        out
    }

    fn handle_view_input(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: ERect, st: &mut EditorState, w: u32, h: u32) {
        let (zoom_delta, scroll, space) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.key_down(egui::Key::Space)));
        if resp.hovered() {
            // Pinch / Ctrl+wheel zooms around the cursor; plain scroll pans.
            if (zoom_delta - 1.0).abs() > f32::EPSILON {
                let anchor = resp.hover_pos().unwrap_or(rect.center());
                let old = st.view.zoom;
                st.view.zoom = (old * zoom_delta).clamp(0.5, 128.0);
                zoom_around(st, rect, anchor, old);
            } else if scroll != Vec2::ZERO {
                st.view.pan += scroll;
            }
        }
        // Middle-drag or Space+drag pans.
        let pan_now = resp.dragged_by(egui::PointerButton::Middle) || (space && resp.dragged_by(egui::PointerButton::Primary));
        if pan_now {
            st.view.pan += resp.drag_delta();
        }
        self.pan_drag = pan_now || (space && resp.hovered());
        // Keep at least part of the sprite on screen.
        let lim = vec2(rect.width() / 2.0 + w as f32 * st.view.zoom / 2.0, rect.height() / 2.0 + h as f32 * st.view.zoom / 2.0) - Vec2::splat(24.0);
        st.view.pan = st.view.pan.clamp(-lim.max(Vec2::ZERO), lim.max(Vec2::ZERO));
    }

    fn handle_tool_input(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        doc: &mut Document,
        st: &mut EditorState,
        to_px: &dyn Fn(Pos2) -> Pt,
    ) -> Result<(), AppError> {
        let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos()) else { return Ok(()) };
        let p = to_px(pos);
        if let Some(ts) = doc.structure().layer_tileset(st.active_layer)
            && matches!(st.tool, Tool::Pencil | Tool::Eraser | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Fill | Tool::Eyedropper)
        {
            let tile = (ts.tile_w as i32, ts.tile_h as i32);
            return self.handle_tile_input(ui, resp, doc, st, p, tile);
        }
        let (alt, secondary) = ui.input(|i| (i.modifiers.alt, i.pointer.secondary_down() || i.pointer.secondary_released()));
        let frame = doc.frame_id(st.active_frame)?;
        let tool = if alt && st.tool.is_brush() || alt && st.tool == Tool::Fill { Tool::Eyedropper } else { st.tool };

        use egui::PointerButton::{Primary, Secondary};
        let drag_start = resp.drag_started_by(Primary) || resp.drag_started_by(Secondary);
        let pressed = drag_start || (resp.clicked() || resp.secondary_clicked()) && self.stroke.is_none();
        let released = resp.drag_stopped_by(Primary) || resp.drag_stopped_by(Secondary) || resp.clicked() || resp.secondary_clicked();
        // Drags are detected after a small movement; start the stroke where the button went down.
        let start = if drag_start { ui.input(|i| i.pointer.press_origin()).map(to_px).unwrap_or(p) } else { p };

        match tool {
            Tool::Eyedropper => {
                if resp.is_pointer_button_down_on() || resp.clicked() || resp.secondary_clicked() {
                    let c = if st.options.sample_merged {
                        gp_core::composite::composite_pixel(&doc.sprite, frame, p.0, p.1)
                    } else {
                        doc.sprite.cel_buffer(st.active_layer, frame).and_then(|b| b.get(p.0, p.1))
                    };
                    if let Some(c) = c {
                        if secondary { st.bg = c } else { st.fg = c }
                    }
                }
                return Ok(());
            }
            Tool::Fill => {
                if resp.clicked() || resp.secondary_clicked() {
                    let color = if resp.secondary_clicked() { st.bg } else { st.fg };
                    let empty = PixelBuffer::new(doc.sprite.width(), doc.sprite.height());
                    let buf = doc.sprite.cel_buffer(st.active_layer, frame).unwrap_or(&empty);
                    let mut pts = raster::flood_fill(buf, p.0, p.1, st.options.fill_contiguous);
                    if let Some(sel) = st.selection {
                        pts.retain(|&(x, y)| sel.contains(x as u32, y as u32));
                    }
                    doc.paint(Owner::User, st.active_layer, frame, &pts, color)?;
                }
                return Ok(());
            }
            _ => {}
        }

        if pressed && self.stroke.is_none() {
            if tool != Tool::Select {
                // Fail fast on locked layers before the user draws a whole stroke.
                if let Ok(l) = doc.layer(st.active_layer)
                    && l.locked
                {
                    return Err(EditError::LayerLocked(l.name.clone()).into());
                }
            }
            let base = doc
                .sprite
                .cel_buffer(st.active_layer, frame)
                .cloned()
                .unwrap_or_else(|| PixelBuffer::new(doc.sprite.width(), doc.sprite.height()));
            let color = match tool {
                Tool::Eraser => Rgba::TRANSPARENT,
                _ if secondary => st.bg,
                _ => st.fg,
            };
            self.stroke = Some(Stroke_ { tool, layer: st.active_layer, frame, base, color, start, current: start, points: vec![start], sel: st.selection });
        }

        let Some(s) = &mut self.stroke else { return Ok(()) };
        if s.current != p {
            if matches!(s.tool, Tool::Pencil | Tool::Eraser) {
                let seg = raster::line(s.current.0, s.current.1, p.0, p.1);
                s.points.extend(seg.into_iter().skip(1));
            }
            s.current = p;
            self.preview_rev += 1;
        }

        if released {
            let s = self.stroke.take().expect("stroke exists");
            self.preview_rev += 1;
            match s.tool {
                Tool::Select => {
                    let (w, h) = (doc.sprite.width(), doc.sprite.height());
                    st.selection = if s.start == s.current && resp.clicked() {
                        None
                    } else {
                        Rect::from_corners(s.start.0, s.start.1, s.current.0, s.current.1, w, h)
                    };
                }
                _ => {
                    let result = render_stroke(&s, st);
                    let label = s.tool.name();
                    doc.set_cel_pixels(Owner::User, label, s.layer, s.frame, &result)?;
                    if s.tool == Tool::Move {
                        st.selection = s.sel.map(|r| offset_rect(r, s.current.0 - s.start.0, s.current.1 - s.start.1));
                    }
                }
            }
        }
        Ok(())
    }

    fn update_texture(&mut self, ctx: &egui::Context, doc: &Document, st: &EditorState, overlay: &Overlay) {
        let onion = (st.onion.enabled && !st.playback.playing).then_some((st.onion.before, st.onion.after, st.onion.opacity.to_bits()));
        let reveal = overlay.reveal.as_ref().map(|r| r.key);
        let key = TexKey { revision: doc.revision(), frame: st.active_frame, stroke_rev: self.preview_rev, onion, reveal };
        if self.tex.is_some() && self.tex_key.as_ref() == Some(&key) {
            return;
        }
        let Ok(frame) = doc.frame_id(st.active_frame) else { return };
        let preview = self.stroke.as_ref().filter(|s| s.tool != Tool::Select).map(|s| (s.layer, render_stroke(s, st)));
        let current = gp_core::composite::composite_with(&doc.sprite, frame, preview.as_ref().map(|(l, b)| (*l, b)));
        let mut img = match onion {
            Some((before, after, _)) => {
                let mut under = gp_core::composite::onion_skin(&doc.sprite, st.active_frame, before as usize, after as usize, st.onion.opacity);
                gp_core::composite::blend_onto(&mut under, &current, 1.0);
                under
            }
            None => current,
        };
        // Agent playback: pixels not replayed yet still show what was there before.
        if let Some(r) = &overlay.reveal {
            for &(x, y) in r.hidden {
                img.set(x, y, r.before.get(x, y).unwrap_or_default());
            }
        }
        upload(ctx, "canvas", &img, &mut self.tex);
        self.tex_key = Some(key);
    }
}

impl Canvas {
    /// Tile brush on a tilemap layer: draw/erase cells (drags are one undo step), fill regions,
    /// pick the tile under the cursor (Eyedropper or Alt), right-click erases.
    fn handle_tile_input(&mut self, ui: &egui::Ui, resp: &egui::Response, doc: &mut Document, st: &mut EditorState, p: Pt, (tw, th): (i32, i32)) -> Result<(), AppError> {
        let frame = doc.frame_id(st.active_frame)?;
        let cell = (p.0.div_euclid(tw), p.1.div_euclid(th));
        let (alt, secondary, down) = ui.input(|i| (i.modifiers.alt, i.pointer.secondary_down(), i.pointer.any_down()));
        let active = resp.is_pointer_button_down_on() || resp.clicked() || resp.secondary_clicked();
        if !active {
            if self.tile_stroke.take().is_some() && !down {
                doc.commit();
            }
            return Ok(());
        }
        let grid = doc.sprite.tile_grid(st.active_layer, frame);
        if st.tool == Tool::Eyedropper || alt {
            if let Some(t) = grid.and_then(|g| g.get(cell.0.max(0) as u32, cell.1.max(0) as u32)) {
                st.tile = t;
            }
            return Ok(());
        }
        let tile = (st.tool != Tool::Eraser && !secondary).then_some(st.tile);
        if st.tool == Tool::Fill {
            if resp.clicked() || resp.secondary_clicked() {
                let cells: Vec<_> = match grid {
                    Some(g) if cell.0 >= 0 && cell.1 >= 0 => g.flood(cell.0 as u32, cell.1 as u32).into_iter().map(|(c, r)| (c, r, tile)).collect(),
                    _ => vec![(cell.0.max(0) as u32, cell.1.max(0) as u32, tile)],
                };
                doc.set_tiles(Owner::User, st.active_layer, frame, &cells)?;
            }
            return Ok(());
        }
        // Brush: walk the cells between the last and current position so fast drags leave no gaps.
        let from = match self.tile_stroke {
            Some(last) => last,
            None => {
                doc.begin(Owner::User, "Place tiles");
                cell
            }
        };
        let cells: Vec<_> = raster::line(from.0, from.1, cell.0, cell.1)
            .into_iter()
            .filter(|&(c, r)| c >= 0 && r >= 0)
            .map(|(c, r)| (c as u32, r as u32, tile))
            .collect();
        self.tile_stroke = Some(cell);
        let result = doc.set_tiles(Owner::User, st.active_layer, frame, &cells);
        if resp.clicked() || resp.secondary_clicked() || resp.drag_stopped() {
            self.tile_stroke = None;
            doc.commit();
        }
        result?;
        Ok(())
    }

    /// Tile grid lines and the hovered cell, while a tilemap layer is active.
    fn draw_tile_grid(painter: &egui::Painter, sprite: ERect, zoom: f32, (tw, th): (u32, u32), (w, h): (u32, u32), hover: Option<Pt>, accent: Color32) {
        let stroke = Stroke::new(1.0, accent.gamma_multiply(0.35));
        for x in (tw..w).step_by(tw as usize) {
            painter.vline(sprite.min.x + x as f32 * zoom, sprite.y_range(), stroke);
        }
        for y in (th..h).step_by(th as usize) {
            painter.hline(sprite.x_range(), sprite.min.y + y as f32 * zoom, stroke);
        }
        if let Some((x, y)) = hover.filter(|&(x, y)| x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h) {
            let (c, r) = (x as u32 / tw, y as u32 / th);
            let cell = ERect::from_min_size(sprite.min + vec2((c * tw) as f32, (r * th) as f32) * zoom, vec2(tw as f32, th as f32) * zoom);
            painter.rect_stroke(cell, 0.0, Stroke::new(2.0, accent), egui::StrokeKind::Inside);
        }
    }

    /// Agent cursor, approval ghost and the Accept/Reject bar. Returns the user's choice.
    fn agent_overlay(&mut self, ui: &egui::Ui, painter: &egui::Painter, canvas: ERect, sprite: ERect, zoom: f32, overlay: &Overlay) -> Option<Cmd> {
        if let Some(((x, y), color, name)) = overlay.cursor {
            let c = sprite.min + vec2(x as f32 + 0.5, y as f32 + 0.5) * zoom;
            painter.circle_stroke(c, (zoom * 0.5).max(3.0) + 2.0, Stroke::new(2.0, color));
            let galley = painter.layout_no_wrap(name.to_owned(), egui::FontId::proportional(12.0), Color32::BLACK);
            let label = ERect::from_min_size(c + vec2(10.0, 8.0), galley.size() + vec2(8.0, 4.0));
            painter.rect_filled(label, 4.0, color);
            painter.galley(label.min + vec2(4.0, 2.0), galley, Color32::BLACK);
        }
        let ghost = overlay.ghost.as_ref()?;
        if self.ghost.as_ref().is_none_or(|(id, _)| *id != ghost.id) {
            let mut slot = None;
            upload(ui.ctx(), "agent-ghost", ghost.image, &mut slot);
            self.ghost = slot.map(|t| (ghost.id, t));
        }
        if let Some((_, tex)) = &self.ghost {
            // Pulse the preview so it reads as "not applied yet".
            let t = ui.input(|i| i.time) as f32;
            let alpha = 140 + ((t * 4.0).sin() * 60.0) as i32;
            painter.image(tex.id(), sprite, FULL_UV, Color32::from_white_alpha(alpha.clamp(60, 230) as u8));
            painter.rect_stroke(sprite.expand(3.0), 2.0, Stroke::new(2.0, ghost.color), egui::StrokeKind::Outside);
            ui.ctx().request_repaint();
        }
        let mut choice = None;
        egui::Area::new(egui::Id::unique("approval-bar")).fixed_pos(canvas.center_bottom() - vec2(180.0, 56.0)).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(ghost.color, &ghost.label);
                    if ui.button("Accept  (Enter)").clicked() {
                        choice = Some(Cmd::AcceptAgentEdit);
                    }
                    if ui.button("Reject  (Esc)").clicked() {
                        choice = Some(Cmd::RejectAgentEdit);
                    }
                });
            });
        });
        choice
    }
}

/// Applies a stroke on top of its base buffer, honoring brush size, pixel-perfect and mirroring.
fn render_stroke(s: &Stroke_, st: &EditorState) -> PixelBuffer {
    let (w, h) = (s.base.width(), s.base.height());
    let opt = &st.options;
    let (dx, dy) = (s.current.0 - s.start.0, s.current.1 - s.start.1);
    if s.tool == Tool::Move {
        return match s.sel {
            Some(sel) => {
                // Lift the selected pixels and drop them at the offset.
                let lifted = s.base.copy_rect(sel);
                let mut out = s.base.clone();
                out.write_rect(sel, &vec![Rgba::TRANSPARENT; lifted.len()]);
                for (i, c) in lifted.iter().enumerate() {
                    if !c.is_transparent() {
                        let (x, y) = (sel.x as i32 + (i as u32 % sel.w) as i32, sel.y as i32 + (i as u32 / sel.w) as i32);
                        out.set(x + dx, y + dy, *c);
                    }
                }
                out
            }
            None => gp_core::transform::shift(&s.base, dx, dy, false),
        };
    }
    let (a, b) = (s.start, s.current);
    let mut pts = match s.tool {
        Tool::Pencil | Tool::Eraser => {
            if opt.pixel_perfect && opt.brush_size == 1 { raster::pixel_perfect(&s.points) } else { s.points.clone() }
        }
        Tool::Line => raster::line(a.0, a.1, b.0, b.1),
        Tool::Rect => raster::rect(a.0, a.1, b.0, b.1, opt.shape_filled),
        Tool::Ellipse => raster::ellipse(a.0, a.1, b.0, b.1, opt.shape_filled),
        _ => Vec::new(),
    };
    if opt.brush_size > 1 {
        let n = opt.brush_size as i32;
        let off = (n - 1) / 2;
        pts = raster::dedup(pts.iter().flat_map(|&(x, y)| (0..n * n).map(move |i| (x - off + i % n, y - off + i / n))).collect());
    }
    if opt.mirror_x || opt.mirror_y {
        pts = raster::mirror(&pts, w, h, opt.mirror_x, opt.mirror_y);
    }
    let mut out = s.base.clone();
    for (x, y) in pts {
        if st.selection.is_none_or(|sel| x >= 0 && y >= 0 && sel.contains(x as u32, y as u32)) {
            out.set(x, y, s.color);
        }
    }
    out
}

fn sprite_rect(canvas: ERect, st: &EditorState, w: u32, h: u32) -> ERect {
    centered_rect(canvas.center() + st.view.pan, vec2(w as f32, h as f32) * st.view.zoom)
}

pub fn fit(st: &mut EditorState, rect: ERect, w: u32, h: u32) {
    let z = ((rect.width() - 48.0) / w as f32).min((rect.height() - 48.0) / h as f32);
    st.view.zoom = crate::state::ZOOM_STEPS.iter().copied().rfind(|&s| s <= z).unwrap_or(0.5);
    st.view.pan = Vec2::ZERO;
    st.view.fit_pending = false;
}

fn zoom_around(st: &mut EditorState, rect: ERect, anchor: Pos2, old_zoom: f32) {
    let rel = anchor - (rect.center() + st.view.pan);
    st.view.pan += rel - rel * (st.view.zoom / old_zoom);
}

fn px_rect(sprite_rect: ERect, zoom: f32, r: Rect) -> ERect {
    ERect::from_min_size(sprite_rect.min + vec2(r.x as f32, r.y as f32) * zoom, vec2(r.w as f32, r.h as f32) * zoom)
}

fn offset_rect(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new((r.x as i32 + dx).max(0) as u32, (r.y as i32 + dy).max(0) as u32, r.w, r.h)
}

fn draw_grid(painter: &egui::Painter, r: ERect, zoom: f32, w: u32, h: u32, clip: ERect) {
    let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(128, 128, 140, 60));
    for x in 1..w {
        let sx = r.min.x + x as f32 * zoom;
        if sx >= clip.min.x && sx <= clip.max.x {
            painter.vline(sx, r.y_range(), stroke);
        }
    }
    for y in 1..h {
        let sy = r.min.y + y as f32 * zoom;
        if sy >= clip.min.y && sy <= clip.max.y {
            painter.hline(r.x_range(), sy, stroke);
        }
    }
}

fn draw_marquee(painter: &egui::Painter, r: ERect, t: f32) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.0, Color32::BLACK)));
    let offset = (t * 12.0) % 8.0;
    painter.extend(egui::Shape::dashed_line_with_offset(&pts, Stroke::new(1.0, Color32::WHITE), &[4.0], &[4.0], offset));
}
