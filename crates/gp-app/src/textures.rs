//! GPU texture helpers shared by every view that shows pixels (canvas, preview, dialogs).

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, pos2};
use gp_core::{Document, PixelBuffer};
use std::collections::HashMap;

pub const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// Uploads `buf` into `slot`, reusing the existing texture when there is one.
pub fn upload(ctx: &egui::Context, name: &str, buf: &PixelBuffer, slot: &mut Option<TextureHandle>) {
    let img = ColorImage::from_rgba_unmultiplied([buf.width() as usize, buf.height() as usize], &buf.to_rgba8());
    match slot {
        Some(t) => t.set(img, TextureOptions::NEAREST),
        None => *slot = Some(ctx.load_texture(name, img, TextureOptions::NEAREST)),
    }
}

/// Transparency checkerboard in screen space (8-point squares at any zoom).
#[derive(Default)]
pub struct Checker(Option<TextureHandle>);

impl Checker {
    pub fn paint(&mut self, ctx: &egui::Context, painter: &Painter, r: Rect) {
        let tex = self.0.get_or_insert_with(|| {
            let (a, b) = (Color32::from_gray(204), Color32::from_gray(160));
            ctx.load_texture("checker", ColorImage::new([2, 2], vec![a, b, b, a]), TextureOptions::NEAREST_REPEAT)
        });
        painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(r.width() / 16.0, r.height() / 16.0)), Color32::WHITE);
    }
}

/// Composited frame textures, rebuilt lazily per frame and dropped whenever the document changes.
#[derive(Default)]
pub struct FrameTextures {
    revision: Option<u64>,
    frames: HashMap<usize, TextureHandle>,
}

impl FrameTextures {
    pub fn get(&mut self, ctx: &egui::Context, doc: &Document, index: usize) -> Option<&TextureHandle> {
        if self.revision != Some(doc.revision()) {
            self.revision = Some(doc.revision());
            self.frames.clear();
        }
        let frame = doc.frame_id(index).ok()?;
        Some(self.frames.entry(index).or_insert_with(|| {
            let mut slot = None;
            upload(ctx, &format!("frame-{index}"), &gp_core::composite::composite_frame(&doc.sprite, frame), &mut slot);
            slot.expect("upload fills the slot")
        }))
    }
}

/// Largest whole-number scale at which a `w`×`h` image fits in `avail`, at least 1.
pub fn integer_fit(avail: egui::Vec2, w: u32, h: u32) -> f32 {
    (avail.x / w as f32).min(avail.y / h as f32).floor().max(1.0)
}

/// A rect of `size` centered on `center`, snapped to whole points so pixels stay crisp.
pub fn centered_rect(center: egui::Pos2, size: egui::Vec2) -> Rect {
    Rect::from_min_size((center - size / 2.0).round(), size)
}
