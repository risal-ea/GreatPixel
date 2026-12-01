//! Aseprite-compatible sheet JSON (array format), so existing engine importers work unchanged.

use crate::sheet::{Sheet, frame_range};
use gp_core::{Sprite, TagDirection};
use serde_json::{Value, json};

pub fn json(sprite: &Sprite, sheet: &Sheet, image: &str, tag: Option<&str>) -> Value {
    let stem = image.trim_end_matches(".png");
    let first = frame_range(sprite, tag).map_or(0, |r| *r.start());
    let frames: Vec<Value> = sheet
        .frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            json!({
                "filename": format!("{stem} {i}"),
                "frame": {"x": f.rect.x, "y": f.rect.y, "w": f.rect.w, "h": f.rect.h},
                "rotated": false,
                "trimmed": (f.source.w, f.source.h) != (sheet.frame_w, sheet.frame_h),
                "spriteSourceSize": {"x": f.source.x, "y": f.source.y, "w": f.source.w, "h": f.source.h},
                "sourceSize": {"w": sheet.frame_w, "h": sheet.frame_h},
                "duration": f.duration_ms,
            })
        })
        .collect();
    // Tags are re-based onto the exported frames and clipped to them.
    let last = first + sheet.frames.len().saturating_sub(1);
    let tags: Vec<Value> = sprite
        .structure
        .tags
        .iter()
        .filter(|t| t.to >= first && t.from <= last)
        .map(|t| {
            let direction = match t.direction {
                TagDirection::Forward => "forward",
                TagDirection::Reverse => "reverse",
                TagDirection::PingPong => "pingpong",
            };
            json!({"name": t.name, "from": t.from.max(first) - first, "to": t.to.min(last) - first, "direction": direction, "color": format!("{}ff", t.color.to_hex())})
        })
        .collect();
    let layers: Vec<Value> = sprite.structure.layers.iter().map(|l| json!({"name": l.name, "opacity": (l.opacity * 255.0).round() as u8, "blendMode": "normal"})).collect();
    json!({
        "frames": frames,
        "meta": {
            "app": "GreatPixel",
            "version": env!("CARGO_PKG_VERSION"),
            "image": image,
            "format": "RGBA8888",
            "size": {"w": sheet.image.width(), "h": sheet.image.height()},
            "scale": "1",
            "frameTags": tags,
            "layers": layers,
            "slices": [],
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sheet, test_util::sprite};

    #[test]
    fn matches_aseprite_shape() {
        let s = sprite();
        let sh = sheet::build(&s, &Default::default(), None).unwrap();
        let j = json(&s, &sh, "hero.png", None);
        assert_eq!(j["frames"].as_array().unwrap().len(), 3);
        assert_eq!(j["frames"][2]["duration"], 200);
        assert_eq!(j["frames"][0]["sourceSize"]["w"], 4);
        assert_eq!(j["meta"]["frameTags"][0]["direction"], "pingpong");
        assert_eq!(j["meta"]["image"], "hero.png");
    }
}
