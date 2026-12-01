//! Game-engine and media exports. Each format is a pure function from a sprite to the files it
//! produces ([`OutputFile`]), so formats are testable without touching the disk; the caller writes
//! them. MP4 is the exception: it streams frames into ffmpeg.

mod aseprite;
mod gif_export;
mod godot;
mod sheet;
mod tiled;
mod unity;
pub mod video;

use gp_core::{PixelBuffer, Sprite, anim, composite, transform};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use sheet::{Layout, Sheet, SheetFrame, SheetOptions, build as build_sheet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Format {
    /// PNG sprite sheet + Aseprite-compatible JSON.
    SheetJson,
    Gif,
    Mp4,
    /// Sheet PNG + Godot 4 SpriteFrames `.tres`.
    Godot,
    /// Sheet PNG + Unity `.meta` (sliced sprites) + one `.anim` clip per tag.
    Unity,
    /// Tiled map editor: tilesets (PNG + .tsj/.tsx) and the map (.tmj/.tmx).
    Tiled,
}

impl Format {
    pub const ALL: [Format; 6] = [Format::SheetJson, Format::Gif, Format::Mp4, Format::Godot, Format::Unity, Format::Tiled];

    pub fn name(self) -> &'static str {
        match self {
            Format::SheetJson => "Sprite sheet + JSON",
            Format::Gif => "GIF",
            Format::Mp4 => "MP4 video",
            Format::Godot => "Godot 4",
            Format::Unity => "Unity",
            Format::Tiled => "Tiled map",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Gif => "gif",
            Format::Mp4 => "mp4",
            _ => "png",
        }
    }
}

/// Everything the exporters need, persisted between exports.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub sheet: SheetOptions,
    /// Animation formats: integer upscale.
    pub anim_scale: u32,
    /// Only this tag (`None` = every frame).
    pub tag: Option<String>,
    /// MP4 has no transparency: transparent pixels become this color.
    pub video_background: [u8; 3],
    /// Godot: folder of the PNG inside the project (`res://…`).
    pub godot_res_dir: String,
    /// Unity: pixels per unit.
    pub unity_ppu: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { sheet: SheetOptions::default(), anim_scale: 4, tag: None, video_background: [24, 22, 30], godot_res_dir: "res://".into(), unity_ppu: 16 }
    }
}

#[derive(Debug)]
pub struct OutputFile {
    /// Path relative to the chosen output folder.
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("{0}")]
    Invalid(String),
    #[error("image encoding failed: {0}")]
    Image(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg is needed for MP4 export; install it (e.g. `brew install ffmpeg`) and make sure it is on your PATH")]
    NoFfmpeg,
    #[error("ffmpeg failed: {0}")]
    Ffmpeg(String),
}

/// Builds the files for `format`. `base` names them (e.g. "hero" → hero.png, hero.json).
/// MP4 is not file-based; use [`video::encode_mp4`].
pub fn export(sprite: &Sprite, format: Format, opts: &ExportOptions, base: &str) -> Result<Vec<OutputFile>, ExportError> {
    let base = sanitize(base);
    match format {
        Format::SheetJson => {
            let sheet = sheet::build(sprite, &opts.sheet, opts.tag.as_deref())?;
            let png = format!("{base}.png");
            let json = aseprite::json(sprite, &sheet, &png, opts.tag.as_deref());
            Ok(vec![png_file(&png, &sheet.image)?, OutputFile { name: format!("{base}.json"), bytes: serde_json::to_vec_pretty(&json).expect("json") }])
        }
        Format::Gif => {
            let frames = playback_frames(sprite, opts.tag.as_deref(), opts.anim_scale)?;
            Ok(vec![OutputFile { name: format!("{base}.gif"), bytes: gif_export::encode(&frames)? }])
        }
        Format::Godot => {
            let sheet = sheet::build(sprite, &opts.sheet, opts.tag.as_deref())?;
            let png = format!("{base}.png");
            let res_path = res_path_of(&opts.godot_res_dir, &png);
            let tres = godot::sprite_frames(sprite, &sheet, &res_path, opts.tag.as_deref());
            let mut files = vec![png_file(&png, &sheet.image)?, OutputFile { name: format!("{base}.tres"), bytes: tres.into_bytes() }];
            // Tilesets become Godot TileSet resources next to their PNGs.
            for ts in &sprite.structure.tilesets {
                let name = sanitize(&ts.name);
                let ts_png = format!("{name}_tiles.png");
                files.push(png_file(&ts_png, &tiled::tileset_image(sprite, ts).0)?);
                let tres = tiled::godot_tileset(sprite, ts, &res_path_of(&opts.godot_res_dir, &ts_png));
                files.push(OutputFile { name: format!("{name}_tileset.tres"), bytes: tres.into_bytes() });
            }
            Ok(files)
        }
        Format::Tiled => {
            let frame = *sheet::frame_range(sprite, opts.tag.as_deref())?.start();
            tiled::files(sprite, sprite.structure.frames[frame].id, &base)
        }
        Format::Unity => {
            let sheet = sheet::build(sprite, &opts.sheet, opts.tag.as_deref())?;
            let png = format!("{base}.png");
            let mut files = vec![png_file(&png, &sheet.image)?];
            files.extend(unity::files(sprite, &sheet, &base, opts.unity_ppu, opts.tag.as_deref()));
            Ok(files)
        }
        Format::Mp4 => Err(ExportError::Invalid("MP4 is encoded with video::encode_mp4".into())),
    }
}

/// Joins a Godot `res://` folder and a file name (`res://` itself must keep both slashes).
fn res_path_of(dir: &str, file: &str) -> String {
    let dir = dir.trim();
    let dir = if dir.is_empty() { "res://" } else { dir };
    if dir.ends_with('/') { format!("{dir}{file}") } else { format!("{dir}/{file}") }
}

/// Writes files into `dir`, returning their paths.
pub fn write_all(dir: &Path, files: &[OutputFile]) -> Result<Vec<PathBuf>, ExportError> {
    files
        .iter()
        .map(|f| {
            let p = dir.join(&f.name);
            std::fs::write(&p, &f.bytes)?;
            Ok(p)
        })
        .collect()
}

/// A frame of animation: composited, scaled image and how long it shows.
pub struct PlaybackFrame {
    pub image: PixelBuffer,
    pub duration_ms: u32,
}

/// Frames in playback order for `tag` (ping-pong expanded), composited and scaled.
pub fn playback_frames(sprite: &Sprite, tag: Option<&str>, scale: u32) -> Result<Vec<PlaybackFrame>, ExportError> {
    let seq = anim::sequence(find_tag(sprite, tag)?, sprite.structure.frames.len());
    Ok(seq
        .into_iter()
        .map(|i| {
            let f = &sprite.structure.frames[i];
            PlaybackFrame { image: transform::scale_nearest(&composite::composite_frame(sprite, f.id), scale), duration_ms: f.duration_ms }
        })
        .collect())
}

fn find_tag<'a>(sprite: &'a Sprite, tag: Option<&str>) -> Result<Option<&'a gp_core::Tag>, ExportError> {
    tag.map(|name| sprite.structure.tags.iter().find(|t| t.name == name).ok_or_else(|| ExportError::Invalid(format!("no tag named \"{name}\""))))
        .transpose()
}

fn png_file(name: &str, img: &PixelBuffer) -> Result<OutputFile, ExportError> {
    Ok(OutputFile { name: name.into(), bytes: gp_core::io::encode_png(img).map_err(|e| ExportError::Image(e.to_string()))? })
}

/// File-name-safe base name.
fn sanitize(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { "sprite".into() } else { s }
}

/// Stable 64-bit FNV-1a hash: ids generated from names must not change between exports or builds.
pub(crate) fn fnv1a(data: &str, seed: u64) -> u64 {
    data.bytes().fold(0xcbf2_9ce4_8422_2325 ^ seed, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

#[cfg(test)]
pub(crate) mod test_util {
    use gp_core::{Document, Owner, Rgba, Tag, TagDirection};

    /// 4×4 sprite, 3 frames (a dot moving right, 100/100/200 ms), tag "walk" = frames 0–1, ping-pong.
    pub fn sprite() -> gp_core::Sprite {
        let mut d = Document::new(4, 4);
        let l = d.structure().layers[0].id;
        for i in 0..3 {
            if i > 0 {
                d.add_frame(Owner::User, i - 1, false).unwrap();
            }
            let f = d.frame_id(i).unwrap();
            d.paint(Owner::User, l, f, &[(i as i32, 1)], Rgba::BLACK).unwrap();
        }
        d.set_frame_duration(Owner::User, 2, 200).unwrap();
        d.add_tag(Owner::User, Tag { name: "walk".into(), from: 0, to: 1, direction: TagDirection::PingPong, color: Rgba::WHITE }).unwrap();
        d.sprite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_format_produces_named_files() {
        let s = test_util::sprite();
        let opts = ExportOptions::default();
        let names = |f| export(&s, f, &opts, "my hero").unwrap().into_iter().map(|o| o.name).collect::<Vec<_>>();
        assert_eq!(names(Format::SheetJson), ["my_hero.png", "my_hero.json"]);
        assert_eq!(names(Format::Gif), ["my_hero.gif"]);
        assert_eq!(names(Format::Godot), ["my_hero.png", "my_hero.tres"]);
        assert_eq!(names(Format::Unity), ["my_hero.png", "my_hero.png.meta", "walk.anim"]);
    }

    #[test]
    fn godot_res_paths() {
        assert_eq!(res_path_of("res://", "a.png"), "res://a.png");
        assert_eq!(res_path_of("res://sprites", "a.png"), "res://sprites/a.png");
        assert_eq!(res_path_of("res://sprites/", "a.png"), "res://sprites/a.png");
        assert_eq!(res_path_of("", "a.png"), "res://a.png");
    }

    #[test]
    fn unknown_tag_is_an_error() {
        let opts = ExportOptions { tag: Some("nope".into()), ..Default::default() };
        assert!(export(&test_util::sprite(), Format::Gif, &opts, "x").is_err());
    }

    #[test]
    fn write_all_writes_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths = write_all(dir.path(), &[OutputFile { name: "a.txt".into(), bytes: b"hi".to_vec() }]).unwrap();
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"hi");
    }
}
