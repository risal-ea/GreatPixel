use std::borrow::Cow;

use crate::{
    buffer::PixelBuffer,
    color::Rgba,
    sprite::{FrameId, Layer, LayerId, Sprite},
};

/// Composites visible layers of one frame, bottom to top.
pub fn composite_frame(sprite: &Sprite, frame: FrameId) -> PixelBuffer {
    composite_by(sprite, |layer| sprite.layer_image(layer, frame))
}

/// Like [`composite_frame`], but `replace` stands in for one layer's cel (used for live stroke previews).
pub fn composite_with(sprite: &Sprite, frame: FrameId, replace: Option<(LayerId, &PixelBuffer)>) -> PixelBuffer {
    composite_by(sprite, |layer| match replace {
        Some((id, b)) if id == layer.id => Some(Cow::Borrowed(b)),
        _ => sprite.layer_image(layer, frame),
    })
}

/// Composites cels that are not (yet) in the sprite, e.g. planned in-between frames.
pub fn composite_cels(sprite: &Sprite, cels: &[(LayerId, PixelBuffer)]) -> PixelBuffer {
    composite_by(sprite, |layer| cels.iter().find(|(id, _)| *id == layer.id).map(|(_, b)| Cow::Borrowed(b)))
}

/// The single compositing loop: visible layers bottom to top, each layer's image supplied by `image`.
pub fn composite_by<'a>(sprite: &Sprite, image: impl Fn(&Layer) -> Option<Cow<'a, PixelBuffer>>) -> PixelBuffer {
    let mut out = PixelBuffer::new(sprite.width(), sprite.height());
    for layer in sprite.structure.layers.iter().filter(|l| l.visible) {
        if let Some(b) = image(layer) {
            blend_onto(&mut out, &b, layer.opacity);
        }
    }
    out
}

/// Tint for frames before the current one in onion skinning.
pub const ONION_BEFORE: Rgba = Rgba::rgb(230, 120, 30);
/// Tint for frames after the current one.
pub const ONION_AFTER: Rgba = Rgba::rgb(40, 130, 230);

/// Tinted ghosts of neighbouring frames (farther frames fade), to draw under the current frame.
pub fn onion_skin(sprite: &Sprite, frame_index: usize, before: usize, after: usize, opacity: f32) -> PixelBuffer {
    let frames = &sprite.structure.frames;
    let mut out = PixelBuffer::new(sprite.width(), sprite.height());
    let ghosts = (1..=before)
        .rev()
        .filter_map(|k| frame_index.checked_sub(k).map(|i| (i, k, ONION_BEFORE)))
        .chain((1..=after).rev().map(|k| (frame_index + k, k, ONION_AFTER)).filter(|(i, ..)| *i < frames.len()));
    for (i, k, color) in ghosts {
        let ghost = tint(&composite_frame(sprite, frames[i].id), color, 1.0);
        blend_onto(&mut out, &ghost, opacity / k as f32);
    }
    out
}

pub fn blend_onto(dst: &mut PixelBuffer, src: &PixelBuffer, opacity: f32) {
    for (d, s) in dst.pixels_mut().iter_mut().zip(src.pixels()) {
        if s.a == 255 && opacity >= 1.0 {
            *d = *s;
        } else if s.a != 0 {
            *d = s.over(*d, opacity);
        }
    }
}

/// Tints a composited frame for onion skinning (keeps alpha, scales it by `alpha`).
pub fn tint(buf: &PixelBuffer, color: Rgba, alpha: f32) -> PixelBuffer {
    let mut out = buf.clone();
    for p in out.pixels_mut() {
        if p.a != 0 {
            let mix = |c: u8, t: u8| ((c as u16 + t as u16) / 2) as u8;
            *p = Rgba::new(mix(p.r, color.r), mix(p.g, color.g), mix(p.b, color.b), (p.a as f32 * alpha) as u8);
        }
    }
    out
}

/// Color of one composited pixel (visible layers only) without building the whole frame.
pub fn composite_pixel(sprite: &Sprite, frame: FrameId, x: i32, y: i32) -> Option<Rgba> {
    if x < 0 || y < 0 || x as u32 >= sprite.width() || y as u32 >= sprite.height() {
        return None;
    }
    let mut out = Rgba::TRANSPARENT;
    for layer in sprite.structure.layers.iter().filter(|l| l.visible) {
        if let Some(c) = sprite.layer_pixel(layer, frame, x, y)
            && c.a != 0
        {
            out = c.over(out, layer.opacity);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Owner};

    #[test]
    fn onion_skin_shows_neighbours_only() {
        let mut d = Document::new(4, 1);
        let l = d.structure().layers[0].id;
        for i in 0..3 {
            if i > 0 {
                d.add_frame(Owner::User, i - 1, false).unwrap();
            }
            let f = d.frame_id(i).unwrap();
            d.paint(Owner::User, l, f, &[(i as i32, 0)], Rgba::BLACK).unwrap();
        }
        let o = onion_skin(&d.sprite, 1, 1, 1, 0.5);
        assert!(o.get(0, 0).unwrap().a > 0, "previous frame ghost");
        assert!(o.get(2, 0).unwrap().a > 0, "next frame ghost");
        assert_eq!(o.get(1, 0).unwrap().a, 0, "current frame not ghosted");
        assert!(onion_skin(&d.sprite, 0, 1, 0, 0.5).is_empty(), "nothing before the first frame");
    }

    #[test]
    fn composite_cels_respects_layer_order() {
        let mut d = Document::new(1, 1);
        let bottom = d.structure().layers[0].id;
        let top = d.add_layer(Owner::User, "top", None).unwrap();
        let cels = vec![(top, PixelBuffer::filled(1, 1, Rgba::WHITE)), (bottom, PixelBuffer::filled(1, 1, Rgba::BLACK))];
        assert_eq!(composite_cels(&d.sprite, &cels).get(0, 0), Some(Rgba::WHITE));
    }
}
