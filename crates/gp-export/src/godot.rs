//! Godot 4 `SpriteFrames` resource: one animation per tag (ping-pong expanded, since Godot has no
//! ping-pong), frames as AtlasTexture regions of the sheet. Load it in an AnimatedSprite2D.

use crate::sheet::Sheet;
use gp_core::{Sprite, anim};
use std::fmt::Write;

pub fn sprite_frames(sprite: &Sprite, sheet: &Sheet, png_res_path: &str, tag: Option<&str>) -> String {
    let s = &sprite.structure;
    // (animation name, frame indices in playback order)
    let mut anims: Vec<(String, Vec<usize>)> = s
        .tags
        .iter()
        .filter(|t| tag.is_none_or(|n| n == t.name))
        .map(|t| (t.name.clone(), anim::sequence(Some(t), s.frames.len())))
        .collect();
    if anims.is_empty() {
        anims.push(("default".into(), sheet.frames.iter().map(|f| f.frame).collect()));
    }
    anims.iter_mut().for_each(|(_, seq)| seq.retain(|&i| sheet.frame(i).is_some()));

    // Godot frame durations are multiples of 1/speed; use the shortest frame as the unit.
    let unit_ms = sheet.frames.iter().map(|f| f.duration_ms).min().unwrap_or(100).max(1);
    let speed = 1000.0 / unit_ms as f64;

    let mut out = String::new();
    let steps = 2 + sheet.frames.len();
    let _ = writeln!(out, "[gd_resource type=\"SpriteFrames\" load_steps={steps} format=3]\n");
    let _ = writeln!(out, "[ext_resource type=\"Texture2D\" path=\"{png_res_path}\" id=\"1_sheet\"]\n");
    for f in &sheet.frames {
        let (r, src) = (&f.rect, &f.source);
        let _ = writeln!(out, "[sub_resource type=\"AtlasTexture\" id=\"frame_{}\"]", f.frame);
        let _ = writeln!(out, "atlas = ExtResource(\"1_sheet\")");
        let _ = writeln!(out, "region = Rect2({}, {}, {}, {})", r.x, r.y, r.w, r.h);
        if (src.w, src.h) != (sheet.frame_w, sheet.frame_h) {
            // Trimmed frame: keep its place inside the full frame.
            let _ = writeln!(out, "margin = Rect2({}, {}, {}, {})", src.x, src.y, sheet.frame_w - src.w, sheet.frame_h - src.h);
        }
        out.push('\n');
    }
    out.push_str("[resource]\nanimations = [");
    for (k, (name, seq)) in anims.iter().enumerate() {
        let frames: Vec<String> = seq
            .iter()
            .map(|&i| format!("{{\n\"duration\": {:.3},\n\"texture\": SubResource(\"frame_{i}\")\n}}", s.frames[i].duration_ms as f64 / unit_ms as f64))
            .collect();
        let _ = write!(
            out,
            "{}{{\n\"frames\": [{}],\n\"loop\": true,\n\"name\": &\"{}\",\n\"speed\": {speed:.3}\n}}",
            if k > 0 { ", " } else { "" },
            frames.join(", "),
            name.replace('"', "'")
        );
    }
    out.push_str("]\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sheet, test_util::sprite};

    #[test]
    fn tres_has_atlas_regions_and_tag_animation() {
        let s = sprite();
        let sh = sheet::build(&s, &Default::default(), None).unwrap();
        let t = sprite_frames(&s, &sh, "res://hero.png", None);
        assert!(t.starts_with("[gd_resource type=\"SpriteFrames\" load_steps=5 format=3]"));
        assert!(t.contains("path=\"res://hero.png\""));
        assert_eq!(t.matches("type=\"AtlasTexture\"").count(), 3);
        assert!(t.contains("\"name\": &\"walk\""));
        // Ping-pong 0–1 plays 0, 1 (the end frame is not repeated for a 2-frame range).
        assert_eq!(t.matches("SubResource(\"frame_").count(), 2);
        assert!(t.contains("\"speed\": 10.000"));
    }
}
