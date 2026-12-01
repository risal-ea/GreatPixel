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
