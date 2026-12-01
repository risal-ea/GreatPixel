//! Animated GIF: exact palette when the sprite uses ≤255 colors (typical for pixel art),
//! NeuQuant otherwise. Fully transparent and half-transparent pixels use the transparent index.

use crate::{ExportError, PlaybackFrame};
use gif::{DisposalMethod, Encoder, Frame, Repeat};
use std::collections::HashMap;

const MAX_COLORS: usize = 255;

pub fn encode(frames: &[PlaybackFrame]) -> Result<Vec<u8>, ExportError> {
    let first = frames.first().ok_or_else(|| ExportError::Invalid("nothing to export".into()))?;
    let (w, h) = (first.image.width(), first.image.height());
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(ExportError::Invalid("GIF frames must be under 65536 px; lower the scale".into()));
    }
    let palette = Palette::build(frames);
    let transparent = palette.len() as u8;
    let mut rgb: Vec<u8> = palette.colors().flat_map(|c| [c[0], c[1], c[2]]).collect();
    rgb.extend([0, 0, 0]); // the transparent slot
    let mut out = Vec::new();
    {
        let err = |e: gif::EncodingError| ExportError::Image(e.to_string());
        let mut enc = Encoder::new(&mut out, w as u16, h as u16, &rgb).map_err(err)?;
        enc.set_repeat(Repeat::Infinite).map_err(err)?;
        for f in frames {
            let indices: Vec<u8> = f.image.pixels().iter().map(|p| if p.a < 128 { transparent } else { palette.index([p.r, p.g, p.b]) }).collect();
            let frame = Frame {
                width: w as u16,
                height: h as u16,
                buffer: indices.into(),
                transparent: Some(transparent),
                // GIF delays are in 1/100 s; browsers treat < 2 as slow, so clamp.
                delay: (f.duration_ms as f32 / 10.0).round().max(2.0) as u16,
                dispose: DisposalMethod::Background,
                ..Default::default()
            };
            enc.write_frame(&frame).map_err(err)?;
        }
    }
    Ok(out)
}

enum Palette {
    Exact(Vec<[u8; 3]>, HashMap<[u8; 3], u8>),
    Quantized(color_quant::NeuQuant, Vec<[u8; 3]>),
}

impl Palette {
    fn build(frames: &[PlaybackFrame]) -> Self {
        let mut colors = Vec::new();
        let mut map = HashMap::new();
        let opaque = || frames.iter().flat_map(|f| f.image.pixels()).filter(|p| p.a >= 128);
        for p in opaque() {
            let c = [p.r, p.g, p.b];
            if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(c) {
                if colors.len() == MAX_COLORS {
                    let samples: Vec<u8> = opaque().flat_map(|p| [p.r, p.g, p.b, 255]).collect();
                    let nq = color_quant::NeuQuant::new(10, MAX_COLORS, &samples);
                    let table = nq.color_map_rgb().as_chunks::<3>().0.to_vec();
                    return Palette::Quantized(nq, table);
                }
                slot.insert(colors.len() as u8);
                colors.push(c);
            }
        }
        Palette::Exact(colors, map)
    }

    fn len(&self) -> usize {
        match self {
            Palette::Exact(c, _) | Palette::Quantized(_, c) => c.len(),
        }
    }

    fn colors(&self) -> impl Iterator<Item = &[u8; 3]> {
        match self {
            Palette::Exact(c, _) | Palette::Quantized(_, c) => c.iter(),
        }
    }

    fn index(&self, c: [u8; 3]) -> u8 {
        match self {
            Palette::Exact(_, map) => map[&c],
            Palette::Quantized(nq, _) => nq.index_of(&[c[0], c[1], c[2], 255]) as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{playback_frames, test_util::sprite};

    #[test]
    fn gif_round_trips_frames_delays_and_transparency() {
        let frames = playback_frames(&sprite(), None, 2).unwrap();
        let bytes = encode(&frames).unwrap();
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut dec = opts.read_info(bytes.as_slice()).unwrap();
        let mut delays = Vec::new();
        let mut first = None;
        while let Some(f) = dec.read_next_frame().unwrap() {
            delays.push(f.delay);
            first.get_or_insert_with(|| f.buffer.to_vec());
        }
        assert_eq!(delays, [10, 10, 20]);
        let px = first.unwrap();
        let at = |x: usize, y: usize| &px[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4];
        assert_eq!(at(0, 2), [0, 0, 0, 255], "dot at (0,1) scaled ×2");
        assert_eq!(at(5, 5)[3], 0, "transparent background");
    }

    #[test]
    fn many_colors_are_quantized() {
        let mut img = gp_core::PixelBuffer::new(32, 16);
        for (i, p) in img.pixels_mut().iter_mut().enumerate() {
            *p = gp_core::Rgba::rgb((i % 256) as u8, (i / 2 % 256) as u8, 7);
        }
        let frames = [PlaybackFrame { image: img, duration_ms: 100 }];
        assert!(encode(&frames).is_ok());
    }
}
