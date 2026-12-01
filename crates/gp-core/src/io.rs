//! `.gpx` project files (zip: `doc.json` + one PNG per pixel block) and PNG import/export.

use crate::{
    buffer::PixelBuffer,
    sprite::{CelDataId, Sprite, Structure},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Cursor, Read, Seek, Write},
    path::Path,
};

pub const FORMAT_NAME: &str = "greatpixel";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("document error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("not a GreatPixel file")]
    NotGreatPixel,
    #[error("file version {0} is newer than this app supports")]
    TooNew(u32),
    #[error("corrupt file: {0}")]
    Corrupt(String),
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    structure: Structure,
}

pub fn save_gpx(sprite: &Sprite, path: &Path) -> Result<(), IoError> {
    // Write to a temp file and rename so a crash never leaves a half-written project.
    let tmp = path.with_extension("gpx.tmp");
    {
        let f = std::fs::File::create(&tmp)?;
        write_gpx(sprite, f)?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn write_gpx<W: Write + Seek>(sprite: &Sprite, w: W) -> Result<(), IoError> {
    let mut sprite = sprite.clone();
    sprite.purge_unused();
    let mut zip = zip::ZipWriter::new(w);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let manifest = Manifest { format: FORMAT_NAME.into(), version: FORMAT_VERSION, structure: sprite.structure.clone() };
    zip.start_file("doc.json", opts)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    // PNGs are already compressed.
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut ids: Vec<_> = sprite.cel_data.keys().copied().collect();
    ids.sort();
    for id in ids {
        zip.start_file(format!("cels/{}.png", id.0), stored)?;
        zip.write_all(&encode_png(&sprite.cel_data[&id])?)?;
    }
    zip.finish()?;
    Ok(())
}

pub fn load_gpx(path: &Path) -> Result<Sprite, IoError> {
    read_gpx(std::fs::File::open(path)?)
}

pub fn read_gpx<R: Read + Seek>(r: R) -> Result<Sprite, IoError> {
    let mut zip = zip::ZipArchive::new(r)?;
    let manifest: Manifest = {
        let mut f = zip.by_name("doc.json").map_err(|_| IoError::NotGreatPixel)?;
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    if manifest.format != FORMAT_NAME {
        return Err(IoError::NotGreatPixel);
    }
    if manifest.version > FORMAT_VERSION {
        return Err(IoError::TooNew(manifest.version));
    }
    let st = manifest.structure;
    let mut data = HashMap::new();
    for cel in &st.cels {
        if data.contains_key(&cel.data) {
            continue;
        }
        let mut bytes = Vec::new();
        zip.by_name(&format!("cels/{}.png", cel.data.0))
            .map_err(|_| IoError::Corrupt(format!("missing pixels for cel {}", cel.data.0)))?
            .read_to_end(&mut bytes)?;
        let buf = decode_png(&bytes)?;
        if (buf.width(), buf.height()) != (st.width, st.height) {
            return Err(IoError::Corrupt(format!("cel {} has the wrong size", cel.data.0)));
        }
        data.insert(CelDataId(cel.data.0), buf);
    }
    Ok(Sprite::from_parts(st, data))
}

pub fn encode_png(buf: &PixelBuffer) -> Result<Vec<u8>, IoError> {
    let img = image::RgbaImage::from_raw(buf.width(), buf.height(), buf.to_rgba8()).expect("buffer size matches");
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

pub fn decode_png(bytes: &[u8]) -> Result<PixelBuffer, IoError> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.to_rgba8();
    let (w, h) = img.dimensions();
    Ok(PixelBuffer::from_rgba8(w, h, img.as_raw()).expect("decoded size matches"))
}

/// Creates a one-layer, one-frame sprite from a PNG image.
pub fn import_png(path: &Path) -> Result<Sprite, IoError> {
    let buf = decode_png(&std::fs::read(path)?)?;
    let mut s = Sprite::new(buf.width(), buf.height());
    let (layer, frame) = (s.structure.layers[0].id, s.structure.frames[0].id);
    if let Some(name) = path.file_stem().and_then(|n| n.to_str()) {
        s.structure.layers[0].name = name.to_owned();
    }
    let data = s.add_data(buf);
    s.structure.set_cel(layer, frame, data);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Owner, Rgba};

    #[test]
    fn gpx_round_trip() {
        let mut d = Document::new(16, 8);
        let l = d.structure().layers[0].id;
        let f = d.structure().frames[0].id;
        d.paint(Owner::User, l, f, &[(0, 0), (15, 7)], Rgba::rgb(10, 20, 30)).unwrap();
        let f2 = d.add_frame(Owner::User, 0, false).unwrap();
        d.link_cel(Owner::User, l, f, f2).unwrap();
        d.add_layer(Owner::User, "Top", None).unwrap();

        let mut bytes = Cursor::new(Vec::new());
        write_gpx(&d.sprite, &mut bytes).unwrap();
        bytes.set_position(0);
        let loaded = read_gpx(bytes).unwrap();

        assert_eq!(loaded.structure, d.sprite.structure);
        assert_eq!(loaded.cel_buffer(l, f), d.sprite.cel_buffer(l, f));
        // Linked cels still share one pixel block.
        assert_eq!(loaded.cel_data.len(), 1);
    }

    #[test]
    fn save_to_disk() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.gpx");
        let d = Document::new(4, 4);
        save_gpx(&d.sprite, &p).unwrap();
        assert_eq!(load_gpx(&p).unwrap().structure, d.sprite.structure);
        assert!(!p.with_extension("gpx.tmp").exists());
    }

    #[test]
    fn rejects_non_project_zip() {
        let mut bytes = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut bytes);
            z.start_file("x.txt", zip::write::SimpleFileOptions::default()).unwrap();
            z.finish().unwrap();
        }
        bytes.set_position(0);
        assert!(matches!(read_gpx(bytes), Err(IoError::NotGreatPixel)));
    }
}
