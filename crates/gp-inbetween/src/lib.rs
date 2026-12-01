//! In-betweening: generates frames between two keyframes.
//!
//! The modes here are algorithmic (no AI) and work per layer, which suits part-based sprites
//! (a separate layer per arm, leg, weapon…). AI in-betweening plugs in beside these in M4.

mod clusters;

use gp_core::{FrameId, LayerId, PixelBuffer, Sprite, transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TweenMode {
    /// Moves each layer's content as a whole along the offset between keyframes.
    Translate,
    /// Matches same-colored pixel clusters between keyframes and moves each one independently.
    Clusters,
    /// No motion: shows the first keyframe for the first half, the second for the rest.
    Hold,
}

impl TweenMode {
    pub const ALL: [TweenMode; 3] = [TweenMode::Translate, TweenMode::Clusters, TweenMode::Hold];

    pub fn name(self) -> &'static str {
        match self {
            TweenMode::Translate => "Translate",
            TweenMode::Clusters => "Pixel clusters",
            TweenMode::Hold => "Hold",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            TweenMode::Translate => "Slides each layer between its two positions. Best for parts that move without changing shape.",
            TweenMode::Clusters => "Tracks each same-color blob separately. Handles several parts moving in different directions.",
            TweenMode::Hold => "Repeats the keyframes without motion (snappy, stepped timing).",
        }
    }
}

/// One frame between `from` (t = 0) and `to` (t = 1).
pub fn tween(from: &PixelBuffer, to: &PixelBuffer, t: f32, mode: TweenMode) -> PixelBuffer {
    let t = t.clamp(0.0, 1.0);
    match mode {
        TweenMode::Hold => if t < 0.5 { from.clone() } else { to.clone() },
        TweenMode::Translate => translate(from, to, t),
        TweenMode::Clusters => clusters::tween(from, to, t),
    }
}

/// `count` evenly spaced frames strictly between the keyframes.
pub fn inbetweens(from: &PixelBuffer, to: &PixelBuffer, count: usize, mode: TweenMode) -> Vec<PixelBuffer> {
    (1..=count).map(|i| tween(from, to, i as f32 / (count + 1) as f32, mode)).collect()
}

/// Cels for the new frames between two frames of a sprite. Layers in `tweened` are interpolated;
/// every other layer holds its keyframe content. Ready for `Document::insert_frames`.
pub fn plan_frames(
    sprite: &Sprite,
    from: FrameId,
    to: FrameId,
    count: usize,
    mode: TweenMode,
    tweened: &[LayerId],
) -> Vec<Vec<(LayerId, PixelBuffer)>> {
    let empty = PixelBuffer::new(sprite.width(), sprite.height());
    let mut frames: Vec<Vec<(LayerId, PixelBuffer)>> = vec![Vec::new(); count];
    for layer in &sprite.structure.layers {
        let a = sprite.cel_buffer(layer.id, from).unwrap_or(&empty);
        let b = sprite.cel_buffer(layer.id, to).unwrap_or(&empty);
        if a.is_empty() && b.is_empty() {
            continue;
        }
        let m = if tweened.contains(&layer.id) { mode } else { TweenMode::Hold };
        for (frame, buf) in frames.iter_mut().zip(inbetweens(a, b, count, m)) {
            frame.push((layer.id, buf));
        }
    }
    frames
}

/// Shifts `from` toward `to` by the offset between their content; past halfway it shows `to`
/// shifted back, so shape changes swap at the midpoint instead of popping at the end.
fn translate(from: &PixelBuffer, to: &PixelBuffer, t: f32) -> PixelBuffer {
    let (Some(ra), Some(rb)) = (from.content_rect(), to.content_rect()) else {
        return tween(from, to, t, TweenMode::Hold);
    };
    let (dx, dy) = best_offset(from, to, rb.x as i32 - ra.x as i32, rb.y as i32 - ra.y as i32);
    if t < 0.5 {
        transform::shift(from, (dx as f32 * t).round() as i32, (dy as f32 * t).round() as i32, false)
    } else {
        let back = 1.0 - t;
        transform::shift(to, -(dx as f32 * back).round() as i32, -(dy as f32 * back).round() as i32, false)
    }
}

/// Refines a bounding-box offset by testing nearby offsets for the most overlapping pixels.
fn best_offset(from: &PixelBuffer, to: &PixelBuffer, dx: i32, dy: i32) -> (i32, i32) {
    const RADIUS: i32 = 2;
    let opaque: Vec<(i32, i32, gp_core::Rgba)> = (0..from.height() as i32)
        .flat_map(|y| (0..from.width() as i32).map(move |x| (x, y)))
        .filter_map(|(x, y)| from.get(x, y).filter(|c| !c.is_transparent()).map(|c| (x, y, c)))
        .collect();
    let score = |ox: i32, oy: i32| opaque.iter().filter(|&&(x, y, c)| to.get(x + ox, y + oy) == Some(c)).count();
    let mut best = ((dx, dy), score(dx, dy));
    for oy in dy - RADIUS..=dy + RADIUS {
        for ox in dx - RADIUS..=dx + RADIUS {
            let s = score(ox, oy);
            if s > best.1 {
                best = ((ox, oy), s);
            }
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use gp_core::{Document, Owner, Rgba};

    fn dot(x: i32, y: i32) -> PixelBuffer {
        let mut b = PixelBuffer::new(16, 16);
        b.set(x, y, Rgba::BLACK);
        b.set(x + 1, y, Rgba::WHITE);
        b
    }

    #[test]
    fn translate_moves_halfway() {
        let mid = tween(&dot(0, 0), &dot(8, 4), 0.5, TweenMode::Translate);
        assert_eq!(mid.content_rect().map(|r| (r.x, r.y)), Some((4, 2)));
        assert_eq!(mid.get(4, 2), Some(Rgba::BLACK));
    }

    #[test]
    fn inbetween_count_and_endpoints_excluded() {
        let frames = inbetweens(&dot(0, 0), &dot(9, 0), 2, TweenMode::Translate);
        let xs: Vec<_> = frames.iter().map(|f| f.content_rect().unwrap().x).collect();
        assert_eq!(xs, vec![3, 6]);
    }

    #[test]
    fn hold_switches_at_midpoint() {
        let (a, b) = (dot(0, 0), dot(5, 5));
        assert_eq!(tween(&a, &b, 0.4, TweenMode::Hold), a);
        assert_eq!(tween(&a, &b, 0.6, TweenMode::Hold), b);
    }

    #[test]
    fn plan_frames_tweens_selected_layers_and_holds_others() {
        let mut d = Document::new(16, 16);
        let l1 = d.structure().layers[0].id;
        let l2 = d.add_layer(Owner::User, "B", None).unwrap();
        let f0 = d.frame_id(0).unwrap();
        let f1 = d.add_frame(Owner::User, 0, false).unwrap();
        for (l, f, x) in [(l1, f0, 0), (l1, f1, 8), (l2, f0, 0), (l2, f1, 8)] {
            d.set_cel_pixels(Owner::User, "k", l, f, &dot(x, 0)).unwrap();
        }
        let plan = plan_frames(&d.sprite, f0, f1, 1, TweenMode::Translate, &[l1]);
        assert_eq!(plan.len(), 1);
        let get = |l| plan[0].iter().find(|(id, _)| *id == l).unwrap().1.content_rect().unwrap().x;
        assert_eq!(get(l1), 4);
        assert_eq!(get(l2), 8); // held: t = 0.5 shows the second keyframe
    }
}
