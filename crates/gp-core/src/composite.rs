use crate::{
    buffer::PixelBuffer,
    color::Rgba,
    sprite::{FrameId, LayerId, Sprite},
};

/// Composites visible layers of one frame, bottom to top.
pub fn composite_frame(sprite: &Sprite, frame: FrameId) -> PixelBuffer {
    composite_with(sprite, frame, None)
}

/// Like [`composite_frame`], but `replace` stands in for one layer's cel (used for live stroke previews).
pub fn composite_with(sprite: &Sprite, frame: FrameId, replace: Option<(LayerId, &PixelBuffer)>) -> PixelBuffer {
    let mut out = PixelBuffer::new(sprite.width(), sprite.height());
    for layer in sprite.structure.layers.iter().filter(|l| l.visible) {
        let buf = match replace {
            Some((id, b)) if id == layer.id => Some(b),
            _ => sprite.cel_buffer(layer.id, frame),
        };
        if let Some(b) = buf {
            blend_onto(&mut out, b, layer.opacity);
        }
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
        if let Some(c) = sprite.cel_buffer(layer.id, frame).and_then(|b| b.get(x, y))
            && c.a != 0
        {
            out = c.over(out, layer.opacity);
        }
    }
    Some(out)
}
