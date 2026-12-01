//! File dialogs + disk IO. Each function returns `Ok(None)` when the user cancels.

use crate::error::AppError;
use gp_core::{Palette, PixelBuffer, Sprite};
use std::path::{Path, PathBuf};

pub fn pick_open() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Sprites", &["gpx", "png"]).pick_file()
}

pub fn pick_save_project() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("GreatPixel", &["gpx"]).set_file_name("sprite.gpx").save_file().map(|p| p.with_extension("gpx"))
}

/// Loads a `.gpx` project (returns its path) or imports a `.png` (no project path yet).
pub fn open(path: &Path) -> Result<(Sprite, Option<PathBuf>), AppError> {
    let is_png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    Ok(if is_png { (gp_core::io::import_png(path)?, None) } else { (gp_core::io::load_gpx(path)?, Some(path.to_owned())) })
}

pub fn export_png(img: &PixelBuffer) -> Result<Option<PathBuf>, AppError> {
    let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("frame.png").save_file() else { return Ok(None) };
    std::fs::write(&p, gp_core::io::encode_png(img)?)?;
    Ok(Some(p))
}

/// Exports via save/folder dialogs. Single-file formats ask for a file; the others for a folder.
pub fn export(sprite: &Sprite, s: &crate::export_panel::ExportSettings) -> Result<Option<String>, AppError> {
    use gp_export::Format;
    let base = if s.base_name.trim().is_empty() { "sprite" } else { s.base_name.trim() };
    match s.format {
        Format::Mp4 => {
            let ffmpeg = gp_export::video::find_ffmpeg().ok_or(gp_export::ExportError::NoFfmpeg)?;
            let Some(p) = rfd::FileDialog::new().add_filter("MP4 video", &["mp4"]).set_file_name(format!("{base}.mp4")).save_file() else { return Ok(None) };
            let frames = gp_export::playback_frames(sprite, s.opts.tag.as_deref(), s.opts.anim_scale)?;
            gp_export::video::encode_mp4(&ffmpeg, &frames, s.opts.video_background, 3, &p)?;
            Ok(Some(format!("Exported {}", p.display())))
        }
        Format::Gif => {
            let Some(p) = rfd::FileDialog::new().add_filter("GIF", &["gif"]).set_file_name(format!("{base}.gif")).save_file() else { return Ok(None) };
            let file = gp_export::export(sprite, s.format, &s.opts, base)?.remove(0);
            std::fs::write(&p, file.bytes)?;
            Ok(Some(format!("Exported {}", p.display())))
        }
        _ => {
            let Some(dir) = rfd::FileDialog::new().set_title("Choose an export folder").pick_folder() else { return Ok(None) };
            let files = gp_export::export(sprite, s.format, &s.opts, base)?;
            let written = gp_export::write_all(&dir, &files)?;
            let names: Vec<_> = written.iter().filter_map(|p| p.file_name()?.to_str()).collect();
            Ok(Some(format!("Exported {} to {}", names.join(", "), dir.display())))
        }
    }
}

pub fn load_palette() -> Result<Option<Palette>, AppError> {
    let Some(p) = rfd::FileDialog::new().add_filter("Palette", &["gpl", "hex", "txt"]).pick_file() else { return Ok(None) };
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    Ok(Some(Palette::parse(name, &std::fs::read_to_string(&p)?)?))
}

pub fn save_palette(palette: &Palette) -> Result<Option<PathBuf>, AppError> {
    let Some(p) = rfd::FileDialog::new().add_filter("GIMP palette", &["gpl"]).set_file_name("palette.gpl").save_file() else { return Ok(None) };
    let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("palette");
    std::fs::write(&p, palette.to_gpl(name))?;
    Ok(Some(p))
}
